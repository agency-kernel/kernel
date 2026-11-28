//! The app-role check of the `api` and `worker` roles (ADR 027, GT3): nothing that reads or writes tenant data runs
//! before [`kernel::Kernel::check_app_role`] has passed. A database that cannot be reached at start-up is checked
//! again every [`RETRY`] until it answers; a role RLS does not hold then stops the process (exit code 2), as it
//! does when the database answers at once.
//! - The worker waits for the check before its first round.
//! - The api listens at once (`/livez` never needs the database), but until the check passes every other route
//!   answers 503 `ready.database_unreachable` with `database: "unchecked"`, and `/readyz` stays unready.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use kernel::{Kernel, KernelError};
use kernel_api::{PortError, Reason};

use crate::Problem;

/// Pause between two checks while the database does not answer.
pub const RETRY: Duration = Duration::from_secs(1);

/// Whether the role check has passed, shared by the check and the api's guard.
#[derive(Debug, Default)]
pub struct RoleCheck {
    passed: AtomicBool,
}

impl RoleCheck {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn passed(&self) -> bool {
        self.passed.load(Ordering::Acquire)
    }

    /// Checks until the database answers: `Ok` once the role passes, the refusal when RLS does not hold it.
    pub async fn until_checked(&self, kernel: &Kernel, retry: Duration) -> Result<(), KernelError> {
        let mut told = false;
        loop {
            match kernel.check_app_role().await {
                Ok(()) => {
                    self.passed.store(true, Ordering::Release);
                    return Ok(());
                }
                Err(KernelError::Unavailable(r)) => {
                    if !told {
                        eprintln!("database role: not checked yet ({}), retrying", r.code);
                        told = true;
                    }
                    tokio::time::sleep(retry).await;
                }
                Err(e) => return Err(e),
            }
        }
    }
}

/// The api's layer: requests wait for nothing and reach no handler until the role check has passed.
pub async fn guard(State(check): State<Arc<RoleCheck>>, req: Request, next: Next) -> Response {
    if check.passed() {
        return next.run(req).await;
    }
    Problem(PortError::Unavailable(
        Reason::new("ready.database_unreachable").with("database", "unchecked"),
    ))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::routing::get;
    use tower::ServiceExt;

    #[tokio::test]
    async fn nothing_is_served_before_the_check_passes() {
        let check = RoleCheck::new();
        let app = axum::Router::new()
            .route("/x", get(|| async { "served" }))
            .layer(axum::middleware::from_fn_with_state(check.clone(), guard));
        let call = || {
            app.clone()
                .oneshot(Request::get("/x").body(Body::empty()).unwrap())
        };
        assert_eq!(call().await.unwrap().status(), 503);
        check.passed.store(true, Ordering::Release);
        assert_eq!(call().await.unwrap().status(), 200);
    }
}
