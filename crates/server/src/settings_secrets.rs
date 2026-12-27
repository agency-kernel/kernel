//! `/v1/settings/secrets`: a tenant's provider secrets (ADR 034), write only. `GET` says for each declared secret key
//! whether it is set, its version, who set it and when; `PUT /{name}` sets or replaces one; `DELETE /{name}` removes
//! it. The kernel decides access (the settings door), the name, the size and the sealing; no answer of this edge ever
//! holds a value, a part of one or its length. The body is read as plain JSON and the value taken out by hand, so no
//! parse error can quote it.
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use axum::{Json, Router};
use kernel::secrets::{SecretState, SecretValue};
use kernel_api::{PortError, Reason};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

const VALUE: &str = "value";
const REASON: &str = "reason";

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

/// `{ "value": "<text>", "reason"?: "<text>" }`, nothing else. The value never appears in a refusal.
fn value_of(body: J) -> Result<(SecretValue, Option<String>), Problem> {
    let J::Object(mut m) = body else {
        return Err(invalid(
            Reason::new("field.wrong_type").with("field", VALUE),
        ));
    };
    if let Some(k) = m.keys().find(|k| ![VALUE, REASON].contains(&k.as_str())) {
        return Err(invalid(
            Reason::new("field.unknown").with("field", k.as_str()),
        ));
    }
    let reason = take_reason(&mut m)?;
    match m.remove(VALUE) {
        Some(J::String(v)) => Ok((SecretValue::new(v), reason)),
        None | Some(J::Null) => Err(invalid(Reason::new("field.missing").with("field", VALUE))),
        Some(_) => Err(invalid(
            Reason::new("field.wrong_type").with("field", VALUE),
        )),
    }
}

/// The person's words for the audit log, which may be left out (ADR 029 item 4).
pub(crate) fn take_reason(m: &mut serde_json::Map<String, J>) -> Result<Option<String>, Problem> {
    match m.remove(REASON) {
        None | Some(J::Null) => Ok(None),
        Some(J::String(r)) => Ok(Some(r)),
        Some(_) => Err(invalid(
            Reason::new("field.wrong_type").with("field", REASON),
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
    let (value, reason) = value_of(body)?;
    let x = s
        .kernel
        .change_secret(&c, &name, value, reason.as_deref())
        .await?;
    Ok(Json(state_json(&s, &x)))
}

/// No body (or `null`), or `{ "reason"?: "<text>" }`.
async fn remove(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(name): Path<String>,
    body: Bytes,
) -> Result<StatusCode, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let mut m = match serde_json::from_slice(&body) {
        _ if body.is_empty() => Default::default(),
        Ok(J::Null) => Default::default(),
        Ok(J::Object(m)) => m,
        _ => {
            return Err(invalid(
                Reason::new("field.wrong_type").with("field", "body"),
            ));
        }
    };
    let reason = take_reason(&mut m)?;
    if let Some(k) = m.keys().next() {
        return Err(invalid(
            Reason::new("field.unknown").with("field", k.as_str()),
        ));
    }
    s.kernel.delete_secret(&c, &name, reason.as_deref()).await?;
    Ok(StatusCode::NO_CONTENT)
}
