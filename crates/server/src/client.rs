//! `GET /v1/me/client` (k-deploy-refresh): what the apps must be to go on, from the platform's settings. `min_version`:
//! per platform (`web`, `ios`, `android`), the oldest app version still served (the `platform=MAJOR.MINOR.PATCH`
//! pairs of `client.min_version`; `0.0.0`, every version, for a platform not named). An app older than its platform's asks the person to update before it
//! goes on, without losing a form in progress. The caller's own answer, under the check of their own preferences' read
//! (`Prefs`): never while acting for someone.
use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use kernel_api::{ConfigKey, Settings};
use serde_json::{Map, Value as J, json};

use crate::{Problem, Shared, ctx};

const MIN_VERSION: ConfigKey = ConfigKey("client.min_version");
/// Every version: a platform `client.min_version` does not name.
const ANY: &str = "0.0.0";

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/me/client", get(client))
}

/// `{min_version: {web, ios, android}}`.
async fn client(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    s.kernel.own_view(&c).await?;
    let pairs = Settings::setting(&*s.kernel, &c, MIN_VERSION).await?;
    let of = |p: &str| {
        pairs
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str()?.split_once('='))
            .find(|(platform, _)| *platform == p)
            .map_or(ANY, |(_, v)| v)
            .to_string()
    };
    // the platforms are the key's declared choices: one added to the registry is answered too
    let platforms = s
        .manifest
        .key(MIN_VERSION.0)
        .map_or(&[][..], |k| &k.allowed);
    let min: Map<String, J> = platforms
        .iter()
        .map(|p| (p.to_string(), J::String(of(p))))
        .collect();
    Ok(Json(json!({ "min_version": min })))
}
