//! Drop-in sessions over HTTP (f-permanences, `mod_occurrences::drop_in`): those offered to the caller, or to the child
//! they act for (`X-Acting-For`), and one of them. An answer names the session and its times, never who else takes part.
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use kernel::Kernel;
use kernel_api::{Record, RequestCtx, read};
use mod_occurrences::drop_in::{DropIns, PRINCIPAL};
use serde_json::{Value as J, json};

use crate::api::{id, rfc};
use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/drop-ins", get(overview))
        .route("/v1/drop-ins/{id}", get(detail))
}

fn module(s: &Shared, c: &RequestCtx) -> DropIns<Arc<Kernel>, Arc<Kernel>> {
    DropIns {
        records: s.kernel.clone(),
        settings: s.kernel.clone(),
        clock: s.clock.clone(),
        manifest: s.manifest,
        blueprint: s.occurrence_blueprint.clone(),
        reader: kernel::automations::principal_ctx(c.tenant, PRINCIPAL),
    }
}

fn session_json(m: &Record) -> Result<J, Problem> {
    Ok(json!({
        "id": read::uuid(m, "id")?, "title": read::text(m, "title")?, "audience": read::opt_text(m, "audience")?,
        "starts_at": rfc(read::time(m, "starts_at")?), "ends_at": rfc(read::time(m, "ends_at")?),
        "time_zone": read::opt_text(m, "time_zone")?, "places": match m.get("max_participants") { Some(kernel_api::Value::Int(n)) => Some(*n), _ => None },
    }))
}

type Signed = Option<axum::Extension<crate::auth::SignedIn>>;

async fn overview(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let o = module(&s, &c).overview(&c).await?;
    let current = o
        .current
        .iter()
        .map(session_json)
        .collect::<Result<Vec<_>, _>>()?;
    let next = o.next.as_ref().map(session_json).transpose()?;
    Ok(Json(json!({ "current": current, "next": next })))
}

async fn detail(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Path(i): Path<String>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let one = module(&s, &c).one(&c, id(&i)?).await?;
    Ok(Json(session_json(&one)?))
}
