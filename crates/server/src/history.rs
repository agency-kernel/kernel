//! `/v1/history/{entity}/{id}`: the trail of one record of a blueprint the generic records edge serves (who changed
//! it, the state change, the command's inputs such as a reason), newest first. The kernel reads the record under the
//! caller's view first: a hidden record answers 404 like a missing one. No entity, command or input name appears here.
//!
//! `/v1/history/{entity}`: the same entries of all its records together, for the roles the entity's history lists.
use std::collections::BTreeMap;

use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use kernel::{HistoryAsked, HistoryEntry, record_json};
use kernel_api::{ConfigKey, DateTime, PortError, Reason, Utc, settings};
use serde_json::{Value as J, json};

use crate::records::{bad_id, bp};
use crate::{Problem, Shared, ctx};

const PAGE_SIZE: ConfigKey = ConfigKey("api.page_size");
const PAGE_SIZE_MAX: ConfigKey = ConfigKey("api.page_size_max");

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/history/{entity}", get(of_all))
        .route("/v1/history/{entity}/{id}", get(history))
}

fn served(x: &HistoryEntry) -> J {
    json!({
        "id": x.id, "at": x.at, "action": x.action, "by_me": x.by_me,
        "cause": x.cause, "from_state": x.from_state, "to_state": x.to_state, "inputs": x.inputs,
        "changes": x.changes.iter().map(|c| c.json()).collect::<Vec<_>>(),
    })
}

fn bad(code: &'static str, field: &str) -> Problem {
    Problem(PortError::Invalid(Reason::new(code).with("field", field)))
}

/// `limit=`, `before=` (a page's `next`), `from=`, `action=`, and `fields=`: the record's own fields to serve beside
/// each entry, as its reader sees them. Anything else is refused.
async fn of_all(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(e): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    let known = ["limit", "before", "from", "action", "fields"];
    if let Some(k) = p.keys().find(|k| !known.contains(&k.as_str())) {
        return Err(bad("field.unknown", k));
    }
    let time = |k: &str| -> Result<Option<DateTime<Utc>>, Problem> {
        let read = |v: &String| DateTime::parse_from_rfc3339(v).map(|t| t.to_utc());
        let t = p.get(k).map(read).transpose();
        t.map_err(|_| bad("field.wrong_type", k))
    };
    let max = settings::int(s.kernel.as_ref(), &c, PAGE_SIZE_MAX).await?;
    let limit = match p.get("limit") {
        None => settings::int(s.kernel.as_ref(), &c, PAGE_SIZE).await?,
        Some(v) => v.parse().map_err(|_| bad("field.wrong_type", "limit"))?,
    };
    let fields: Vec<&str> = (p.get("fields").into_iter())
        .flat_map(|l| l.split(','))
        .filter(|f| !f.is_empty())
        .collect();
    if let Some(f) = fields.iter().find(|f| b.field(f).is_none()) {
        return Err(bad("field.unknown", f));
    }
    let asked = HistoryAsked {
        before: time("before")?,
        from: time("from")?,
        action: p.get("action").cloned(),
        limit: u32::try_from(limit.clamp(1, max)).unwrap_or(u32::MAX),
    };
    let page = s.kernel.histories(&c, &b.table, &asked).await?;
    let items: Vec<J> = (page.entries.iter())
        .map(|x| {
            let mut item = served(&x.entry);
            let of = |f: &&str| x.record.get(*f).map(|v| (f.to_string(), v.clone()));
            item["record_id"] = json!(x.id);
            item["record"] = record_json(&fields.iter().filter_map(of).collect());
            item
        })
        .collect();
    Ok(Json(json!({ "items": items, "next": page.next })))
}

async fn history(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((e, i)): Path<(String, String)>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    // The same clamp lists use: the tenant's page size (never above the kernel's list maximum).
    let max = settings::int(s.kernel.as_ref(), &c, PAGE_SIZE_MAX).await?;
    let max = u32::try_from(max).unwrap_or(u32::MAX);
    let out = s.kernel.history(&c, &b.table, bad_id(&i)?, max).await?;
    let items: Vec<J> = out.entries.iter().map(served).collect();
    Ok(Json(json!({ "items": items, "truncated": out.truncated })))
}
