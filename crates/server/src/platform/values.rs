//! The platform's values over HTTP (ADR 029 item 5): every key with a platform level, and changing some with a reason.
use axum::extract::State;
use axum::{Extension, Json};
use kernel::platform::values::{PlatformValuesChange, PlatformValuesDoc};
use serde_json::{Value as J, json};

use super::By;
use super::tenants::no;
use crate::{Problem, Shared};

fn shown(d: &PlatformValuesDoc) -> J {
    let items: Vec<J> = d
        .items
        .iter()
        .map(|v| {
            json!({
                "key": v.key, "type": v.ty, "label": v.label, "secret": v.secret, "value": v.value,
                "default": v.default, "set": v.set, "min": v.min, "max": v.max, "options": v.options,
                "ceiling": v.ceiling, "editable": v.editable,
            })
        })
        .collect();
    json!({ "version": d.version, "items": items })
}

pub(super) async fn list(State(s): State<Shared>, Extension(o): By) -> Result<Json<J>, Problem> {
    Ok(Json(shown(&s.kernel.platform_values(&o).await?)))
}

/// `{"version": 3, "values": {"key": value or null}, "reason": "..."}`: all three, and nothing else.
fn change_of(body: &J) -> Result<PlatformValuesChange, Problem> {
    let m = body
        .as_object()
        .ok_or_else(|| no("field.wrong_type", "body"))?;
    if let Some(k) = m
        .keys()
        .find(|k| !["version", "values", "reason"].contains(&k.as_str()))
    {
        return Err(no("field.unknown", k));
    }
    let of = |field: &str| m.get(field).ok_or_else(|| no("field.missing", field));
    let values = of("values")?
        .as_object()
        .ok_or_else(|| no("field.wrong_type", "values"))?;
    Ok(PlatformValuesChange {
        version: of("version")?
            .as_i64()
            .ok_or_else(|| no("field.wrong_type", "version"))?,
        values: values
            .iter()
            .map(|(k, v)| (k.clone(), (!v.is_null()).then(|| v.clone())))
            .collect(),
        reason: of("reason")?
            .as_str()
            .ok_or_else(|| no("field.wrong_type", "reason"))?
            .to_string(),
    })
}

pub(super) async fn change(
    State(s): State<Shared>,
    Extension(o): By,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    let d = s.kernel.set_platform_values(&o, &change_of(&body)?).await?;
    Ok(Json(shown(&d)))
}
