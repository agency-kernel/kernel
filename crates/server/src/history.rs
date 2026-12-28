//! `/v1/history/{entity}/{id}`: the trail of one record of a blueprint the generic records edge serves (who changed
//! it, the state change, the command's inputs such as a reason), newest first. The kernel reads the record under the
//! caller's view first: a hidden record answers 404 like a missing one. No entity, command or input name appears here.
use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use kernel_api::{ConfigKey, settings};
use serde_json::{Value as J, json};

use crate::records::{bad_id, bp};
use crate::{Problem, Shared, ctx};

const PAGE_SIZE_MAX: ConfigKey = ConfigKey("api.page_size_max");

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/history/{entity}/{id}", get(history))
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
    let items: Vec<J> = out
        .entries
        .iter()
        .map(|x| {
            json!({
                "id": x.id, "at": x.at, "action": x.action, "by_me": x.by_me,
                "cause": x.cause, "from_state": x.from_state, "to_state": x.to_state, "inputs": x.inputs,
                "changes": x.changes.iter().map(|c| c.json()).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(Json(json!({ "items": items, "truncated": out.truncated })))
}
