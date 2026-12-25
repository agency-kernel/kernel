//! Every tenant's provider connections over HTTP (ADR 037 decision 3): the state of each, and nothing else of it.
use axum::extract::State;
use axum::{Extension, Json};
use serde_json::{Value as J, json};

use super::By;
use crate::{Problem, Shared};

pub(super) async fn list(State(s): State<Shared>, Extension(o): By) -> Result<Json<J>, Problem> {
    let items: Vec<J> = s
        .kernel
        .provider_health(&o)
        .await?
        .iter()
        .map(|h| {
            let connections: Vec<J> = h
                .connections
                .iter()
                .flatten()
                .map(|(kind, c)| {
                    json!({
                        "kind": kind, "provider": c.provider, "state": c.state.as_str(),
                        "last_failure": c.last_failure, "changed_at": c.changed_at,
                    })
                })
                .collect();
            if let Err(why) = &h.connections {
                eprintln!("connection health: tenant {} not read: {why}", h.tenant.id);
            }
            json!({
                "id": h.tenant.id, "name": h.tenant.name, "environment": h.tenant.environment,
                "suspended_at": h.tenant.suspended_at, "reachable": h.connections.is_ok(),
                "connections": connections,
            })
        })
        .collect();
    Ok(Json(json!({ "items": items })))
}
