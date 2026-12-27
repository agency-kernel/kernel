//! Guest links to a session's call (row k-call-guests part 2): someone without an account joins an online session's
//! call with camera and microphone only. The scheduling module decides who makes, lists and revokes links and which
//! link may join (`mod_occurrences::guests`); this edge draws each link's secret, counts guests' joins (ADR 026, the
//! guest class) and gives the guest's token.
//!
//! A link is `<id>.<secret>`: the secret is 32 random bytes in hex, given once to the organiser who made the link and
//! kept nowhere (the module keeps its SHA-256). A guest sends it in the body of `POST /v1/guest-join`, never in a URL,
//! with the tenant: there is no token and no actor. Every refusal of a join, whatever its cause, is the same
//! not-found answer, and a join is counted (per link, per client address, per tenant) before any database work.
use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::HeaderMap,
    routing::{get, post},
};
use kernel_api::{Cause, ConfigKey, PortError, RecordId, RequestCtx, TenantId, Uuid};
use mod_occurrences::guests::GuestAnswer;
use rand::RngCore;
use serde::Deserialize;
use serde_json::{Value as J, json};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

use crate::api::{RECONNECT_ATTEMPTS, credential, joiner, rfc, video};
use crate::edge::{Class, Over, rate_limited};
use crate::{Problem, Shared, ctx};

const SECRET_BYTES: usize = 32;
const REFUSED_PER_MINUTE: ConfigKey = ConfigKey("edge.guest_refused_per_minute_address");

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/occurrences/{id}/guest-links", get(links).post(make))
        .route(
            "/v1/occurrences/{id}/guest-links/{link}/revoke",
            post(revoke),
        )
        // the guest's join: no sign-in (`guest` in `crates/server/routes.yaml`)
        .route("/v1/guest-join", post(join))
}

fn uuid_of(i: &str, field: &str) -> Result<Uuid, Problem> {
    Uuid::parse_str(i).map_err(|_| {
        Problem(PortError::Invalid(
            kernel_api::Reason::new("field.wrong_type").with("field", field),
        ))
    })
}

fn hash_hex(secret: &str) -> String {
    Sha256::digest(secret.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Makes a guest link to one session's call, for an organiser of it, while guests are on: the link (given once:
/// only its hash is kept), until when it works, and the agency's id, which the guest's join names beside the link.
async fn make(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
) -> Result<axum::response::Response, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let o = RecordId(uuid_of(&i, "id")?);
    let (_, who) = joiner(&s, &c, o).await?;
    let mut bytes = [0u8; SECRET_BYTES];
    rand::thread_rng().fill_bytes(&mut bytes);
    let secret: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let made = s
        .derivation()?
        .make_guest_link(&c, o, &who, hash_hex(&secret))
        .await?;
    Ok(credential(json!({
        "id": made.id,
        "tenant": c.tenant.0,
        "link": format!("{}.{secret}", made.id),
        "expires_at": rfc(made.expires_at),
    })))
}

/// The guest links of one session, newest first, for an organiser of it: never a secret or its hash.
async fn links(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let o = RecordId(uuid_of(&i, "id")?);
    let (_, who) = joiner(&s, &c, o).await?;
    let l = s.derivation()?.guest_links(&c, o, &who).await?;
    Ok(Json(json!({
        "items": l.iter().map(|l| json!({
            "id": l.id, "created_by": l.created_by, "created_at": rfc(l.created_at),
            "expires_at": rfc(l.expires_at), "revoked_at": l.revoked_at.map(rfc), "joins": l.joins,
        })).collect::<Vec<_>>(),
    })))
}

/// Revokes one guest link of a session, for an organiser of it.
async fn revoke(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((i, l)): Path<(String, String)>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let o = RecordId(uuid_of(&i, "id")?);
    // a link id that is no uuid is no link of this session: not found, as for one of another session (a person who
    // may not reach the session learns nothing from its shape)
    let link = Uuid::parse_str(&l).map_err(|_| Problem(PortError::NotFound))?;
    let (_, who) = joiner(&s, &c, o).await?;
    s.derivation()?.revoke_guest_link(&c, o, link, &who).await?;
    Ok(Json(json!({ "revoked": true })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GuestJoin {
    tenant: String,
    link: String,
}

/// The link's id and secret, when `link` has the shape of one: `<uuid>.<64 hex digits>`.
fn parts(link: &str) -> Option<(Uuid, &str)> {
    let (id, secret) = link.split_once('.')?;
    let ok = secret.len() == 2 * SECRET_BYTES && secret.bytes().all(|b| b.is_ascii_hexdigit());
    ok.then_some(())?;
    Some((Uuid::parse_str(id).ok()?, secret))
}

/// A guest's join: by the link alone, without an account. Inside the session's window, the video server and a token
/// of the guest's own (camera and microphone only, named a guest, until the earlier of the link's end and the
/// window's close); before it, its opening time. Everything else, a body that is not a link included, is the same
/// not-found answer. Only a LiveKit room takes guests.
async fn join(
    State(s): State<Shared>,
    h: HeaderMap,
    body: Result<Json<GuestJoin>, JsonRejection>,
) -> Result<axum::response::Response, Problem> {
    // an address that had too many joins refused this minute is refused at once, before any database work
    let per_minute = s
        .kernel
        .platform_setting(REFUSED_PER_MINUTE)?
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| {
            PortError::Internal(format!("config {}: not a count", REFUSED_PER_MINUTE.0))
        })?;
    let address = s.auth.client_address(&h)?;
    if let Some(a) = &address
        && let Some(wait) = s.edge.guest_refusals_over(a, per_minute, Instant::now())
    {
        return Ok(rate_limited(
            Class::Guest,
            Over::Address,
            Duration::from_secs(wait),
        ));
    }
    match admit(&s, body, address.as_deref()).await {
        Ok(r) => Ok(r),
        // A database or provider failure is said as one; every refusal is the same not found, and counts for the
        // address. An unknown or suspended tenant included: it answers like one that has no such link.
        Err(PortError::Internal(e)) => Err(Problem(PortError::Internal(e))),
        Err(_) => {
            if let Some(a) = address {
                s.edge.guest_refusal(
                    a,
                    per_minute,
                    crate::auth::keys_max(&s.kernel)?,
                    Instant::now(),
                );
            }
            Err(Problem(PortError::NotFound))
        }
    }
}

async fn admit(
    s: &Shared,
    body: Result<Json<GuestJoin>, JsonRejection>,
    address: Option<&str>,
) -> Result<axum::response::Response, PortError> {
    let Ok(Json(b)) = body else {
        return Err(PortError::NotFound);
    };
    let tenant = TenantId(Uuid::parse_str(&b.tenant).map_err(|_| PortError::NotFound)?);
    let (link, secret) = parts(&b.link).ok_or(PortError::NotFound)?;
    // nobody in the tenant: the module reads and writes as its flow principal, the guest is no actor
    let c = RequestCtx::system(tenant, Cause::Webhook);
    let now_i = Instant::now();
    let limits = s.edge.limits(&s.kernel, &c, now_i).await?;
    if let Err((over, wait)) = s.edge.take_guest(tenant, link, address, &limits, now_i) {
        return Ok(rate_limited(Class::Guest, over, wait));
    }
    let video::Video::LiveKit(lk) = video::configured() else {
        return Err(PortError::NotFound);
    };
    let given = hash_hex(secret);
    let answer = s
        .derivation()?
        .guest_join(
            &c,
            link,
            None,
            |kept| bool::from(kept.as_bytes().ct_eq(given.as_bytes())),
            |l| l.starts_with(adapter_video::livekit::LINK_PREFIX),
        )
        .await?;
    let seat = match answer {
        GuestAnswer::Seat(seat) => seat,
        GuestAnswer::Opens(at) => return Ok(credential(json!({ "opens_at": rfc(at) }))),
    };
    let now = s.clock.now(tenant);
    // a name of this join's own: a guest is nobody in the tenant, and two guests are two people in the call
    let identity = format!("guest-{}", Uuid::now_v7());
    let g = lk.guest_token(&c, &seat.join_url, &identity, now, seat.until)?;
    let attempts = kernel_api::settings::int(s.kernel.as_ref(), &c, RECONNECT_ATTEMPTS).await?;
    Ok(credential(json!({
        "room": {
            "service": "livekit", "url": g.url, "token": g.token, "guest": true,
            "expires_at": rfc(g.expires_at), "reconnect": { "attempts": attempts },
        },
        "until": rfc(seat.until),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_uuid_and_64_hex_digits_are_a_link() {
        let id = Uuid::now_v7();
        let secret = "ab".repeat(SECRET_BYTES);
        assert_eq!(
            parts(&format!("{id}.{secret}")),
            Some((id, secret.as_str()))
        );
        for bad in [
            format!("{id}"),
            format!("{id}.{}", "ab".repeat(SECRET_BYTES - 1)),
            format!("{id}.{}zz", "ab".repeat(SECRET_BYTES - 1)),
            format!("not-a-uuid.{secret}"),
        ] {
            assert_eq!(parts(&bad), None, "A MALFORMED LINK TAKEN FOR ONE: {bad}");
        }
    }
}
