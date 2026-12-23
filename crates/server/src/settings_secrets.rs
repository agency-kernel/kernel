//! `/v1/settings/secrets`: a tenant's provider secrets (ADR 034), write only. `GET` says for each declared secret key
//! whether it is set, its version, who set it and when; `PUT /{name}` sets or replaces one; `DELETE /{name}` removes
//! it. The kernel decides access (the settings door), the name, the size and the sealing; no answer of this edge ever
//! holds a value, a part of one or its length. The body is read as plain JSON and the value taken out by hand, so no
//! parse error can quote it.
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use axum::{Json, Router};
use kernel::secrets::{SecretState, SecretValue};
use kernel_api::{PortError, Reason};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

const VALUE: &str = "value";

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/settings/secrets", get(list))
        .route(
            "/v1/settings/secrets/{name}",
            axum::routing::put(set).delete(remove),
        )
}

fn state_json(s: &Shared, x: &SecretState) -> J {
    json!({
        "name": x.name,
        "label": s.manifest.labels.get(&x.label).cloned().unwrap_or_else(|| x.label.clone()),
        "set": x.set,
        "version": x.version,
        "set_by": x.set_by,
        "set_at": x.set_at,
    })
}

async fn list(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let items = s.kernel.secrets(&c).await?;
    let items: Vec<J> = items.iter().map(|x| state_json(&s, x)).collect();
    Ok(Json(json!({ "items": items })))
}

fn invalid(r: Reason) -> Problem {
    Problem(PortError::Invalid(r))
}

/// `{ "value": "<text>" }`, nothing else. The value never appears in a refusal.
fn value_of(body: J) -> Result<SecretValue, Problem> {
    let J::Object(mut m) = body else {
        return Err(invalid(
            Reason::new("field.wrong_type").with("field", VALUE),
        ));
    };
    if let Some(k) = m.keys().find(|k| *k != VALUE) {
        return Err(invalid(
            Reason::new("field.unknown").with("field", k.as_str()),
        ));
    }
    match m.remove(VALUE) {
        Some(J::String(v)) => Ok(SecretValue::new(v)),
        None | Some(J::Null) => Err(invalid(Reason::new("field.missing").with("field", VALUE))),
        Some(_) => Err(invalid(
            Reason::new("field.wrong_type").with("field", VALUE),
        )),
    }
}

async fn set(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(name): Path<String>,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let value = value_of(body)?;
    let x = s.kernel.set_secret(&c, &name, value).await?;
    Ok(Json(state_json(&s, &x)))
}

async fn remove(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(name): Path<String>,
) -> Result<StatusCode, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    s.kernel.delete_secret(&c, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}
