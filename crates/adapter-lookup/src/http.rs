//! The guarded client a real lookup service will use. Its host is a constant of this crate, never a setting, a tenant's
//! value or a parameter. HTTPS only, no redirect, no proxy; the addresses the host resolves to must all be public
//! ([`crate::net`]) and are the ones connected to; the whole call has a deadline and the answer a largest size.
use kernel_api::{Lookup, LookupKind, LookupQuery, PortError, PortResult, Reason, Suggestion};
use reqwest::{Client, Url, redirect};
use serde::Deserialize;
use std::sync::Arc;

/// The hosts this client may call. Empty: calling an outside service is the owner's decision, not taken yet. A host
/// is added here, with the mapping of its answers, by that decision's change.
pub const ALLOWED_HOSTS: [&str; 0] = [];

pub struct HttpLookup {
    client: Client,
    base: Url,
}

/// The answer of a service, in the one shape read here.
#[derive(Deserialize)]
struct Answer {
    results: Vec<Found>,
}

#[derive(Deserialize)]
struct Found {
    label: String,
    street: Option<String>,
    postcode: Option<String>,
    town: Option<String>,
}

fn guarded() -> reqwest::ClientBuilder {
    guard(Client::builder())
}

/// The guards, over whatever `client` was set to before.
fn guard(client: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    client
        .https_only(true)
        .redirect(redirect::Policy::none())
        .no_proxy()
        .dns_resolver(Arc::new(crate::net::PublicOnly))
}

impl HttpLookup {
    /// The client of an allowed host; any other is refused, an IP address included (it would skip the resolver).
    pub fn new(host: &'static str) -> Result<Self, String> {
        if !ALLOWED_HOSTS.contains(&host) {
            return Err(format!("lookup: {host} is not an allowed host"));
        }
        Self::over(guarded(), &format!("https://{host}/"))
    }

    fn over(client: reqwest::ClientBuilder, base: &str) -> Result<Self, String> {
        Ok(Self {
            client: client.build().map_err(|e| format!("lookup: {e}"))?,
            base: Url::parse(base).map_err(|e| format!("lookup: {e}"))?,
        })
    }

    async fn ask(&self, q: &LookupQuery) -> Option<Vec<Suggestion>> {
        let path = match q.kind {
            LookupKind::Address => "addresses",
            LookupKind::Town => "towns",
        };
        let limit = q.limit.to_string();
        let mut res = self
            .client
            .get(self.base.join(path).ok()?)
            .query(&[("q", q.text.as_str()), ("limit", &limit)])
            .timeout(q.timeout)
            .send()
            .await
            .ok()?;
        if res.status() != reqwest::StatusCode::OK {
            return None;
        }
        let mut body = vec![];
        while let Some(chunk) = res.chunk().await.ok()? {
            if body.len() + chunk.len() > q.max_bytes {
                return None;
            }
            body.extend_from_slice(&chunk);
        }
        let answer: Answer = serde_json::from_slice(&body).ok()?;
        let found = answer.results.into_iter().take(q.limit);
        Some(
            found
                .map(|f| Suggestion {
                    label: f.label,
                    street: f.street,
                    postcode: f.postcode,
                    town: f.town,
                })
                .collect(),
        )
    }
}

impl Lookup for HttpLookup {
    /// Every failure is one answer: which one it was could carry the address called, and so the text typed.
    async fn suggest(&self, q: &LookupQuery) -> PortResult<Vec<Suggestion>> {
        let found = self.ask(q).await;
        found.ok_or_else(|| PortError::Unavailable(Reason::new("lookup.failed")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::Query;
    use axum::http::{StatusCode, header};
    use axum::response::IntoResponse;
    use axum::routing::get;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    /// An answer that reads well: only the guard under test can refuse a call that ends with it.
    const NONE: &str = r#"{"results":[]}"#;

    static REACHED: AtomicUsize = AtomicUsize::new(0);

    /// A service on this machine; the text asks for its behaviour.
    async fn fake() -> String {
        let app = axum::Router::new()
            .route(
                "/reached",
                get(|| async {
                    REACHED.fetch_add(1, Ordering::SeqCst);
                    NONE
                }),
            )
            .route(
                "/addresses",
                get(|Query(q): Query<BTreeMap<String, String>>| async move {
                    let one = r#"{"label":"1 Quay","street":"1 Quay","town":"Rivertown"}"#;
                    match q["q"].as_str() {
                        "moved" => {
                            (StatusCode::FOUND, [(header::LOCATION, "/reached")]).into_response()
                        }
                        "down" => (StatusCode::BAD_GATEWAY, NONE).into_response(),
                        "slow" => {
                            tokio::time::sleep(Duration::from_secs(2)).await;
                            NONE.into_response()
                        }
                        "long" => format!(r#"{{"results":[],"x":"{}"}}"#, "x".repeat(5000))
                            .into_response(),
                        "odd" => "<html>".into_response(),
                        _ => format!(r#"{{"results":[{one},{one},{one}]}}"#).into_response(),
                    }
                }),
            );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}/", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await });
        at
    }

    fn query(text: &str) -> LookupQuery {
        LookupQuery {
            kind: LookupKind::Address,
            text: text.into(),
            limit: 2,
            timeout: Duration::from_millis(400),
            max_bytes: 4000,
        }
    }

    #[test]
    fn no_host_is_allowed_yet() {
        for host in ["example.test", "127.0.0.1", "localhost"] {
            assert!(
                HttpLookup::new(host).is_err(),
                "lookup host {host} is not refused"
            );
        }
    }

    /// The guards of the client as built for a real host, against this machine: plain HTTP and an internal address.
    #[tokio::test]
    async fn the_guarded_client_reaches_nothing_here() {
        let at = fake().await;
        let plain = HttpLookup::over(guarded(), &at).unwrap();
        assert!(plain.suggest(&query("ok")).await.is_err(), "plain http");
        let port = at.rsplit(':').next().unwrap();
        // HTTPS allowed off for this one: the resolver alone must refuse the name.
        let local = guarded().https_only(false);
        let local = HttpLookup::over(local, &format!("http://localhost:{port}")).unwrap();
        assert!(
            local.suggest(&query("ok")).await.is_err(),
            "a name of this machine"
        );
    }

    #[tokio::test]
    async fn an_answer_is_read_within_its_limits_or_not_at_all() {
        let at = fake().await;
        // The guarded client but for the transport: this machine, over plain HTTP (an IP address asks no resolver). The
        // proxy it is given answers nothing.
        let dead = reqwest::Proxy::all("http://127.0.0.1:1").unwrap();
        let c = guard(Client::builder().proxy(dead)).https_only(false);
        let c = HttpLookup::over(c, &at).unwrap();
        let ok = c.suggest(&query("1 quay")).await;
        let ok = ok.expect("through no proxy");
        assert_eq!(ok.len(), 2, "no more than asked for");
        assert_eq!(ok[0].town.as_deref(), Some("Rivertown"));
        for bad in ["moved", "down", "slow", "long", "odd"] {
            let e = c.suggest(&query(bad)).await.expect_err(bad);
            let shown = format!("{e:?} {e} {:?}", query(bad));
            assert!(!shown.contains(bad), "the text typed shows in {shown}");
        }
        assert_eq!(
            REACHED.load(Ordering::SeqCst),
            0,
            "a redirect is not followed"
        );
    }
}
