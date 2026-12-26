//! `/v1/onboarding`: the onboarding module's routes (ADR 032). A person's dossier is read as the caller: a person
//! the caller may not see answers `record.not_found`, like an unknown id.
use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use kernel::ui_overlays::{Surface, Texts};
use kernel_api::Uuid;
use manifest::Manifest;
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/onboarding/{id}", get(dossier))
        .route("/v1/onboarding/{id}/steps/{step}", post(step))
        .route("/v1/onboarding/{id}/training", post(trained))
}

/// `{journey, status, label, status_label, steps: [{id, state, done_on, by, kind, needs_training, label}]}`, the steps in the
/// journey's order. The labels are in `?locale=` on the app surface, the tenant's overrides first, as `/v1/meta`
/// gives an entity's: a client shows them as they come and names nothing of the pack.
async fn dossier(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(id): Path<Uuid>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let d = s.onboarding(&c).await?.dossier(&c, id).await?;
    answer(&s, &c, &d, &p).await
}

/// Step `step` of the person's journey done today (the tenant's day, never a date the client sends: an acceptance
/// cannot be backdated), as the caller; answers the new dossier like the read. ADR 032 part 2: an acceptance is the
/// person's own, a review the staff's, a step only once and only once every step it comes after is done.
async fn step(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((id, step)): Path<(Uuid, String)>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let today = s.clock.now(c.tenant).date_naive();
    let d = s.onboarding(&c).await?.step(&c, id, &step, today).await?;
    answer(&s, &c, &d, &p).await
}

/// The person completed the training elsewhere, today: staff checked the certificate on their record (ADR 044).
async fn trained(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(id): Path<Uuid>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let today = s.clock.now(c.tenant).date_naive();
    let d = s.onboarding(&c).await?.trained(&c, id, today).await?;
    answer(&s, &c, &d, &p).await
}

async fn answer(
    s: &Shared,
    c: &kernel_api::RequestCtx,
    d: &mod_onboarding::Dossier,
    p: &BTreeMap<String, String>,
) -> Result<Json<J>, Problem> {
    let over = s.kernel.screen_labels(c).await?;
    let tr = |key: Option<&str>| label(s.manifest, &over, key, p.get("locale").map(String::as_str));
    let j = s
        .manifest
        .onboarding
        .journeys
        .iter()
        .find(|j| j.id == d.journey);
    Ok(Json(json!({
        "journey": d.journey,
        "label": tr(j.map(|j| j.label.as_str())),
        "status": d.status,
        "status_label": tr(j.and_then(|j| j.status.iter().find(|r| r.id == d.status)).map(|r| r.label.as_str())),
        "steps": d.steps.iter().map(|x| json!({
            "id": x.id, "state": x.phase.as_str(), "done_on": x.done_on,
            "by": x.by, "kind": x.kind, "needs_training": x.needs_training,
            "label": tr(j.and_then(|j| j.steps.iter().find(|st| st.id == x.id)).map(|st| st.label.as_str())),
        })).collect::<Vec<_>>(),
    })))
}

/// The text of a declared label key in `locale`, else the key; null for a key the journey does not declare.
fn label(m: &Manifest, over: &Texts, key: Option<&str>, locale: Option<&str>) -> J {
    key.map_or(J::Null, |k| {
        J::from(
            over.text(m, k, locale, Surface::App)
                .unwrap_or_else(|| k.to_string()),
        )
    })
}
