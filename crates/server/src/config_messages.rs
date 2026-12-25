//! `GET /v1/config/messages`: every message the pack declares with its standard texts and the agency's own, for the
//! console's Messages page. Read through the settings document, so the kernel decides who sees it and whose texts
//! they are; this edge only shapes the JSON. The texts are written as the setting `messaging.texts` (`PATCH
//! /v1/settings`, or the settings draft).
use std::collections::BTreeMap;

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use kernel_api::{PortError, Reason};
use manifest::Manifest;
use serde_json::{Map, Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/config/messages", get(read))
}

/// `{ channel: { language: { pack, tenant } } }` of one variant; `own` is the agency's part of it.
fn texts(m: &Manifest, text: &str, own: &J) -> J {
    let of = |channel: &String| -> Map<String, J> {
        let one = |l: &str| json!({ "pack": m.label_in(text, Some(l)), "tenant": own[channel][l] });
        let languages = m.languages();
        languages.iter().map(|l| (l.to_string(), one(l))).collect()
    };
    let channels = m.messaging.channels.iter();
    json!(channels.map(|c| (c, of(c))).collect::<BTreeMap<_, _>>())
}

/// The channels the pack's steps send `template` on, each with the one the agency uses.
fn sent_on(m: &Manifest, template: &str, own: &J) -> BTreeMap<String, String> {
    let steps = m.flow_steps();
    let channels = steps.iter().filter(|s| s.notify.template == template);
    let used = |c: &String| own[template][c].as_str().unwrap_or(c).to_string();
    let pair = |c: &String| (c.clone(), used(c));
    channels.map(|s| pair(&s.notify.channel)).collect()
}

fn templates(m: &Manifest, own: &J, channels: &J, off: &[&str], locale: Option<&str>) -> Vec<J> {
    let one = |t: &manifest::TemplateDecl| {
        let label = t.label.as_deref().and_then(|l| m.label_in(l, locale));
        let variant = |v: &manifest::Variant| texts(m, &v.text, &own[&t.key][&v.id]);
        let (default, others): (Vec<_>, Vec<_>) =
            t.variants.iter().partition(|v| v.applies_when.is_empty());
        let variants: BTreeMap<&str, J> =
            others.iter().map(|v| (v.id.as_str(), variant(v))).collect();
        json!({
            "key": t.key, "label": label.unwrap_or(&t.key), "variables": t.variables,
            "required": t.required, "off": !t.required && off.contains(&t.key.as_str()),
            "sent_on": sent_on(m, &t.key, channels),
            // The texts of the variant without a condition, and its id; the others under `variants`.
            "default_variant": default.first().map(|v| &v.id),
            "texts": default.first().map(|v| variant(v)), "variants": variants,
        })
    };
    m.messaging.templates.iter().map(one).collect()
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
    let d = s.kernel.settings(&c).await?;
    let value = |key: &str| {
        let item = d.items.iter().find(|i| i.key == key);
        item.map_or(J::Null, |i| i.value.clone())
    };
    let m = s.manifest;
    let locale = q.get("locale").map(String::as_str);
    let off = value("messaging.off");
    let off: Vec<&str> = off
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(J::as_str)
        .collect();
    // How many, never who: an entry is an address.
    let recipients = value("messaging.test_recipients");
    Ok(Json(json!({
        "version": d.version,
        "channels": m.messaging.channels,
        "locales": m.languages(),
        "test_recipients": recipients.as_array().map_or(0, Vec::len),
        "sender_name": value("messaging.sender_name"),
        "quiet_hours": {
            "start": value("messaging.quiet_hours_start"),
            "end": value("messaging.quiet_hours_end"),
            "channels": value("messaging.quiet_hours_channels"),
        },
        "templates": templates(m, &value("messaging.texts"), &value("messaging.channels"), &off, locale),
    })))
}
