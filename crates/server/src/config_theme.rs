//! `GET /v1/config/theme`: the pack's look and the agency's own colours over it, for the console's Theme page. Read
//! through the settings document, so the kernel decides who sees it and whose colours they are; this edge only shapes
//! the JSON. The colours are written as the setting `brand.palette` (the settings draft).
use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use kernel_api::ConfigKey;
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

const PALETTE: ConfigKey = ConfigKey("brand.palette");

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/config/theme", get(read))
}

async fn read(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let d = s.kernel.settings(&c).await?;
    let own = d.items.iter().find(|i| i.key == PALETTE.0);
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
    })))
}
