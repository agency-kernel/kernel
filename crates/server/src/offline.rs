//! `GET /v1/me/offline` (k-offline-queue): what the signed-in person's phone may do without network, from the
//! agency's settings. `forms`: the entities whose writes wait on the phone and are sent later, once each, with their
//! replay key (`Idempotency-Key`, `kernel::replay`); `keep_days`: days the data read stays on the phone; `queue_max`:
//! the most writes that wait; `replay_window_minutes`: how long the kernel remembers a key (`command.
//! replay_window_minutes`), past which a write that may have reached it is not sent again blindly (a lost answer
//! would make it twice). The caller's own answer, under the check of their own preferences' read (`Prefs`):
//! never while acting for someone.
use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use kernel_api::{ConfigKey, Settings};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

const FORMS: ConfigKey = ConfigKey("offline.forms");
const KEEP_DAYS: ConfigKey = ConfigKey("offline.keep_days");
const QUEUE_MAX: ConfigKey = ConfigKey("offline.queue_max");
const REPLAY_WINDOW: ConfigKey = ConfigKey("command.replay_window_minutes");

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/me/offline", get(offline))
}

/// `{forms, keep_days, queue_max, replay_window_minutes}`.
async fn offline(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    s.kernel.own_view(&c).await?;
    let k = &*s.kernel;
    Ok(Json(json!({
        "forms": Settings::setting(k, &c, FORMS).await?,
        "keep_days": Settings::setting(k, &c, KEEP_DAYS).await?,
        "queue_max": Settings::setting(k, &c, QUEUE_MAX).await?,
        "replay_window_minutes": Settings::setting(k, &c, REPLAY_WINDOW).await?,
    })))
}
