//! Watching a session's call (row k-call-guests): staff in scope see and hear it without taking part. The scheduling
//! module decides who watches and records each watch (`mod_occurrences::watch`); this edge gives the token, which
//! subscribes only, and serves the session's recorded watches.
use axum::{
    Json, Router,
    extract::{Path, State},
    http::HeaderMap,
    routing::get,
};
use kernel_api::{PortError, RecordId, Uuid};
use mod_occurrences::watch::WatchAnswer;
use serde_json::{Value as J, json};

use crate::api::{RECONNECT_ATTEMPTS, STAFF_PASS_MINUTES, credential, joiner, rfc, video};
use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/occurrences/{id}/watch", get(watch))
        .route("/v1/occurrences/{id}/watches", get(watches))
}

fn occurrence(i: &str) -> Result<RecordId, Problem> {
    Uuid::parse_str(i).map(RecordId).map_err(|_| {
        Problem(PortError::Invalid(
            kernel_api::Reason::new("field.wrong_type").with("field", "id"),
        ))
    })
}

/// The watch answer of one session: inside its join window, for a person who may watch it, the video server and a
/// token of their own that sees and hears the call and publishes nothing, as short as a staff pass (never renewed by
/// itself: the watcher asks again, which leaves another trace); before the window, its opening time. Only a LiveKit room can be watched (a token that
/// publishes nothing): any other link, or no video provider, answers as an unknown session, before any trace.
async fn watch(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
) -> Result<axum::response::Response, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let o = occurrence(&i)?;
    let video::Video::LiveKit(lk) = video::configured() else {
        return Err(Problem(PortError::NotFound));
    };
    let (no_room, who) = joiner(&s, &c, o).await?;
    let l = match s
        .derivation()?
        .watch(&c, o, no_room, &who, |l| {
            l.starts_with(adapter_video::livekit::LINK_PREFIX)
        })
        .await?
    {
        WatchAnswer::Link(l) => l,
        WatchAnswer::Opens(at) => return Ok(credential(json!({ "opens_at": rfc(at) }))),
    };
    let now = s.clock.now(c.tenant);
    let m = kernel_api::settings::int(s.kernel.as_ref(), &c, STAFF_PASS_MINUTES).await?;
    let until = l.closes_at.min(now + chrono::TimeDelta::minutes(m));
    // the token names the signed-in person, never someone they act for
    let g = lk.watcher_token(&c, &l.join_url, &c.actor.0.to_string(), l.shown, now, until)?;
    let attempts = kernel_api::settings::int(s.kernel.as_ref(), &c, RECONNECT_ATTEMPTS).await?;
    Ok(credential(json!({
        "room": {
            "service": "livekit", "url": g.url, "token": g.token, "watcher": true, "shown": l.shown,
            "expires_at": rfc(g.expires_at), "reconnect": { "attempts": attempts },
        },
        "closes_at": rfc(l.closes_at),
    })))
}

/// The recorded watches of one session, newest first: for a person who may watch it, at any time.
async fn watches(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let o = occurrence(&i)?;
    let (_, who) = joiner(&s, &c, o).await?;
    let w = s.derivation()?.watches(&c, o, &who).await?;
    Ok(Json(json!({
        "items": w.iter().map(|w| json!({
            "watcher_id": w.watcher, "watched_at": rfc(w.at), "shown": w.shown,
        })).collect::<Vec<_>>(),
    })))
}
