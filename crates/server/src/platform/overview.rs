//! The numbers of the operators' home page over HTTP (ADR 029).
use axum::extract::State;
use axum::{Extension, Json};
use serde_json::{Value as J, json};

use super::By;
use crate::{Problem, Shared};

pub(super) async fn read(State(s): State<Shared>, Extension(o): By) -> Result<Json<J>, Problem> {
    let n = s.kernel.platform_overview(&o).await?;
    Ok(Json(json!({
        "tenants_active": n.tenants_active, "tenants_suspended": n.tenants_suspended,
        "support_live": n.support_live, "support_waiting": n.support_waiting,
        "operator_requests_waiting": n.operator_requests_waiting,
        "unreachable": n.unreachable,
    })))
}
