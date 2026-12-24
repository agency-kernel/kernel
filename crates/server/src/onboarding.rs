//! `/v1/onboarding`: the onboarding module's routes (ADR 032). A person's dossier is read as the caller: a person
//! the caller may not see answers `record.not_found`, like an unknown id.
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use kernel_api::Uuid;
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/onboarding/{id}", get(dossier))
}

/// `{journey, status, steps: [{id, state, done_on, by, kind}]}`, the steps in the journey's order.
async fn dossier(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(id): Path<Uuid>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let d = s.onboarding().dossier(&c, id).await?;
    Ok(Json(json!({
        "journey": d.journey,
        "status": d.status,
        "steps": d.steps.iter().map(|x| json!({
            "id": x.id, "state": x.phase.as_str(), "done_on": x.done_on,
            "by": x.by, "kind": x.kind,
        })).collect::<Vec<_>>(),
    })))
}
