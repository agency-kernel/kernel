//! The platform operator's HTTP door (ADR 029): every route under `/v1/platform/`. Operators have an audience of their
//! own at the identity provider (`AP_OIDC_OPERATOR_AUDIENCE`): a tenant's token is refused here and an operator's on
//! every tenant route, and a token naming both audiences is refused on both sides (`oidc::OidcVerifier::refusing`).
//!
//! [`routes`] puts [`guard`] around every platform route: it verifies the token, resolves the operator (read on every
//! request) and applies the platform's edge limits, before the handler. A handler takes the [`Operator`] the guard
//! left and asks the kernel, which decides by the operator policies. No `X-Tenant` and no acting-for header is read.
mod audit;
mod connections;
mod first_settings;
mod overview;
mod packs;
mod requests;
mod support;
mod tenants;
mod values;

use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Request, State};
use axum::http::header;
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use kernel::platform::Operator;
use kernel_api::{ActorId, PortError, Reason, TenantId, Uuid};

use crate::auth::{Auth, SignIn};
use crate::edge::{Class, Limits, rate_limited};
use crate::oidc::{OidcConfig, OidcVerifier};
use crate::{Problem, Shared};
pub(crate) use support::{fields, reason};
pub(crate) use tenants::no;

/// The operators' rate limits are the platform's, counted apart from every tenant: no tenant has the nil id.
const PLATFORM: TenantId = TenantId(Uuid::nil());

/// `AP_OIDC_OPERATOR_AUDIENCE`; unset or empty: this deployment has no operator door.
pub(crate) fn audience_from_env() -> Option<String> {
    std::env::var("AP_OIDC_OPERATOR_AUDIENCE")
        .ok()
        .filter(|v| !v.trim().is_empty())
}

impl SignIn {
    /// Opens the operator door for tokens of `audience`, at the same provider. Refused when it is the tenants'
    /// audience: every tenant token would then be an operator's. From here on each verifier refuses the other's tokens.
    pub fn with_operators(mut self, audience: &str) -> Result<Self, String> {
        let tenants = self.verifier.config().clone();
        if audience.trim() == tenants.audience.trim() {
            return Err(
                "AP_OIDC_OPERATOR_AUDIENCE equals AP_OIDC_AUDIENCE: operators need an audience of their own"
                    .into(),
            );
        }
        let operators = OidcVerifier::new(OidcConfig {
            audience: audience.to_string(),
            ..tenants.clone()
        })?;
        self.operators = Some(operators.refusing(&tenants.audience));
        self.verifier = self.verifier.refusing(audience);
        Ok(self)
    }
}

/// The platform routes, each behind [`guard`] but the invited person's `join`, and the tenant admin's `/v1/audit` and `/v1/support-grants`.
pub fn routes(state: Shared) -> Router<Shared> {
    Router::new()
        .route("/v1/platform/me", get(me))
        .route("/v1/platform/operators", get(operators))
        .route(
            "/v1/platform/operator-requests",
            get(requests::list).post(requests::request),
        )
        .route(
            "/v1/platform/operator-requests/{id}/countersign",
            post(requests::countersign),
        )
        .route(
            "/v1/platform/operator-requests/{id}/end",
            post(requests::end),
        )
        .route("/v1/platform/audit", get(audit::of_platform))
        .route("/v1/platform/connections", get(connections::list))
        .route("/v1/platform/overview", get(overview::read))
        .route("/v1/platform/packs", get(packs::list))
        .route("/v1/platform/packs/{id}/dry-run", get(packs::dry_run))
        .route(
            "/v1/platform/values",
            get(values::list).patch(values::change),
        )
        .route(
            "/v1/platform/tenants",
            get(tenants::list).post(tenants::create),
        )
        .route("/v1/platform/tenant-settings", get(first_settings::list))
        .route("/v1/platform/tenants/{id}/status", put(tenants::set_status))
        .route("/v1/platform/support", get(support::list))
        .route("/v1/platform/tenants/{id}/support", post(support::request))
        .route(
            "/v1/platform/tenants/{id}/support/{grant}/countersign",
            post(support::countersign),
        )
        .route(
            "/v1/platform/tenants/{id}/support/{grant}/end",
            post(support::end),
        )
        .route(
            "/v1/platform/tenants/{id}/support/{grant}/records/{entity}",
            get(support::records),
        )
        .route(
            "/v1/platform/tenants/{id}/support/{grant}/records/{entity}/{record}",
            get(support::record),
        )
        .route(
            "/v1/platform/tenants/{id}/support/{grant}/diagnostics",
            get(support::diagnostics),
        )
        .route_layer(axum::middleware::from_fn_with_state(state, guard))
        // Outside the guard: whoever joins is no operator yet. It verifies the operator token itself.
        .route(
            "/v1/platform/operator-requests/{id}/join",
            post(requests::join),
        )
        // The tenant's own side of the log: a tenant route, outside the guard.
        .route("/v1/audit", get(audit::of_tenant))
        .route("/v1/support-grants", get(support::of_tenant))
        .route("/v1/support-grants/{id}/end", post(support::end_of_tenant))
}

async fn guard(State(s): State<Shared>, req: Request, next: Next) -> Response {
    let (mut parts, body) = req.into_parts();
    match admit(&s, &parts).await {
        Ok(o) => {
            parts.extensions.insert(Arc::new(o));
            next.run(Request::from_parts(parts, body)).await
        }
        Err(r) => *r,
    }
}

async fn admit(s: &Shared, req: &Parts) -> Result<Operator, Box<Response>> {
    let no = |e: PortError| Box::new(Problem(e).into_response());
    let door = match &s.auth {
        Auth::Oidc(i) => i.operators.as_ref(),
        _ => None,
    };
    let door = door.ok_or_else(|| no(PortError::Refused(Reason::new("route.not_found"))))?;
    let token = req
        .headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    let id = door.verify(token).await.map_err(no)?;
    let o = s
        .kernel
        .operator_sign_in(&id.issuer, &id.subject)
        .await
        .map_err(no)?;
    let limits = Limits::platform(&s.kernel).map_err(no)?;
    // No platform route is a preview: the method alone says what it costs.
    let class = Class::of(&req.method, None, &req.uri);
    s.edge
        .take(PLATFORM, ActorId(o.id()), class, &limits, Instant::now())
        .map_err(|(over, wait)| Box::new(rate_limited(class, over, wait)))?;
    Ok(o)
}

type By = Extension<Arc<Operator>>;

/// The signed-in operator and what their role allows per area (`can`), for the console to show or hide controls.
async fn me(Extension(o): By) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "id": o.id(), "email": o.email(), "role": o.role(), "can": o.permits(),
    }))
}

async fn operators(
    State(s): State<Shared>,
    Extension(o): By,
) -> Result<Json<serde_json::Value>, Problem> {
    let items: Vec<serde_json::Value> = s
        .kernel
        .operators(&o)
        .await?
        .into_iter()
        .map(|x| {
            serde_json::json!({
                "id": x.id, "email": x.email, "role": x.role, "created_at": x.created_at,
                "you": x.id == o.id(),
            })
        })
        .collect();
    Ok(Json(serde_json::json!({ "items": items })))
}
