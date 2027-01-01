//! `POST /v1/file-dates/{entity}/{field}`: the date a document gives, read before its record is made, so a form can
//! fill it in (blueprint `file.reads`, ADR 031). The raw bytes come in, the date goes out; neither is kept, and the
//! record's own rules judge whatever the person then sends. For someone who may make such a record, where the agency
//! turned it on. A document that gives no date, whatever is wrong with it, answers no value. No entity or field name
//! appears here.
use std::path::PathBuf;
use std::sync::OnceLock;

use adapter_document::{Reader, date_after};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use kernel_api::{ConfigKey, PortError, Reason, Settings};
use serde_json::{Map, Value as J, json};

use crate::records::bp;
use crate::{Problem, Shared, ctx};

/// The route the edge gives the files limit.
pub(crate) const ROUTE: &str = "/v1/file-dates/{entity}/{field}";
const READ_DOCUMENTS: ConfigKey = ConfigKey("files.read_documents");

/// The binary started as a reader: this one, unless a test names the server's.
pub static PROGRAM: OnceLock<PathBuf> = OnceLock::new();

pub fn routes() -> Router<Shared> {
    // The literal, for the route registry's scan (GA4), as in `files`.
    Router::new().route("/v1/file-dates/{entity}/{field}", post(read))
}

async fn read(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((e, f)): Path<(String, String)>,
    body: Bytes,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    if !s.kernel.may_create(&c, &b.table).await? {
        return Err(Problem(PortError::Forbidden));
    }
    let decl = b.field(&f).and_then(|x| x.file.as_ref());
    let Some((decl, reads)) = decl.and_then(|d| Some((d, d.reads.as_ref()?))) else {
        return Err(Problem(PortError::Invalid(
            Reason::new("field.unknown").with("field", f),
        )));
    };
    let on = s.kernel.as_ref().setting(&c, READ_DOCUMENTS).await?;
    if on.as_bool() != Some(true) {
        return Err(Problem(PortError::Refused(Reason::new("file.not_read"))));
    }
    let mut values = Map::new();
    let small = (decl.max_mb).is_none_or(|mb| body.len() as u64 <= u64::from(mb) << 20);
    let program = (PROGRAM.get().cloned()).or_else(|| std::env::current_exe().ok());
    if let Some(program) = program.filter(|_| small) {
        let text = Reader { program }.text(&body).await;
        if let Some(d) = text.and_then(|t| date_after(&t, &reads.after)) {
            values.insert(reads.into.clone(), json!(d.to_string()));
        }
    }
    Ok(Json(json!({ "values": values })))
}
