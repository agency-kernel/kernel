//! Who works with whom in an in-person group session (`/v1/occurrences/{id}/assignment`, module
//! `mod_occurrences::assignment`): the proposal, and what staff save.
use std::collections::{BTreeMap, BTreeSet};

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use kernel_api::{PortError, Reason, Uuid};
use mod_occurrences::Run;
use mod_occurrences::assignment::Proposal;
use serde::Deserialize;
use serde_json::{Value as J, json};

use crate::{Problem, Shared, api, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/occurrences/{id}/assignment", get(propose).put(save))
}

async fn propose(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let p = api::occurrences(&s)
        .propose_assignment(&c, s.manifest, api::id(&i)?)
        .await?;
    Ok(Json(json_of(&p)))
}

fn json_of(p: &Proposal) -> J {
    let parts: Vec<J> = p
        .parts
        .iter()
        .zip(&p.split.parts)
        .map(|(part, pupils)| {
            let pupils: Vec<J> = pupils
                .iter()
                .map(|(who, why)| json!({ "party_id": who, "because": why.as_str() }))
                .collect();
            json!({
                "occurrence_id": part.id, "provider_id": part.provider, "frozen": part.closed, "now": part.now,
                "pupils": pupils,
            })
        })
        .collect();
    json!({ "version": p.version, "parts": parts, "left": p.split.left, "truncated": p.truncated })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveBody {
    version: i64,
    parts: Vec<PartBody>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PartBody {
    occurrence_id: Uuid,
    pupils: BTreeSet<Uuid>,
}

async fn save(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(b): Json<SaveBody>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = crate::modules::run_of(&p)?;
    let id = api::id(&i)?;
    let mut wanted = BTreeMap::new();
    for part in b.parts {
        if wanted.insert(part.occurrence_id, part.pupils).is_some() {
            let twice = Reason::new("assignment.unknown_part").with("field", "parts");
            return Err(Problem(PortError::Invalid(
                twice.with("id", part.occurrence_id.to_string()),
            )));
        }
    }
    let module = api::occurrences(&s).with_run(run);
    module
        .with_roster(s.manifest)?
        .save_assignment(&c, id, b.version, wanted)
        .await?;
    if run == Run::Preview {
        return Ok(Json(json!({ "dry_run": true })));
    }
    let p = api::occurrences(&s)
        .propose_assignment(&c, s.manifest, id)
        .await?;
    Ok(Json(json_of(&p)))
}
