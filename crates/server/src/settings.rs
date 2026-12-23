//! `/v1/settings`: the agency settings document (docs/ui-directory-settings-api.md §2), every declared config key
//! a tenant may set with its effective value, and its change as one unit of work. The kernel decides access (a
//! Cedar action on the tenant's `Settings`), the bounds, the refusals and the version; this edge only shapes the
//! JSON and resolves each key's label. No key name appears here.
use std::collections::BTreeMap;

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use kernel::{SETTINGS_ENTITY, SettingsChange, SettingsDoc};
use kernel_api::{PortError, Reason};
use serde_json::{Value as J, json};

use crate::records::dry_run_of;
use crate::{Problem, Shared, ctx};

/// Body keys of a change: the version it was computed from, the values by key (`null` removes one), and why.
const VERSION: &str = "version";
const VALUES: &str = "values";
const REASON: &str = "reason";

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/settings", get(read).patch(change))
}

/// The document as JSON, each label resolved in English: this route takes no locale yet (`/v1/meta?locale=` does,
/// `manifest::i18n`). A key without an English label answers its i18n key, which the manifest's label check keeps
/// from happening.
fn doc_json(s: &Shared, d: &SettingsDoc) -> J {
    let items: Vec<J> = d
        .items
        .iter()
        .map(|x| {
            json!({
                "key": x.key,
                "type": x.ty,
                "label": s.manifest.labels.get(&x.label).cloned().unwrap_or_else(|| x.label.clone()),
                "value": x.value,
                "source": x.source.as_str(),
                "default": x.default,
                "min": x.min,
                "max": x.max,
                "options": x.options,
                "can_edit": x.can_edit,
            })
        })
        .collect();
    json!({ "items": items, "version": d.version })
}

async fn read(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let d = s.kernel.settings(&c).await?;
    Ok(Json(doc_json(&s, &d)))
}

fn invalid(r: Reason) -> Problem {
    Problem(PortError::Invalid(r))
}

/// `{ "version": n, "values": { "<key>": <value or null> }, "reason": "<text>" }`, nothing else; the reason (optional)
/// goes to the audit log.
fn change_of(body: J) -> Result<SettingsChange, Problem> {
    let J::Object(mut m) = body else {
        return Err(invalid(
            Reason::new("field.wrong_type").with("field", VALUES),
        ));
    };
    if let Some(k) = m
        .keys()
        .find(|k| ![VERSION, VALUES, REASON].contains(&k.as_str()))
    {
        return Err(invalid(
            Reason::new("field.unknown").with("field", k.as_str()),
        ));
    }
    let version = match m.remove(VERSION) {
        None | Some(J::Null) => {
            return Err(invalid(
                Reason::new("record.version_required").with("entity", SETTINGS_ENTITY),
            ));
        }
        Some(v) => v
            .as_i64()
            .ok_or_else(|| invalid(Reason::new("field.wrong_type").with("field", VERSION)))?,
    };
    let values = match m.remove(VALUES) {
        Some(J::Object(v)) => v
            .into_iter()
            .map(|(k, v)| (k, (!v.is_null()).then_some(v)))
            .collect(),
        None => BTreeMap::new(),
        Some(_) => {
            return Err(invalid(
                Reason::new("field.wrong_type").with("field", VALUES),
            ));
        }
    };
    let reason = match m.remove(REASON) {
        None | Some(J::Null) => None,
        Some(J::String(r)) => Some(r),
        Some(_) => {
            return Err(invalid(
                Reason::new("field.wrong_type").with("field", REASON),
            ));
        }
    };
    Ok(SettingsChange {
        version,
        values,
        reason,
    })
}

async fn change(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let dry = dry_run_of(&p)?;
    let change = change_of(body)?;
    let d = s.kernel.change_settings(&c, change, dry).await?;
    let mut out = doc_json(&s, &d);
    if dry {
        out["dry_run"] = true.into();
    }
    Ok(Json(out))
}
