//! `/v1/inbox`: the signed-in person's own messages on an inbox channel, newest first, and their read mark (back
//! office D19, `kernel::inbox`). The kernel decides everything: whose rows, the reader's view of each message's
//! record, the Cedar action on the caller's `Inbox`. This edge only parses the request and shapes the JSON.
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use kernel_api::{PortError, Reason};
use serde_json::{Value as J, json};

use crate::records::bad_id;
use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/inbox", get(list))
        .route("/v1/inbox/read-all", post(read_all))
        .route("/v1/inbox/{id}/read", post(read))
        .route("/v1/inbox/{id}/unread", post(unread))
}

/// `?unread=true` keeps the messages not marked read; `?before=<sent_at>&before_id=<id>`, both of the last message
/// shown, reads the older ones; nothing else is taken.
async fn list(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(q): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let known = ["unread", "before", "before_id"];
    if let Some(k) = q.keys().find(|k| !known.contains(&k.as_str())) {
        return Err(Problem(PortError::Invalid(
            Reason::new("field.unknown").with("field", k.as_str()),
        )));
    }
    let unread = match q.get("unread").map(String::as_str) {
        None | Some("false") => false,
        Some("true") => true,
        Some(_) => {
            return Err(Problem(PortError::Invalid(
                Reason::new("field.wrong_type").with("field", "unread"),
            )));
        }
    };
    let wrong = |field: &str| {
        Problem(PortError::Invalid(
            Reason::new("field.wrong_type").with("field", field),
        ))
    };
    let at = q.get("before").map(|v| {
        chrono::DateTime::parse_from_rfc3339(v)
            .map(|v| v.to_utc())
            .map_err(|_| wrong("before"))
    });
    let id = q.get("before_id").map(|v| {
        v.parse::<kernel_api::Uuid>()
            .map_err(|_| wrong("before_id"))
    });
    // One without the other would skip messages sent at the same instant.
    let before = match (at.transpose()?, id.transpose()?) {
        (Some(at), Some(id)) => Some((at, id)),
        (None, None) => None,
        (Some(_), None) => return Err(wrong("before_id")),
        (None, Some(_)) => return Err(wrong("before")),
    };
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let page = s.kernel.inbox_before(&c, unread, before).await?;
    let items: Vec<J> = page.items.iter().map(|i| i.json()).collect();
    Ok(Json(json!({ "items": items, "more": page.more,
        "refresh_seconds": page.refresh_seconds, "badge_max": page.badge_max })))
}

async fn mark(
    s: &Shared,
    h: &HeaderMap,
    signed: Option<&crate::auth::SignedIn>,
    id: &str,
    read: bool,
) -> Result<Json<J>, Problem> {
    let c = ctx(s, h, signed).await?;
    let item = s.kernel.mark_inbox(&c, bad_id(id)?.0, read).await?;
    Ok(Json(item.json()))
}

async fn read(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(id): Path<String>,
) -> Result<Json<J>, Problem> {
    mark(&s, &h, signed.as_deref(), &id, true).await
}

async fn unread(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(id): Path<String>,
) -> Result<Json<J>, Problem> {
    mark(&s, &h, signed.as_deref(), &id, false).await
}

/// `{ "until": "<RFC 3339>" }`, optional: the newest message the person was shown; nothing else is taken.
async fn read_all(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(body): Json<serde_json::Map<String, J>>,
) -> Result<Json<J>, Problem> {
    if let Some(k) = body.keys().find(|k| *k != "until") {
        return Err(Problem(PortError::Invalid(
            Reason::new("field.unknown").with("field", k.as_str()),
        )));
    }
    let until = match body.get("until") {
        None | Some(J::Null) => None,
        Some(v) => Some(
            v.as_str()
                .and_then(|v| chrono::DateTime::parse_from_rfc3339(v).ok())
                .map(|v| v.to_utc())
                .ok_or_else(|| {
                    Problem(PortError::Invalid(
                        Reason::new("field.wrong_type").with("field", "until"),
                    ))
                })?,
        ),
    };
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let r = s.kernel.read_inbox(&c, until).await?;
    Ok(Json(json!({ "marked": r.marked, "more": r.more })))
}
