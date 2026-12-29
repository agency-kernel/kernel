//! `/v1/filter-catalogue/{entity}`: every filter an agency may add to a list, and those it may not with the reason
//! (ADR 039, `kernel::filter_catalogue`). For who may edit the tenant's settings; names only, never a record's value.
use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use kernel::filter_catalogue::{Choice, Entry, Label};
use kernel::ui_overlays::Surface;
use serde_json::{Value as J, json};

use crate::records::bp;
use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/filter-catalogue/{entity}", get(read))
        .route("/v1/filter-catalogue/{entity}/cost", get(cost))
}

async fn read(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(e): Path<String>,
    Query(q): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    let locale = q.get("locale").map(String::as_str);
    let found = s.kernel.filter_catalogue(&c, s.manifest, b, locale).await?;
    let over = s.kernel.screen_labels(&c).await?;
    let word = |l: &Label| match l {
        Label::Text(t) => t.clone(),
        Label::Key(k) => over
            .text(s.manifest, k, locale, Surface::BackOffice)
            .or_else(|| s.manifest.label_in(k, locale).map(str::to_string))
            .unwrap_or_else(|| k.clone()),
    };
    let options = |f: &Entry| -> Vec<J> {
        let worded =
            |o: &Choice| json!({ "value": o.value, "label": word(&o.label), "retired": o.retired });
        f.options.iter().map(worded).collect()
    };
    let filters: Vec<J> = found
        .iter()
        .map(|f| {
            json!({ "field": f.field, "label": word(&f.label), "group": f.group,
                "through": f.through.as_ref().map(word), "looks": f.looks, "operators": f.operators, "options": options(f),
                "internal": f.internal, "declared": f.declared, "used_on": f.used_on, "refused": f.refused })
        })
        .collect();
    let (per_block, find_min) = s.kernel.filter_limits();
    Ok(Json(json!({ "entity": b.entity, "filters": filters,
        "limits": { "per_block": per_block, "find_min": find_min } })))
}

/// `?field=`: what a filter on it would cost on the agency's own data (`fine`, `slow`, `refused`), or null for one the
/// list takes already.
async fn cost(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(e): Path<String>,
    Query(q): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    let field = q.get("field").map_or("", String::as_str);
    let cost = s.kernel.filter_cost(&c, s.manifest, b, field).await?;
    Ok(Json(json!({ "field": field, "cost": cost })))
}
