//! The tenant's flows, read only (ADR 008 amendment of 22 Dec, point 5): `GET /v1/settings/automations` lists each
//! live flow with its label, version and trigger kind, what a tenant may change and its range, the declared and
//! effective timing, whether it is off, paused or in shadow and at which level, and, with a draft that changes
//! `automations.timing`, how many pending jobs its publish would make due at once. The kernel decides who may read it
//! (the same Cedar `view` on the tenant's `Settings` as `GET /v1/settings`) and every value
//! (`Kernel::automations_doc`); this edge words the label, in the caller's locale (`?locale=`, English otherwise),
//! and reads two facts of the flow's live version from the pack, by its id and version: `can_pause` (no
//! `always_runs`: `automations.paused` may name it) and `sends` (it has a `notify` action). Writes go through
//! `PATCH /v1/settings` and the settings draft, like any key.
use std::collections::BTreeMap;

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/settings/automations", get(read))
}

async fn read(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let d = s.kernel.automations_doc(&c).await?;
    let locale = p.get("locale").map(String::as_str);
    let flows: Vec<J> = d
        .flows
        .iter()
        .map(|f| {
            let mut j = serde_json::to_value(f).unwrap_or(J::Null);
            if let Some(o) = j.as_object_mut() {
                let text = s.manifest.label_in(&f.label, locale).unwrap_or(&f.label);
                o.insert("label_key".into(), json!(f.label));
                o.insert("label".into(), json!(text));
                // The version the kernel lists is one the pack declares: the edge reads what it is, not what a tenant set.
                if let Some(v) = (s.manifest.automations.automations.iter())
                    .find(|a| a.id == f.id && a.version == f.version)
                {
                    o.insert("can_pause".into(), json!(!v.always_runs));
                    let sends =
                        (v.actions.iter()).any(|x| matches!(x, manifest::Action::Notify(_)));
                    o.insert("sends".into(), json!(sends));
                }
                // An offset names one unit: the other is left out, not sent as null.
                for k in ["declared", "effective"] {
                    if let Some(m) = o
                        .get_mut(k)
                        .and_then(|t| t.get_mut("offset"))
                        .and_then(J::as_object_mut)
                    {
                        m.retain(|_, v| !v.is_null());
                    }
                }
            }
            j
        })
        .collect();
    Ok(Json(json!({ "flows": flows, "version": d.version })))
}
