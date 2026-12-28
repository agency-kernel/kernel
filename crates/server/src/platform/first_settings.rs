//! What an operator may set for a new tenant, over HTTP (ADR 029 item 2).
use std::collections::BTreeMap;

use axum::extract::{Query, State};
use axum::{Extension, Json};
use serde_json::{Value as J, json};

use super::By;
use crate::settings::LOCALE;
use crate::{Problem, Shared};

/// Each label in the reader's `?locale=`, as `GET /v1/settings` answers it.
pub(super) async fn list(
    State(s): State<Shared>,
    Extension(o): By,
    Query(p): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let locale = p.get(LOCALE).map(String::as_str);
    let items = s.kernel.first_settings(&o).await?;
    let items = items.iter().map(|x| {
        json!({
            "key": x.key, "type": x.ty, "label": s.manifest.label_in(&x.label, locale).unwrap_or(&x.label),
            "value": x.value, "min": x.min, "max": x.max, "options": x.options, "pairs": x.pairs, "unit": x.unit,
            "format": x.format, "member_of": x.member_of,
        })
    });
    Ok(Json(json!({ "items": items.collect::<Vec<J>>() })))
}
