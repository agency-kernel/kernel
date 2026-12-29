//! `GET /v1/config/theme`: the pack's look and the agency's own colours over it, for the console's Theme page. Read
//! through the settings document, so the kernel decides who sees it and whose colours they are; this edge only shapes
//! the JSON. The colours are written as the setting `brand.palette` (the settings draft).
//!
//! `/v1/config/theme/pictures`: the agency's own logos and tab icon. PUT keeps the raw bytes of one picture and answers
//! its digest, which the setting `brand.pictures` then names; GET shows one to whoever sees the settings, published or
//! not (what is published anyone sees with the app, `crate::look`). The body's limit is `brand.picture_max_bytes`, set
//! by the edge.
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, put};
use axum::{Json, Router};
use kernel_api::ConfigKey;
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

const PALETTE: ConfigKey = ConfigKey("brand.palette");
/// The upload's route, which the edge gives its own limit.
pub(crate) const PICTURES: &str = "/v1/config/theme/pictures";

pub fn routes() -> Router<Shared> {
    // The literals, for the route registry's scan (GA4); the upload test fails if one and PICTURES part.
    Router::new()
        .route("/v1/config/theme", get(read))
        .route("/v1/config/theme/pictures", put(upload))
        .route("/v1/config/theme/pictures/{sha256}", get(picture))
}

async fn upload(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    body: Bytes,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let p = s.kernel.put_picture(&c, body.to_vec()).await?;
    Ok(Json(
        json!({ "sha256": p.sha256, "type": p.kind, "size": p.bytes.len() }),
    ))
}

async fn picture(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(sha256): Path<String>,
) -> Result<Response, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let p = s.kernel.picture(&c, &sha256).await?;
    Ok(crate::files::shown(p.bytes, crate::files::mime(p.kind)))
}

async fn read(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let d = s.kernel.settings(&c).await?;
    let of = |key| d.items.iter().find(|i| i.key == key);
    let own = of(PALETTE.0);
    let layer = |k: &str| {
        own.and_then(|i| i.value.get(k))
            .cloned()
            .unwrap_or(json!({}))
    };
    let t = &s.manifest.theme;
    Ok(Json(json!({
        "version": d.version,
        "pack": { "id": s.manifest.pack, "look": t.look, "brand": t.brand, "set": t.set, "schemes": t.schemes, "sizes": t.sizes },
        // The colours an agency may change.
        "colours": manifest::theme::Palette::tokens(t),
        "overlay": { "set": layer("set"), "schemes": layer("schemes") },
        "pictures": of("brand.pictures").map(|i| &i.value),
    })))
}
