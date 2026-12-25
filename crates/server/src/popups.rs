//! `/v1/popups` (ADR 036, `kernel::popups`): the popup the caller is shown at a moment, and their own marks on it.
//! The kernel decides everything; this edge parses the request and shapes the JSON.
use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use kernel::{PopupAsk, PopupMark};
use kernel_api::{PortError, Reason};
use manifest::popups::Moment;
use serde::Deserialize;
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

type Signed = Option<axum::Extension<crate::auth::SignedIn>>;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/popups/now", get(now))
        .route("/v1/popups/{id}/{mark}", post(mark))
}

/// `mark` is one of [`PopupMark`]'s names; any other is no address of this API.
async fn mark(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Path((id, mark)): Path<(String, String)>,
    Json(b): Json<J>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let mark: PopupMark =
        serde_json::from_value(J::String(mark)).map_err(|_| Problem(PortError::NotFound))?;
    let b: Seen = body(b)?;
    s.kernel
        .mark_popup(&c, s.manifest, &id, b.revision, mark)
        .await?;
    Ok(Json(json!({ "id": id, "revision": b.revision })))
}

/// The revision the person saw.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Seen {
    revision: u32,
}

/// A body as declared. Read after [`ctx`]: who asks is answered before what they sent.
fn body<T: serde::de::DeserializeOwned>(b: J) -> Result<T, Problem> {
    serde_json::from_value(b).map_err(|_| wrong("field.wrong_type", "body"))
}

fn wrong(code: &str, field: &str) -> Problem {
    Problem(PortError::Invalid(Reason::new(code).with("field", field)))
}

/// `?at=sign_in | page:<route> | after:<entity>.<command>`, `platform`, `seen` (ids closed at this moment, comma
/// separated) and `locale`, the language of the texts (as `/v1/meta`). Nothing else is taken.
async fn now(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Query(q): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    if let Some(k) = q
        .keys()
        .find(|k| !["at", "platform", "seen", "locale"].contains(&k.as_str()))
    {
        return Err(wrong("field.unknown", k));
    }
    let at = q.get("at").ok_or_else(|| wrong("field.missing", "at"))?;
    let ask = PopupAsk {
        at: Moment::parse(at).ok_or_else(|| wrong("field.wrong_type", "at"))?,
        platform: q.get("platform").cloned(),
        seen: q
            .get("seen")
            .into_iter()
            .flat_map(|v| v.split(','))
            .map(String::from)
            .collect(),
    };
    let a = s.kernel.popups_now(&c, s.manifest, &ask).await?;
    let locale = q.get("locale").map(String::as_str);
    // Checked at load: every key has a text.
    let text = |k: &str| s.manifest.label_in(k, locale).unwrap_or(k).to_string();
    let banners: Vec<J> = a.banners.iter().map(|v| v.json(text)).collect();
    Ok(Json(
        json!({ "popup": a.popup.map(|v| v.json(text)), "banners": banners }),
    ))
}
