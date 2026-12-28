//! `GET /v1/settings/explain` (ADR 029 item 7): every key of the settings document with where its value comes from
//! (each level's value, ceiling, bounds or options, org-unit overrides; `kernel::config_explain`) and how a console
//! shows it (group, help text, risk, order: `packs/core/config-registry.ui.yaml`). The kernel decides access (the
//! same Cedar `view` on the tenant's `Settings` as `GET /v1/settings`) and hides secret values; this edge only adds
//! the presentation and resolves labels in the caller's locale (`?locale=`, English otherwise). No key name appears
//! here.
use std::collections::BTreeMap;

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use kernel::config_explain::{ExplainDoc, ExplainItem};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/settings/explain", get(read))
}

/// An i18n key's text for `locale`, or the key itself (the manifest's label check keeps that from happening).
fn text(s: &Shared, key: &str, locale: Option<&str>) -> String {
    s.manifest
        .label_in(key, locale)
        .map_or_else(|| key.to_string(), String::from)
}

fn item_json(s: &Shared, x: &ExplainItem, locale: Option<&str>) -> J {
    let ui = s.manifest.registry_ui.as_ref();
    let shown = ui.and_then(|u| u.key(&x.key));
    let group = shown.and_then(|k| {
        let u = ui?;
        let g = u.groups.iter().find(|g| g.id == k.group)?;
        Some(json!({
            "id": g.id,
            "label": text(s, &g.label, locale),
            "order": u.group_position(&g.id),
        }))
    });
    json!({
        "key": x.key,
        "type": x.ty,
        "label": text(s, &x.label, locale),
        "secret": x.secret,
        "confirm": x.confirm,
        "pairs": x.pairs,
        "value": x.value,
        "source": x.source.as_str(),
        "default": x.default,
        "levels": {
            "platform": x.platform,
            "pack": x.pack,
            "targeted": x.targeted,
            "tenant": x.tenant,
            "groups": x.groups,
        },
        "safety": x.safety,
        "ambiguous": x.ambiguous,
        "units_gone": x.units_gone,
        "in_record": x.in_record,
        "ceiling": x.ceiling,
        "min": x.min,
        "max": x.max,
        "options": x.options,
        "org_unit_overrides": x.org_unit_overrides,
        "can_edit": x.can_edit,
        "group": group,
        "order": shown.map(|k| k.order),
        "risk": shown.map(|k| k.risk.as_str()),
        "help": shown.map(|k| text(s, &k.help, locale)),
        "level": shown.map(|k| k.level.as_str()),
        "sentence": shown.and_then(|k| Some(text(s, k.sentence.as_deref()?, locale))),
        "effect": shown.and_then(|k| Some(text(s, k.effect.as_deref()?, locale))),
        "words": shown
            .and_then(|k| k.words.as_deref())
            .map(|w| manifest::registry_ui::words_of(&text(s, w, locale)).into_iter().map(String::from).collect::<Vec<_>>()),
    })
}

fn doc_json(s: &Shared, d: &ExplainDoc, locale: Option<&str>) -> J {
    let items: Vec<J> = d.items.iter().map(|x| item_json(s, x, locale)).collect();
    json!({ "items": items, "version": d.version })
}

async fn read(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    // One record's context (ADR 011): the kernel takes the targets from that record, never from the query.
    let d = match (p.get("entity"), p.get("id")) {
        (None, None) => s.kernel.settings_explain(&c).await?,
        (Some(entity), Some(id)) => {
            let id = crate::records::bad_id(id)?;
            s.kernel.settings_explain_for_record(&c, entity, id).await?
        }
        (entity, _) => {
            let missing = if entity.is_some() { "id" } else { "entity" };
            return Err(Problem(kernel_api::PortError::Invalid(
                kernel_api::Reason::new("field.missing").with("field", missing),
            )));
        }
    };
    Ok(Json(doc_json(&s, &d, p.get("locale").map(String::as_str))))
}
