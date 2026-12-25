//! `/v1/usage/{entity}/{id}`: where a record is used as a value (an option, a reference item); `/v1/usage/{entity}
//! ?field=x`: where a field is. For who may edit it, before they rename, retire or remove it (`kernel::value_usage`).
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use kernel::value_usage::Usage;
use serde::Deserialize;

use crate::records::{bad_id, bp};
use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/usage/{entity}", get(of_field))
        .route("/v1/usage/{entity}/{id}", get(of_value))
}

async fn of_value(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((e, i)): Path<(String, String)>,
) -> Result<Json<Usage>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    let id = bad_id(&i)?.0;
    Ok(Json(
        s.kernel.value_usage(&c, s.manifest, &b.entity, id).await?,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    field: String,
}

async fn of_field(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(e): Path<String>,
    q: Result<Query<Asked>, axum::extract::rejection::QueryRejection>,
) -> Result<Json<Usage>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    let field = q.map_or(String::new(), |Query(a)| a.field);
    Ok(Json(
        s.kernel
            .field_usage(&c, s.manifest, &b.entity, &field)
            .await?,
    ))
}
