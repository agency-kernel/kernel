//! Learning content (ADR 043): `GET /v1/individuals/{id}/learning-content` gives a short-lived link to the page of the
//! person's class on the agency's platform; `.../learning-content/offered` says whether it would, so a page shows its
//! button without making a link. The person and their class are read as the caller, the roles are the signed-in
//! person's own (`content.roles`), and neither answer is kept by a cache.
use std::sync::Arc;

use adapter_content::Gate;
use adapter_content::simulator::Simulator;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use kernel::Kernel;
use kernel_api::content::{LearningContent, Reader};
use kernel_api::{PortError, RecordId, Records, RequestCtx, Value};
use serde_json::json;

use crate::api::{credential, id, rfc};
use crate::auth::SignedIn;
use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/individuals/{id}/learning-content", get(link))
        .route(
            "/v1/individuals/{id}/learning-content/offered",
            get(offered),
        )
}

type Signed = Option<axum::Extension<SignedIn>>;

/// Who asks, for whose class.
struct Asked {
    ctx: RequestCtx,
    roles: Vec<String>,
    class: Option<String>,
}

impl Asked {
    async fn read(
        s: &Shared,
        h: &HeaderMap,
        signed: Signed,
        person: &str,
    ) -> Result<Self, Problem> {
        let c = ctx(s, h, signed.as_deref()).await?;
        let missing = || Problem(PortError::NotFound);
        let of = s.manifest.content.as_ref().ok_or_else(missing)?;
        let tables = of.tables(&s.manifest.blueprints);
        let (people, classes) = tables.ok_or_else(missing)?;
        let person = s.kernel.get(&c, people, id(person)?).await?;
        let class = match person.get(&of.class) {
            Some(Value::Uuid(class)) => {
                let mut class = s.kernel.get(&c, classes, RecordId(*class)).await?;
                match class.remove(&of.code) {
                    Some(Value::Text(code)) => Some(code),
                    _ => None,
                }
            }
            _ => None,
        };
        Ok(Self {
            roles: s.kernel.signer(&c).await?.roles.into_iter().collect(),
            ctx: c,
            class,
        })
    }

    fn reader(&self) -> Reader<'_> {
        Reader {
            roles: &self.roles,
            class: self.class.as_deref(),
        }
    }
}

fn gate(s: &Shared) -> Gate<Arc<Kernel>> {
    Gate::new(s.kernel.clone(), vec![Box::new(Simulator)])
}

/// `{url, expires_at}`.
async fn link(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Path(person): Path<String>,
) -> Result<Response, Problem> {
    let a = Asked::read(&s, &h, signed, &person).await?;
    let now = s.clock.now(a.ctx.tenant);
    let l = gate(&s).link(&a.ctx, a.reader(), now).await?;
    let body = json!({ "url": l.url, "expires_at": rfc(l.expires_at) });
    Ok(credential(body))
}

/// `{offered: true}`, or the refusal the link would meet.
async fn offered(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Path(person): Path<String>,
) -> Result<Response, Problem> {
    let a = Asked::read(&s, &h, signed, &person).await?;
    gate(&s).offered(&a.ctx, a.reader()).await?;
    Ok(credential(json!({ "offered": true })))
}
