//! `/v1/me/devices`: the signed-in person's own push devices (ADR 045, `kernel::push_devices`). The kernel decides
//! everything: whose device (the caller's only, never a person named in the request), one token for one person, the
//! device limit, the Cedar action on the caller's `Devices`. No answer holds a token.
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use kernel_api::{PortError, Reason};
use serde::Deserialize;
use serde_json::Value as J;
use uuid::Uuid;

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/me/devices", get(list)).route(
        "/v1/me/devices/{device}",
        axum::routing::put(put).delete(delete),
    )
}

/// A registration: the token the phone or browser gave the app, and the platform.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registration {
    token: String,
    platform: String,
}

/// The caller's devices, seen last first.
async fn list(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    Ok(Json(s.kernel.devices(&c).await?))
}

/// Registers or refreshes the caller's device; answers their devices. The path and the body are read after the
/// session, so a caller who is not signed in is told so (401) before anything about the request.
async fn put(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(device): Path<String>,
    body: Bytes,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let device = device_id(&device)?;
    let r: Registration = serde_json::from_slice(&body).map_err(|_| wrong("body"))?;
    Ok(Json(
        s.kernel
            .put_device(&c, device, &r.token, &r.platform)
            .await?,
    ))
}

/// Removes the caller's device (signing out on it); answers their devices.
async fn delete(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(device): Path<String>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let device = device_id(&device)?;
    Ok(Json(s.kernel.delete_device(&c, device).await?))
}

fn wrong(field: &str) -> Problem {
    Problem(PortError::Invalid(
        Reason::new("field.wrong_type").with("field", field),
    ))
}

fn device_id(s: &str) -> Result<Uuid, Problem> {
    Uuid::parse_str(s).map_err(|_| wrong("device"))
}
