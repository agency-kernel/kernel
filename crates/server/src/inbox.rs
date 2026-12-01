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
        .route("/v1/inbox/{id}/read", post(read))
        .route("/v1/inbox/{id}/unread", post(unread))
}

/// `?unread=true` keeps the messages not marked read; nothing else is taken.
async fn list(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(q): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    if let Some(k) = q.keys().find(|k| *k != "unread") {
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
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let page = s.kernel.inbox(&c, unread).await?;
    let items: Vec<J> = page.items.iter().map(|i| i.json()).collect();
    Ok(Json(json!({ "items": items, "more": page.more })))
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
