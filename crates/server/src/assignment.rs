//! Who works with whom in an in-person group session (`/v1/occurrences/{id}/assignment`, module
//! `mod_occurrences::assignment`): the proposal.
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use mod_occurrences::assignment::Proposal;
use serde_json::{Value as J, json};

use crate::{Problem, Shared, api, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/occurrences/{id}/assignment", get(propose))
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
