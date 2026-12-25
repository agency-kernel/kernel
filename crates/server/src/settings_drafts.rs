//! Tenant config drafts and versions over HTTP (ADR 029 decision 6, `kernel::config_versions`): the draft (read,
//! save, discard), publish with a reason, the published versions, and restore of one as a new version. The kernel
//! decides access (Cedar `view` / `edit` on the tenant's `Settings`, a tenant-wide admin to write), the checks, the
//! version and what a secret shows; this edge only parses bodies and shapes the JSON. No key name appears here.
use std::collections::BTreeMap;

use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use kernel::config_versions::{ConfigDraft, ConfigVersion, DraftDoc};
use kernel_api::{PortError, Reason};
use serde_json::{Map, Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route(
            "/v1/settings/draft",
            get(read_draft).put(save).delete(discard),
        )
        .route("/v1/settings/draft/publish", post(publish))
        .route("/v1/settings/versions", get(versions))
        .route("/v1/settings/restore", post(restore))
}

fn invalid(code: &str, field: &str) -> Problem {
    Problem(PortError::Invalid(Reason::new(code).with("field", field)))
}

/// The body as an object with only `allowed` keys.
fn object(body: J, allowed: &[&str]) -> Result<Map<String, J>, Problem> {
    let J::Object(m) = body else {
        return Err(invalid("field.wrong_type", allowed[0]));
    };
    if let Some(k) = m.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(invalid("field.unknown", k));
    }
    Ok(m)
}

fn int(m: &Map<String, J>, f: &str) -> Result<i64, Problem> {
    match m.get(f) {
        None | Some(J::Null) => Err(invalid("field.missing", f)),
        Some(v) => v.as_i64().ok_or_else(|| invalid("field.wrong_type", f)),
    }
}

/// `reason` as text; an absent one is empty, like an empty one: the kernel refuses it (`config.reason_required`)
/// where a typed reason is needed and generates one where it is not (a low-risk publish, ADR 029 amendment).
fn reason(m: &Map<String, J>) -> Result<String, Problem> {
    match m.get("reason") {
        None | Some(J::Null) => Ok(String::new()),
        Some(J::String(s)) => Ok(s.clone()),
        Some(_) => Err(invalid("field.wrong_type", "reason")),
    }
}

fn draft_json(d: &ConfigDraft) -> J {
    let changes: Map<String, J> = d
        .changes
        .iter()
        .map(|(k, v)| (k.clone(), v.clone().unwrap_or(J::Null)))
        .collect();
    json!({ "base_version": d.base_version, "changes": changes })
}

fn doc_json(d: &DraftDoc) -> J {
    json!({ "draft": d.draft.as_ref().map(draft_json), "version": d.version })
}

fn version_json(v: &ConfigVersion) -> J {
    json!({
        "version": v.version,
        "reason": v.reason,
        "reason_generated": v.reason_generated,
        "published_by": v.published_by,
        "published_at": v.published_at.to_rfc3339(),
        "restored_from": v.restored_from,
        "overlay": v.overlay,
    })
}

async fn read_draft(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    Ok(Json(doc_json(&s.kernel.config_draft(&c).await?)))
}

/// `{ "base_version": n, "changes": { "<key>": <value or null> } }`, nothing else.
async fn save(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let m = object(body, &["base_version", "changes"])?;
    let base_version = int(&m, "base_version")?;
    let changes: BTreeMap<String, Option<J>> = match m.get("changes") {
        Some(J::Object(o)) => o
            .iter()
            .map(|(k, v)| (k.clone(), (!v.is_null()).then(|| v.clone())))
            .collect(),
        None => BTreeMap::new(),
        Some(_) => return Err(invalid("field.wrong_type", "changes")),
    };
    let d = s
        .kernel
        .save_config_draft(
            &c,
            ConfigDraft {
                base_version,
                changes,
            },
        )
        .await?;
    Ok(Json(
        json!({ "draft": draft_json(&d), "version": base_version }),
    ))
}

async fn discard(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    s.kernel.discard_config_draft(&c).await?;
    Ok(Json(json!({ "draft": null })))
}

/// `{ "reason": "..." }` (optional when every change is low or medium risk): the new version.
async fn publish(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let m = object(body, &["reason"])?;
    let v = s.kernel.publish_config_draft(&c, &reason(&m)?).await?;
    Ok(Json(json!({ "version": v })))
}

async fn versions(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let (items, version) = s.kernel.config_history(&c).await?;
    let items: Vec<J> = items.iter().map(version_json).collect();
    Ok(Json(json!({ "items": items, "version": version })))
}

/// `{ "version": n, "reason": "..." }`: the new version.
async fn restore(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let m = object(body, &["version", "reason"])?;
    let from = int(&m, "version")?;
    let v = s
        .kernel
        .restore_config_version(&c, from, &reason(&m)?)
        .await?;
    Ok(Json(json!({ "version": v })))
}
