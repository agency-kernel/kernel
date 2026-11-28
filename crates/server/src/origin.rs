//! Origin check of the `api` role (ADR 027, decision 2): the edge (Cloudflare) adds a secret header to every request
//! it forwards, and the app refuses any request without it, so the platform's own address cannot bypass the edge's
//! WAF, TLS and DDoS protection. The header's name is infrastructure config (`AP_ORIGIN_HEADER`), its value a secret
//! (`AP_ORIGIN_SECRET`); the api role does not start without both.
//!
//! - The value is compared in constant time: both sides are hashed (SHA-256) and the fixed-length digests compared
//!   with `subtle`, so neither the content nor the length of the secret shows in the timing.
//! - Exactly one value must be present: a request with two (one forged, one from the edge) is refused.
//! - The header is removed before the request goes on, so no handler, log or echo can see the secret.
//! - A refusal is `edge.origin_refused` (403) and names neither the header nor the secret.
//! - The health probes (`/livez`, `/readyz`) come from the platform's private network, not through the edge: they
//!   are merged outside this layer (`crate::served`).
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderName};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use kernel_api::{PortError, Reason};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::Problem;

/// A shorter secret could be guessed; 32 bytes is what a generated token of the edge's kind carries.
pub const MIN_SECRET_BYTES: usize = 32;

/// The configured header and the digest of its secret value.
pub struct OriginCheck {
    header: HeaderName,
    digest: [u8; 32],
}

impl std::fmt::Debug for OriginCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the digest: it would let a reader test guesses offline.
        f.debug_struct("OriginCheck")
            .field("header", &self.header)
            .finish_non_exhaustive()
    }
}

fn digest(v: &[u8]) -> [u8; 32] {
    Sha256::digest(v).into()
}

impl OriginCheck {
    pub fn new(header: &str, secret: &str) -> Result<Self, String> {
        let header = HeaderName::try_from(header)
            .map_err(|_| format!("{header:?} is not a valid header name"))?;
        if secret.len() < MIN_SECRET_BYTES {
            return Err(format!(
                "the origin secret must have at least {MIN_SECRET_BYTES} bytes"
            ));
        }
        if axum::http::HeaderValue::from_str(secret).is_err() {
            return Err("the origin secret is not a valid header value".into());
        }
        Ok(Self {
            header,
            digest: digest(secret.as_bytes()),
        })
    }

    /// From `AP_ORIGIN_HEADER` and `AP_ORIGIN_SECRET`; either missing or empty is an error.
    pub fn from_env() -> Result<Self, String> {
        let set = |v: Result<String, std::env::VarError>, n: &str| {
            v.ok().filter(|v| !v.is_empty()).ok_or(format!("set {n}"))
        };
        Self::new(
            &set(std::env::var("AP_ORIGIN_HEADER"), "AP_ORIGIN_HEADER")?,
            &set(std::env::var("AP_ORIGIN_SECRET"), "AP_ORIGIN_SECRET")?,
        )
    }

    /// Exactly one value of the header, equal to the secret.
    pub fn admits(&self, headers: &HeaderMap) -> bool {
        let mut values = headers.get_all(&self.header).iter();
        let (Some(v), None) = (values.next(), values.next()) else {
            return false;
        };
        digest(v.as_bytes()).ct_eq(&self.digest).into()
    }
}

/// The layer: refuses without the secret, strips the header otherwise.
pub async fn guard(
    State(check): State<Arc<OriginCheck>>,
    mut req: Request,
    next: Next,
) -> Response {
    if !check.admits(req.headers()) {
        return Problem(PortError::Refused(Reason::new("edge.origin_refused"))).into_response();
    }
    req.headers_mut().remove(&check.header);
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{HeaderValue, Request, StatusCode};
    use axum::routing::any;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    const HEADER: &str = "x-origin-check";
    const SECRET: &str = "s3cret-s3cret-s3cret-s3cret-s3cret-42";

    /// A router behind the layer whose handler says whether it still sees the header.
    fn router() -> axum::Router {
        let check = Arc::new(OriginCheck::new(HEADER, SECRET).unwrap());
        axum::Router::new()
            .route(
                "/{*rest}",
                any(|h: HeaderMap| async move {
                    if h.contains_key(HEADER) {
                        "handler saw the header"
                    } else {
                        "ok"
                    }
                }),
            )
            .layer(axum::middleware::from_fn_with_state(check, guard))
    }

    async fn send(values: &[&str]) -> (StatusCode, String) {
        let mut req = Request::builder().uri("/v1/anything").method("POST");
        for v in values {
            req = req.header(HEADER, HeaderValue::from_str(v).unwrap());
        }
        let r = router()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let s = r.status();
        let b = r.into_body().collect().await.unwrap().to_bytes();
        (s, String::from_utf8_lossy(&b).into())
    }

    #[tokio::test]
    async fn the_secret_admits_and_is_stripped_before_the_handler() {
        assert_eq!(send(&[SECRET]).await, (StatusCode::OK, "ok".into()));
    }

    #[tokio::test]
    async fn requests_without_the_exact_single_secret_are_refused() {
        let longer = format!("{SECRET}x");
        let mut same_len = SECRET.to_string();
        same_len.replace_range(0..1, "S");
        for values in [
            vec![],
            vec![""],
            vec![&SECRET[..SECRET.len() - 1]],
            vec![longer.as_str()],
            vec![same_len.as_str()],
            vec![SECRET, "forged"],
            vec!["forged", SECRET],
            vec![SECRET, SECRET],
        ] {
            let (s, b) = send(&values).await;
            assert_eq!(s, StatusCode::FORBIDDEN, "{values:?} was admitted: {b}");
            assert!(b.contains("edge.origin_refused"), "{b}");
            assert!(
                !b.contains(HEADER) && !b.contains(SECRET),
                "a refusal names neither the header nor the secret: {b}"
            );
        }
    }

    #[test]
    fn a_bad_configuration_is_refused() {
        assert!(OriginCheck::new("bad header", SECRET).is_err());
        assert!(OriginCheck::new(HEADER, "short").is_err());
        assert!(OriginCheck::new(HEADER, &format!("{SECRET}\n")).is_err());
        let c = OriginCheck::new(HEADER, SECRET).unwrap();
        assert!(!format!("{c:?}").contains(SECRET));
    }
}
