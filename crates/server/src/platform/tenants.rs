//! The platform's tenants over HTTP (ADR 029 item 2): the list, and suspending one or letting it back in, with a reason.
use axum::extract::{Path, State};
use axum::{Extension, Json};
use kernel::platform::tenants::TenantItem;
use kernel_api::{PortError, Reason, TenantId};
use serde_json::{Value as J, json};

use super::By;
use crate::{Problem, Shared};

/// The tenant's state, in the answer and in the request.
const SUSPENDED: &str = "suspended";

fn shown(t: &TenantItem) -> J {
    json!({
        "id": t.id, "name": t.name, "environment": t.environment, "placement": t.placement,
        SUSPENDED: t.suspended_at.is_some(), "suspended_at": t.suspended_at,
    })
}

pub(super) async fn list(State(s): State<Shared>, Extension(o): By) -> Result<Json<J>, Problem> {
    let items: Vec<J> = s.kernel.tenants(&o).await?.iter().map(shown).collect();
    Ok(Json(json!({ "items": items })))
}

/// `{"suspended": true, "reason": "..."}`: both, and nothing else.
fn status_of(body: &J) -> Result<(bool, &str), Problem> {
    let no = |code: &str, field: &str| {
        Problem(PortError::Invalid(Reason::new(code).with("field", field)))
    };
    let m = body
        .as_object()
        .ok_or_else(|| no("field.wrong_type", "body"))?;
    if let Some(k) = m
        .keys()
        .find(|k| ![SUSPENDED, "reason"].contains(&k.as_str()))
    {
        return Err(no("field.unknown", k));
    }
    let of = |field: &str| m.get(field).ok_or_else(|| no("field.missing", field));
    Ok((
        of(SUSPENDED)?
            .as_bool()
            .ok_or_else(|| no("field.wrong_type", SUSPENDED))?,
        of("reason")?
            .as_str()
            .ok_or_else(|| no("field.wrong_type", "reason"))?,
    ))
}

/// Suspends a tenant or lets it back in; asking for the state it has changes nothing.
pub(super) async fn set_status(
    State(s): State<Shared>,
    Extension(o): By,
    Path(id): Path<String>,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    // An id that is none and one nobody has answer the same.
    let id = id
        .parse()
        .map_err(|_| Problem(PortError::Refused(Reason::new("platform.unknown_tenant"))))?;
    let (suspended, reason) = status_of(&body)?;
    let t = s
        .kernel
        .set_tenant_suspended(&o, TenantId(id), suspended, reason)
        .await?;
    Ok(Json(shown(&t)))
}
