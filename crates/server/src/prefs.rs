//! `/v1/me/prefs`: the signed-in person's own preferences (k-user-prefs, `kernel::user_prefs`), such as light or dark
//! and list or cards. The kernel decides everything: whose row (the caller's only), the kept keys (`prefs.kept`), the
//! size (`prefs.max_bytes`), the Cedar action on the caller's `Prefs`. This edge only passes the JSON through.
use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value as J;

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/me/prefs", get(read).put(write))
}

/// The kept keys and their values (none kept yet: `{}`).
async fn read(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    Ok(Json(s.kernel.prefs(&c).await?))
}

/// A change: `{ "<key>": "<value>" | null }`, each key set or removed, the others kept; answers the whole set.
async fn write(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(change): Json<J>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    Ok(Json(s.kernel.set_prefs(&c, &change).await?))
}
