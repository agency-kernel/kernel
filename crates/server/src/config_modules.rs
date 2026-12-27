//! `GET /v1/config/modules`: the pack's modules and automations, and what the platform, the pack and the agency each
//! set on them, for the console's Modules page. Read through the explained settings, so the kernel decides who sees it
//! and whose values they are; this edge only shapes the JSON. The page writes the settings `modules.enabled`,
//! `automations.paused` and `automations.shadow` (the settings draft).
use std::collections::BTreeMap;

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use kernel::config_explain::ExplainItem;
use kernel_api::{PortError, Reason};
use manifest::{AutomationDecl, Manifest};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/config/modules", get(read))
}

/// Each automation in the pack's order, in its newest version: older ones stay declared until their jobs have run.
fn newest(m: &Manifest) -> Vec<&AutomationDecl> {
    let all = &m.automations.automations;
    let newer = |a: &AutomationDecl| all.iter().any(|b| b.id == a.id && b.version > a.version);
    all.iter().filter(|a| !newer(a)).collect()
}

fn modules(m: &Manifest, automations: &[&AutomationDecl], locale: Option<&str>) -> Vec<J> {
    let one = |x: &manifest::Module| {
        let of = |entity: &str| m.module_of_entity(entity).is_some_and(|o| o.id == x.id);
        json!({
            "id": x.id, "label": m.label_in(&x.label, locale).unwrap_or(&x.id), "version": x.version,
            "needs": x.needs.modules.keys().collect::<Vec<_>>(),
            "provides": {
                "entities": x.provides.entities.len(),
                "pages": m.ui.pages.values().filter(|p| of(&p.entity)).count(),
                "automations": automations.iter().filter(|a| of(a.trigger.entity())).count(),
            },
        })
    };
    m.modules.iter().map(one).collect()
}

/// `module` is the one whose records it follows, `null` for records that are always there; `mode` is the pack's own
/// (`shadow`: it writes and sends nothing, whatever the settings say).
fn automation(m: &Manifest, a: &AutomationDecl, locale: Option<&str>) -> J {
    json!({
        "id": a.id, "label": m.label_in(&a.label, locale).unwrap_or(&a.id),
        "module": m.module_of_entity(a.trigger.entity()).map(|o| &o.id),
        "mode": a.mode,
    })
}

async fn read(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(q): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    if let Some(k) = q.keys().find(|k| *k != "locale") {
        return Err(Problem(PortError::Invalid(
            Reason::new("field.unknown").with("field", k.as_str()),
        )));
    }
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let d = s.kernel.settings_explain(&c).await?;
    let item = |key: &str| d.items.iter().find(|i| i.key == key);
    let list = |v: Option<&J>| v.cloned().unwrap_or_else(|| json!([]));
    // A flow the platform holds stays held: an agency adds to its list, it takes nothing off.
    let held = |key: &str| {
        let i = item(key);
        json!({
            "platform": list(i.and_then(|i| i.platform.as_ref())),
            "tenant": list(i.and_then(|i| i.tenant.as_ref())),
        })
    };
    let on = item("modules.enabled");
    // What applies without a value of the agency's own.
    let base = |i: &ExplainItem| {
        i.pack
            .clone()
            .or(i.platform.clone())
            .unwrap_or(i.default.clone())
    };
    let m = s.manifest;
    let locale = q.get("locale").map(String::as_str);
    let automations = newest(m);
    let shown: Vec<J> = automations
        .iter()
        .map(|a| automation(m, a, locale))
        .collect();
    Ok(Json(json!({
        "version": d.version,
        "modules": modules(m, &automations, locale),
        "enabled": { "pack": list(on.map(base).as_ref()), "tenant": on.and_then(|i| i.tenant.as_ref()) },
        "automations": shown,
        "paused": held("automations.paused"),
        "shadow": held("automations.shadow"),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pack keeps old versions beside the newest, in any order, and may ship one that only says what it would do.
    #[test]
    fn an_automation_shows_its_newest_version_and_the_packs_mode() {
        let mut m = manifest::tutoring().clone();
        let last = |m: &Manifest, id: &str| {
            let all = m.automations.automations.iter().filter(|a| a.id == id);
            all.map(|a| a.version).max()
        };
        let id = "evening_reminder";
        assert!(last(&m, id) > Some(1));
        m.automations.automations.reverse();
        for a in &mut m.automations.automations {
            if a.id == id && Some(a.version) == last(manifest::tutoring(), id) {
                a.mode = manifest::RunMode::Shadow;
            }
        }
        let shown = newest(&m);
        let one = shown.iter().find(|a| a.id == id).expect("listed");
        assert_eq!(Some(one.version), last(&m, id), "NOT THE NEWEST VERSION");
        assert_eq!(
            automation(&m, one, None)["mode"],
            "shadow",
            "THE PACK'S MODE"
        );
        assert_eq!(automation(&m, shown[0], None)["mode"], "live");
    }
}
