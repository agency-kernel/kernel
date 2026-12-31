//! `POST /v1/inbound/{tenant}/{source}`: the one entry for signed messages from outside providers
//! (k-inbound-signed). No sign-in: the signature is the caller's identity (`adapter_inbound::Entry`), and the tenant in
//! the path only chooses whose secret is tried. An unknown tenant or provider, one not connected, no secret, a bad
//! signature, one that could not be checked (a secret that does not open, an outage) and an old message all answer
//! `inbound.refused`; the log says which, without the body or a header. Refused requests are counted per client address
//! (`inbound.refused_per_minute_address`): over it, an address is refused before any database work. A genuine message
//! is counted only while it cannot be checked.
//!
//! The answer is `{"status": "handled" | "repeated" | "ignored"}`. A message a business rule refuses answers that
//! refusal and leaves no trace, so the provider may send it again.
use std::collections::BTreeSet;
use std::time::Instant;

use adapter_inbound::{Denied, Entry, InboundRequest, check_size, refused, simulator::Simulator};
use adapter_video::livekit::webhook::{Call, NotGenuine, Presence};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use kernel_api::inbound::{InboundHandler, InboundMessage};
use kernel_api::{
    ActorId, Cause, ConfigKey, DateTime, PortError, PortResult, Reason, Record, RecordId, Records,
    RequestCtx, Settings, TenantId, Utc, Uuid, Value,
};
use mod_occurrences::derived::Derivation;
use serde::Deserialize;
use serde_json::{Value as J, json};

use crate::{AppState, Problem, Shared};

const BODY_MAX_BYTES: ConfigKey = ConfigKey("inbound.body_max_bytes");
const REFUSED_PER_MINUTE: ConfigKey = ConfigKey("inbound.refused_per_minute_address");

/// A person entered a session's room.
const JOINED: &str = "participant.joined";
/// A person left a session's room.
const LEFT: &str = "participant.left";
/// A session's call started (again).
const STARTED: &str = "call.started";
/// The video server closed a session's call.
const FINISHED: &str = "call.finished";
/// The provider name a video server's events are kept under (their ids are unique per provider).
const VIDEO: &str = "livekit";
/// Someone completed their training on the agency's platform (ADR 044).
const TRAINED: &str = "training.completed";

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/inbound/{tenant}/{source}", post(receive))
        .route("/v1/inbound/livekit", post(video_event))
}

/// Every provider this server can hear. A tenant hears only those it switched on.
fn entry() -> Entry {
    Entry::new(vec![Box::new(Simulator)])
}

async fn receive(
    State(s): State<Shared>,
    Path((tenant, provider)): Path<(String, String)>,
    h: HeaderMap,
    body: Bytes,
) -> Result<Json<J>, Problem> {
    let per_minute = platform_int(&s, REFUSED_PER_MINUTE)?;
    let address = s.auth.client_address(&h)?;
    if let Some(a) = &address
        && let Some(wait) = s.edge.refusals_over(a, per_minute, Instant::now())
    {
        return Err(Problem(limited(wait)));
    }
    let r = open(&s, &tenant, &provider, &h, &body).await;
    let (ctx, message) = match r {
        Ok(m) => m,
        Err(Denied::Failed(e)) => return Err(Problem(e)),
        Err(denied) => {
            match denied {
                Denied::Unchecked(e) => eprintln!("inbound message not checked, refused: {e:?}"),
                d => eprintln!("inbound message refused: {d:?}"),
            }
            if let Some(a) = address {
                s.edge.refusal(
                    a,
                    per_minute,
                    crate::auth::keys_max(&s.kernel)?,
                    Instant::now(),
                );
            }
            return Err(Problem(refused()));
        }
    };
    // Read before the message's transaction, which holds the one connection its work may use.
    let children = if message.kind == JOINED {
        let j: Joined = data(&message)?;
        children(&s, ctx.tenant, j.party_id).await?
    } else {
        BTreeSet::new()
    };
    let handler = Handler { s: &s, children };
    let done = s
        .kernel
        .receive_inbound(&ctx, &provider, &message, &handler)
        .await?;
    Ok(Json(json!({ "status": done.as_str() })))
}

/// `POST /v1/inbound/livekit`: the events of this deployment's LiveKit server (k-video-webhooks). LiveKit has one
/// address for every tenant and signs with the platform's own secret, so the token is checked before anything else and
/// the room's name says whose session it is. A participant who joined or left is kept on their participation; every
/// other event is ignored. Anything not signed for these bytes is `inbound.refused`, counted per address as above.
async fn video_event(
    State(s): State<Shared>,
    h: HeaderMap,
    body: Bytes,
) -> Result<Json<J>, Problem> {
    let per_minute = platform_int(&s, REFUSED_PER_MINUTE)?;
    let address = s.auth.client_address(&h)?;
    if let Some(a) = &address
        && let Some(wait) = s.edge.refusals_over(a, per_minute, Instant::now())
    {
        return Err(Problem(limited(wait)));
    }
    let max = platform_int(&s, BODY_MAX_BYTES)?;
    check_size(body.len(), i64::from(max))?;
    let mut auth = h.get_all("authorization").iter();
    let token = match (auth.next(), auth.next()) {
        (Some(v), None) => v.to_str().ok(),
        _ => None,
    };
    let checked = match crate::api::video::configured() {
        crate::api::video::Video::LiveKit(lk) => lk.webhook(token, &body, Utc::now()),
        crate::api::video::Video::None => Err(NotGenuine::Unsigned),
    };
    let event = match checked {
        Ok(e) => e,
        Err(NotGenuine::Malformed) => return Err(Problem(PortError::invalid("inbound.malformed"))),
        Err(why) => {
            eprintln!("video event refused: {why:?}");
            if let Some(a) = address {
                s.edge.refusal(
                    a,
                    per_minute,
                    crate::auth::keys_max(&s.kernel)?,
                    Instant::now(),
                );
            }
            return Err(Problem(refused()));
        }
    };
    if let Some(call) = event.call() {
        let Some((tenant, occurrence)) = event.session else {
            return Ok(Json(json!({ "status": "ignored" })));
        };
        let ctx = RequestCtx::system(tenant, Cause::Webhook);
        let message = InboundMessage {
            id: event.id,
            kind: match call {
                Call::Started => STARTED,
                Call::Finished => FINISHED,
            }
            .to_string(),
            signed_at: event.at,
            data: json!({ "occurrence_id": occurrence, "at": event.at }),
        };
        let handler = Handler {
            s: &s,
            children: BTreeSet::new(),
        };
        let done = s
            .kernel
            .receive_inbound(&ctx, VIDEO, &message, &handler)
            .await?;
        return Ok(Json(json!({ "status": done.as_str() })));
    }
    let kind = match event.presence() {
        Some(Presence::Joined) => JOINED,
        Some(Presence::Left) => LEFT,
        None => return Ok(Json(json!({ "status": "ignored" }))),
    };
    let (Some((tenant, occurrence)), Some(party)) = (
        event.session,
        event
            .identity
            .as_deref()
            .and_then(|i| Uuid::parse_str(i).ok()),
    ) else {
        return Ok(Json(json!({ "status": "ignored" })));
    };
    let ctx = RequestCtx::system(tenant, Cause::Webhook);
    let message = InboundMessage {
        id: event.id,
        kind: kind.to_string(),
        signed_at: event.at,
        data: json!({ "occurrence_id": occurrence, "party_id": party, "at": event.at }),
    };
    let theirs = if kind == JOINED {
        children(&s, tenant, party).await?
    } else {
        BTreeSet::new()
    };
    let handler = Handler {
        s: &s,
        children: theirs,
    };
    let done = s
        .kernel
        .receive_inbound(&ctx, VIDEO, &message, &handler)
        .await?;
    Ok(Json(json!({ "status": done.as_str() })))
}

async fn open(
    s: &AppState,
    tenant: &str,
    provider: &str,
    h: &HeaderMap,
    body: &[u8],
) -> Result<(RequestCtx, InboundMessage), Denied> {
    // The platform's limit, the same for every path, so it tells nothing about a tenant.
    let max = platform_int(s, BODY_MAX_BYTES).map_err(Denied::Failed)?;
    check_size(body.len(), i64::from(max)).map_err(Denied::Failed)?;
    let tenant = Uuid::parse_str(tenant).map_err(|_| Denied::NotGenuine("unknown tenant"))?;
    let ctx = RequestCtx::system(TenantId(tenant), Cause::Webhook);
    let headers: Vec<(String, String)> = h
        .iter()
        .filter_map(|(n, v)| Some((n.as_str().to_string(), v.to_str().ok()?.to_string())))
        .collect();
    let request = InboundRequest {
        headers: &headers,
        body,
    };
    let now = s.clock.now(ctx.tenant);
    let message = entry()
        .open(&s.kernel, &ctx, now, provider, &request)
        .await?;
    Ok((ctx, message))
}

fn platform_int(s: &AppState, key: ConfigKey) -> PortResult<u32> {
    s.kernel
        .platform_setting(key)?
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| PortError::Internal(format!("config {}: not a limit", key.0)))
}

fn limited(wait: u64) -> PortError {
    PortError::Refused(
        Reason::new("edge.rate_limited")
            .with("class", "write")
            .with("scope", "address")
            .with("retry_after", wait),
    )
}

/// What the platform does with each kind of message: module code over the message's own transaction.
struct Handler<'a> {
    s: &'a AppState,
    /// Of whoever joined a call.
    children: BTreeSet<Uuid>,
}

/// A session's call started or closed, at `at`.
#[derive(Deserialize)]
struct CallEvent {
    occurrence_id: Uuid,
    at: DateTime<Utc>,
}

#[derive(Deserialize)]
struct Joined {
    occurrence_id: Uuid,
    party_id: Uuid,
    at: DateTime<Utc>,
}

/// `person`: the key they were enrolled with.
#[derive(Deserialize)]
struct Trained {
    person: Uuid,
    at: DateTime<Utc>,
}

fn data<T: serde::de::DeserializeOwned>(m: &InboundMessage) -> PortResult<T> {
    serde_json::from_value(m.data.clone()).map_err(|_| PortError::invalid("inbound.malformed"))
}

impl Handler<'_> {
    /// Sets the day the person completed the training, in the message's own transaction. Once: a later message about
    /// someone who has completed it changes nothing.
    async fn trained<U: Records>(
        &self,
        unit: &U,
        ctx: &RequestCtx,
        message: &InboundMessage,
    ) -> PortResult<()> {
        let t: Trained = data(message)?;
        let s = self.s;
        let people = &s.manifest.training;
        let id = RecordId(s.kernel.trained_person(ctx, t.person).await?);
        let person = unit.get(ctx, &people.table, id).await?;
        if matches!(person.get(&people.done), Some(Value::Date(_))) {
            return Ok(());
        }
        // Never a day to come, whatever the platform's clock says.
        let day = t.at.min(s.clock.now(ctx.tenant)).date_naive();
        let mut fields = Record::from([(people.done.clone(), Value::Date(day))]);
        if let Some(v) = person.get("version") {
            fields.insert("version".into(), v.clone());
        }
        unit.command(
            ctx,
            &people.table,
            id,
            &people.done_command,
            Record::new(),
            fields,
        )
        .await?;
        Ok(())
    }
}

/// Those `party`, who connected, has legal authority for, as the kernel read them when they asked for the link; nobody
/// for someone it does not know, or whose access ended since.
pub(crate) async fn children(
    s: &AppState,
    tenant: TenantId,
    party: Uuid,
) -> PortResult<BTreeSet<Uuid>> {
    match s
        .kernel
        .signer(&RequestCtx::user(tenant, ActorId(party)))
        .await
    {
        Ok(who) => Ok(who.children),
        Err(e @ (PortError::Unavailable(_) | PortError::Internal(_))) => Err(e),
        Err(_) => Ok(BTreeSet::new()),
    }
}

impl InboundHandler for Handler<'_> {
    fn handles(&self, kind: &str) -> bool {
        kind == JOINED
            || kind == LEFT
            || kind == STARTED
            || kind == FINISHED
            || (kind == TRAINED && !self.s.manifest.training.entity.is_empty())
    }

    async fn run<U: Records + Settings>(
        &self,
        unit: &U,
        ctx: &RequestCtx,
        message: &InboundMessage,
    ) -> PortResult<()> {
        if message.kind == TRAINED {
            return self.trained(unit, ctx, message).await;
        }
        let s = self.s;
        if message.kind == STARTED || message.kind == FINISHED {
            let c: CallEvent = data(message)?;
            let d = Derivation::new(unit, unit, s.clock.clone(), s.manifest)?;
            let o = RecordId(c.occurrence_id);
            return match message.kind == FINISHED {
                true => d.call_finished(ctx, o, c.at).await,
                false => d.call_started(ctx, o, c.at).await,
            };
        }
        let j: Joined = data(message)?;
        if message.kind == LEFT {
            return Derivation::new(unit, unit, s.clock.clone(), s.manifest)?
                .left(ctx, RecordId(j.occurrence_id), j.party_id, j.at)
                .await;
        }
        Derivation::new(unit, unit, s.clock.clone(), s.manifest)?
            .joined(
                ctx,
                RecordId(j.occurrence_id),
                j.party_id,
                &self.children,
                j.at,
            )
            .await
    }
}
