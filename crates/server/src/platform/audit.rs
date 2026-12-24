//! The audit log over HTTP (ADR 029 item 4): `GET /v1/audit` for a tenant's own admins, `GET /v1/platform/audit` for
//! operators. Newest first; `next` of a full page goes back as `before`.
use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use kernel::platform::audit::{AuditCursor, AuditEntry, AuditPage, AuditScope};
use kernel_api::{PortError, Reason, TenantId};
use serde_json::{Value as J, json};

use super::By;
use crate::{Problem, Shared, ctx};

/// `tenant=` of the operators' log: the platform's own rows.
const PLATFORM_ONLY: &str = "platform";

fn bad(field: &str) -> Problem {
    Problem(PortError::Invalid(
        Reason::new("field.wrong_type").with("field", field),
    ))
}

/// `before=<at>_<id>` and `limit=<n>`; `allowed` names the route's other parameters, anything else is refused.
fn page_of(p: &BTreeMap<String, String>, allowed: &[&str]) -> Result<AuditPage, Problem> {
    if let Some(k) = p
        .keys()
        .find(|k| !["before", "limit"].contains(&k.as_str()) && !allowed.contains(&k.as_str()))
    {
        return Err(Problem(PortError::Invalid(
            Reason::new("field.unknown").with("field", k.as_str()),
        )));
    }
    let before = p
        .get("before")
        .map(|v| {
            let (at, id) = v.split_once('_')?;
            Some(AuditCursor {
                at: chrono::DateTime::from_timestamp_micros(at.parse().ok()?)?,
                id: id.parse().ok()?,
            })
        })
        .map(|c| c.ok_or_else(|| bad("before")))
        .transpose()?;
    let limit = p
        .get("limit")
        .map(|v| v.parse::<i64>().ok().filter(|n| *n > 0))
        .map(|n| n.ok_or_else(|| bad("limit")))
        .transpose()?;
    Ok(AuditPage { before, limit })
}

fn list(items: &[AuditEntry]) -> Json<J> {
    // The next page starts after the last row; a caller stops at an empty page.
    let next = items
        .last()
        .map(|e| format!("{}_{}", e.at.timestamp_micros(), e.id));
    let items: Vec<J> = items
        .iter()
        .map(|e| {
            json!({
                "id": e.id, "tenant": e.tenant, "at": e.at, "by_operator": e.by_operator, "actor": e.actor,
                "actor_email": e.actor_email, "action": e.action, "object": e.object, "from": e.from, "to": e.to,
                "reason": e.reason, "reason_generated": e.reason_generated,
            })
        })
        .collect();
    Json(json!({ "items": items, "next": next }))
}

pub(super) async fn of_tenant(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let page = page_of(&p, &[])?;
    Ok(list(&s.kernel.tenant_audit(&c, page).await?))
}

/// `tenant=<id>` one tenant's rows, `tenant=platform` the platform's own, neither: all of them.
pub(super) async fn of_platform(
    State(s): State<Shared>,
    axum::Extension(o): By,
    Query(p): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let page = page_of(&p, &["tenant"])?;
    let scope = match p.get("tenant").map(String::as_str) {
        None => AuditScope::All,
        Some(PLATFORM_ONLY) => AuditScope::Platform,
        Some(t) => AuditScope::Tenant(TenantId(t.parse().map_err(|_| bad("tenant"))?)),
    };
    Ok(list(&s.kernel.platform_audit(&o, scope, page).await?))
}
