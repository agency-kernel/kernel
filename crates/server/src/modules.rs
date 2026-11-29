//! Module routes per tenant (gap 4). A route a module provides (its manifest's `provides.routes`), and a generic
//! records route on an entity a module provides, answers `route.not_found` (404) when the module is off for the
//! caller's tenant: the same answer as a route that does not exist (the fallback). The kernel refuses the module's
//! records on its own as well (with the same `route.not_found`), so this layer hides the routes, it is not the only wall.
use axum::extract::{FromRequestParts, MatchedPath, RawPathParams, Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use kernel_api::{PortError, Reason};

use crate::{Problem, Shared, ctx};

/// The path parameter that names the entity on the generic records edge (`crates/server/routes.yaml`).
const ENTITY_PARAM: &str = "entity";

fn not_found() -> Problem {
    Problem(PortError::Refused(Reason::new("route.not_found")))
}

/// Unknown routes: the same problem document a hidden module route answers.
pub(crate) async fn fallback() -> Problem {
    not_found()
}

/// Hides the routes of modules that are off for the caller's tenant. Without a valid token the handler answers
/// (401) as it would anyway; a tenant whose module set cannot be read is refused (fail closed).
pub(crate) async fn gate(State(s): State<Shared>, req: Request, next: Next) -> Response {
    let (mut parts, body) = req.into_parts();
    let matched = parts
        .extensions
        .get::<MatchedPath>()
        .map(|p| p.as_str().to_string());
    let by_route = matched
        .as_deref()
        .and_then(|p| s.manifest.module_of_route(parts.method.as_str(), p));
    let by_entity = match RawPathParams::from_request_parts(&mut parts, &()).await {
        Ok(params) => params
            .iter()
            .find(|(k, _)| *k == ENTITY_PARAM)
            .and_then(|(_, e)| s.manifest.module_of_name(e)),
        Err(_) => None,
    };
    if let Some(m) = by_route.or(by_entity)
        && let Ok(c) = ctx(
            &s,
            &parts.headers,
            parts.extensions.get::<crate::auth::SignedIn>(),
        )
        .await
    {
        match s.kernel.enabled_modules(&c).await {
            Ok(on) if on.contains(&m.id) => {}
            Ok(_) => return not_found().into_response(),
            Err(e) => return Problem(e).into_response(),
        }
    }
    next.run(Request::from_parts(parts, body)).await
}
