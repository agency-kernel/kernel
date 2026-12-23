//! Extending pairs over HTTP (f-pair-extend, `mod_occurrences::pairs`): `POST /v1/pairs/{id}/extend` runs every series of
//! one pair on to a later last day; `POST /v1/pairs/extend` does it for several, each on its own, and answers one outcome
//! per pair in the order sent. Both answer the sessions added and the dates left out because their slot is taken, and
//! both preview (`?dry_run=true`).
use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use kernel_api::{NaiveDate, Reason, Uuid};
use mod_occurrences::pairs::Extended;
use serde::Deserialize;
use serde_json::{Value as J, json};

use crate::api::{id, occ_json, rfc};
use crate::modules::{previewed, run_of};
use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/pairs/{id}/extend", post(extend))
        .route("/v1/pairs/extend", post(extend_all))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct One {
    until_on: NaiveDate,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Many {
    ids: Vec<Uuid>,
    until_on: NaiveDate,
}

fn errors(r: Reason) -> Vec<J> {
    r.each()
        .into_iter()
        .map(|x| json!({ "code": x.code, "params": x.params }))
        .collect()
}

fn extended(e: &Extended) -> J {
    json!({
        "items": e.added.iter().map(occ_json).collect::<Vec<_>>(),
        "blocked": e.blocked.iter().map(|b| json!({
            "series_id": b.series_id, "starts_at": rfc(b.starts_at),
            "code": b.why.code, "params": b.why.params,
        })).collect::<Vec<_>>(),
        "stopped": e.stopped.iter().map(|(series, on)| json!({ "series_id": series, "ends_on": on }))
            .collect::<Vec<_>>(),
    })
}

async fn extend(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(b): Json<One>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = run_of(&p)?;
    let planner = s.planner()?.with_run(run);
    let e = planner.extend_pair(&c, id(&i)?, b.until_on).await?;
    Ok(Json(previewed(run, extended(&e))))
}

async fn extend_all(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(b): Json<Many>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = run_of(&p)?;
    let planner = s.planner()?.with_run(run);
    let done = planner.extend_pairs(&c, &b.ids, b.until_on).await?;
    let results: Vec<J> = done
        .iter()
        .enumerate()
        .map(|(i, (id, r))| {
            let mut j = match r {
                Ok(e) => extended(e),
                Err(e) => json!({ "code": e.reason().code, "errors": errors(e.reason()) }),
            };
            j["item"] = json!(i);
            j["id"] = json!(id);
            j["outcome"] = json!(if r.is_ok() { "ok" } else { "refused" });
            j
        })
        .collect();
    Ok(Json(previewed(run, json!({ "results": results }))))
}
