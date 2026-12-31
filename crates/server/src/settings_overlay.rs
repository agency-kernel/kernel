//! A tenant's policy overlay over HTTP (ADR 004, k-policy-overlay branch 2, `kernel::policy_overlay_store`): its
//! published versions, a publish of grants with a reason, and a restore of a version as a new one. The kernel decides
//! access (a settings reader to list; a tenant-wide admin to write, judged on the pack's set alone), the checks and
//! the version; this edge only parses bodies and shapes the JSON.
use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use kernel::policy_overlay::Grant;
use kernel::policy_overlay_store::OverlayVersion;
use kernel_api::{PortError, Reason};
use serde_json::{Map, Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/settings/access/overlay", get(versions))
        .route("/v1/settings/access/overlay/publish", post(publish))
        .route("/v1/settings/access/overlay/restore", post(restore))
}

fn invalid(code: &str, field: &str) -> Problem {
    Problem(PortError::Invalid(Reason::new(code).with("field", field)))
}

/// The body as an object with exactly the `allowed` keys, each present.
fn object(body: J, allowed: &[&str]) -> Result<Map<String, J>, Problem> {
    let J::Object(m) = body else {
        return Err(invalid("field.wrong_type", allowed[0]));
    };
    if let Some(k) = m.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(invalid("field.unknown", k));
    }
    if let Some(k) = allowed.iter().find(|k| m.get(**k).is_none_or(J::is_null)) {
        return Err(invalid("field.missing", k));
    }
    Ok(m)
}

fn text(m: &Map<String, J>, f: &str) -> Result<String, Problem> {
    m[f].as_str()
        .map(str::to_string)
        .ok_or_else(|| invalid("field.wrong_type", f))
}

fn version_json(v: &OverlayVersion) -> J {
    json!({
        "version": v.version,
        "kind": v.kind,
        "reason": v.reason,
        "published_by": v.published_by,
        "published_at": v.published_at.to_rfc3339(),
        "restored_from": v.restored_from,
        "grants": v.grants,
    })
}

/// Every published version, newest first: the first is the live one.
async fn versions(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let items: Vec<J> = s
        .kernel
        .overlay_versions(&c)
        .await?
        .iter()
        .map(version_json)
        .collect();
    Ok(Json(json!({ "items": items })))
}

/// `{ "grants": [ { "effect", "role", "action", "entity", "reach" } ], "reason": "..." }`: the new version.
async fn publish(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let m = object(body, &["grants", "reason"])?;
    let grants: Vec<Grant> = serde_json::from_value(m["grants"].clone())
        .map_err(|_| invalid("field.wrong_type", "grants"))?;
    let v = s
        .kernel
        .publish_overlay(&c, &grants, &text(&m, "reason")?)
        .await?;
    Ok(Json(json!({ "version": v })))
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
    let from = m["version"]
        .as_i64()
        .ok_or_else(|| invalid("field.wrong_type", "version"))?;
    let v = s
        .kernel
        .restore_overlay(&c, from, &text(&m, "reason")?)
        .await?;
    Ok(Json(json!({ "version": v })))
}
