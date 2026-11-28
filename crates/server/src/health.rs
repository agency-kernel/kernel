//! Health endpoints of the `api` role (ADR 027), outside the edge limits, the module gate and authentication:
//! the platform's probes carry no token.
//! - `/livez`: the process is up and serving. Never touches the database, so a database outage does not get
//!   healthy instances restarted.
//! - `/readyz`: the shared database is reachable as the app role and at this build's migration version
//!   (`kernel::Kernel::ready`). Packs are validated before the server listens, so a server that answers has its
//!   packs loaded. A refusal is a 503 problem (`ready.database_unreachable`, `ready.migrations_behind`). A dedicated
//!   database that is not ready only affects its own tenants: the answer stays 200 and lists it under `degraded`
//!   (`database`, `code`, `params`), so one tenant's database never takes every instance out of rotation.
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use kernel_api::{PortError, Reason};

use crate::{Problem, Shared};

/// How long `/readyz` waits for the database before answering unready: below any probe timeout a platform sets,
/// so a hung database reads as unready instead of a probe timeout.
const READY_WAIT: Duration = Duration::from_secs(2);

pub fn routes() -> axum::Router<Shared> {
    axum::Router::new()
        .route("/livez", get(livez))
        .route("/readyz", get(readyz))
}

async fn livez() -> Response {
    Json(serde_json::json!({ "status": "live" })).into_response()
}

async fn readyz(State(s): State<Shared>) -> Response {
    match tokio::time::timeout(READY_WAIT, s.kernel.ready()).await {
        Ok(Ok(degraded)) if degraded.is_empty() => {
            Json(serde_json::json!({ "status": "ready" })).into_response()
        }
        Ok(Ok(degraded)) => Json(serde_json::json!({
            "status": "ready",
            "degraded": degraded
                .into_iter()
                .map(|(database, r)| serde_json::json!({
                    "database": database, "code": r.code, "params": r.params,
                }))
                .collect::<Vec<_>>(),
        }))
        .into_response(),
        Ok(Err(e)) => Problem(PortError::from(e)).into_response(),
        Err(_) => Problem(PortError::Unavailable(
            Reason::new("ready.database_unreachable").with("database", "timeout"),
        ))
        .into_response(),
    }
}
