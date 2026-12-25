//! Operators invited and removed over HTTP (ADR 029 item 1): an admin asks, a second one confirms, either takes it back,
//! and the invited person joins with their own operator token.
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::{Extension, Json};
use kernel::platform::requests::OperatorRequest;
use kernel_api::{PortError, Reason, Uuid};
use serde_json::{Value as J, json};

use super::By;
use super::support::{fields, reason, refused};
use super::tenants::no;
use crate::auth::Auth;
use crate::{Problem, Shared};

type Res = Result<Json<J>, Problem>;

fn shown(q: &OperatorRequest) -> J {
    json!({
        "id": q.id, "kind": if q.operator.is_some() { "remove" } else { "add" }, "state": q.state,
        "operator": q.operator, "email": q.email, "role": q.role, "reason": q.reason,
        "requested_by": q.requested_by, "requested_email": q.requested_email, "requested_at": q.requested_at,
        "lapses_at": q.lapses_at, "approved_by": q.approved_by, "approved_email": q.approved_email,
        "approved_at": q.approved_at, "ended_at": q.ended_at, "ended_by": q.ended_by, "used_at": q.used_at,
    })
}

fn text<'a>(m: &'a serde_json::Map<String, J>, f: &str) -> Result<&'a str, Problem> {
    m.get(f)
        .ok_or_else(|| no("field.missing", f))?
        .as_str()
        .ok_or_else(|| no("field.wrong_type", f))
}

fn id_of(id: &str, code: &str) -> Result<Uuid, Problem> {
    id.parse().map_err(|_| refused(code))
}

pub(super) async fn list(State(s): State<Shared>, Extension(o): By) -> Res {
    let l = s.kernel.operator_requests(&o).await?;
    Ok(Json(
        json!({ "items": l.iter().map(shown).collect::<Vec<_>>() }),
    ))
}

/// `{"email": "...", "role": "...", "reason": "..."}` invites; `{"operator": "<id>", "reason": "..."}` removes.
pub(super) async fn request(
    State(s): State<Shared>,
    Extension(o): By,
    Json(body): Json<J>,
) -> Result<(StatusCode, Json<J>), Problem> {
    let q = if body.get("operator").is_some() {
        let m = fields(&body, &["operator", "reason"])?;
        let who = id_of(text(m, "operator")?, "platform.unknown_operator")?;
        s.kernel.remove_operator(&o, who, reason(m)?).await?
    } else {
        let m = fields(&body, &["email", "role", "reason"])?;
        s.kernel
            .invite_operator(&o, text(m, "email")?, text(m, "role")?, reason(m)?)
            .await?
    };
    Ok((StatusCode::CREATED, Json(shown(&q))))
}

/// `{"reason": "..."}`, by an admin who did not ask for it.
pub(super) async fn countersign(
    State(s): State<Shared>,
    Extension(o): By,
    Path(id): Path<String>,
    Json(body): Json<J>,
) -> Res {
    let why = reason(fields(&body, &["reason"])?)?;
    let id = id_of(&id, "platform.no_request")?;
    Ok(Json(shown(
        &s.kernel.countersign_operator(&o, id, why).await?,
    )))
}

/// `{"reason": "..."}`.
pub(super) async fn end(
    State(s): State<Shared>,
    Extension(o): By,
    Path(id): Path<String>,
    Json(body): Json<J>,
) -> Res {
    let why = reason(fields(&body, &["reason"])?)?;
    let id = id_of(&id, "platform.no_request")?;
    Ok(Json(shown(
        &s.kernel.end_operator_request(&o, id, why).await?,
    )))
}

/// The invited person joins. Outside the guard, since they are no operator yet: an operator token is needed all the same.
pub(super) async fn join(State(s): State<Shared>, h: HeaderMap, Path(id): Path<String>) -> Res {
    let Auth::Oidc(door) = &s.auth else {
        return Err(Problem(PortError::Refused(Reason::new("route.not_found"))));
    };
    let (who, email) = door.joining_operator(&h).await?;
    let id = id_of(&id, "platform.no_invitation")?;
    let o = s
        .kernel
        .join_operators(id, &who.issuer, &who.subject, email.as_deref())
        .await?;
    Ok(Json(
        json!({ "id": o.id(), "email": o.email(), "role": o.role() }),
    ))
}
