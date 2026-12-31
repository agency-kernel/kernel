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

/// The channels the pack's steps send `template` on, each with those the agency uses in its place: none of one
/// it is only offered and did not ask for. Steps that share a template add up: a copy only offered takes nothing from
/// the message sent beside it.
fn goes_on(m: &Manifest, template: &str, own: &J) -> BTreeMap<String, Vec<String>> {
    let steps = m.flow_steps();
    let steps = steps.iter().filter(|s| s.notify.template == template);
    let used = |s: &manifest::Notify, c: &String| match &own[template][c] {
        J::String(one) => vec![one.clone()],
        J::Array(all) => (all.iter().filter_map(J::as_str).map(str::to_string)).collect(),
        _ if s.offered.contains(c) => vec![],
        _ => vec![c.clone()],
    };
    let channels = |n: &manifest::Notify| {
        let all = std::iter::once(&n.channel).chain(&n.also);
        let each = all.map(|c| (c.clone(), used(n, c)));
        each.collect::<Vec<_>>()
    };
    let mut on: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (from, to) in steps.flat_map(|s| channels(s.notify)) {
        let all = on.entry(from).or_default();
        for c in to {
            if !all.contains(&c) {
                all.push(c);
            }
        }
    }
    on
}

fn templates(m: &Manifest, own: &J, channels: &J, off: &[&str], locale: Option<&str>) -> Vec<J> {
    let one = |t: &manifest::TemplateDecl| {
        let label = t.label.as_deref().and_then(|l| m.label_in(l, locale));
        let variant = |v: &manifest::Variant| texts(m, &v.text, &own[&t.key][&v.id]);
        let (default, others): (Vec<_>, Vec<_>) =
            t.variants.iter().partition(|v| v.applies_when.is_empty());
        let variants: BTreeMap<&str, J> =
            others.iter().map(|v| (v.id.as_str(), variant(v))).collect();
        let goes_on = goes_on(m, &t.key, channels);
        json!({
            "key": t.key, "label": label.unwrap_or(&t.key), "variables": t.variables,
            "required": t.required, "off": !t.required && off.contains(&t.key.as_str()),
            // Of each, the first channel (what clients read before there could be several), then all.
            "sent_on": goes_on.iter().filter_map(|(c, on)| Some((c, on.first()?))).collect::<BTreeMap<_, _>>(),
            "goes_on": goes_on,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Each channel the pack names for a step is on the page, those beside its first too.
    #[test]
    fn the_page_shows_every_channel_of_a_step() {
        let mut m = manifest::tutoring().clone();
        let key = "message.report.write_now";
        for a in &mut m.automations.automations {
            for x in &mut a.actions {
                if let manifest::Action::Notify(n) = x
                    && n.template == key
                {
                    n.also = vec!["email".into()];
                }
            }
        }
        let own = json!({ key: { "email": ["sms", "push"] } });
        let got = json!(goes_on(&m, key, &own));
        let want = json!({ "in_app": ["in_app"], "email": ["sms", "push"] });
        assert_eq!(got, want, "a channel BESIDE THE FIRST is missing");
    }

    /// A copy the pack only offers, with the words of a message it sends: the page tells of the message, whichever of the
    /// two comes first, and of a channel that is only offered that it is on none.
    #[test]
    fn a_copy_only_offered_hides_no_message() {
        let key = "message.report.write_now";
        for copy_first in [false, true] {
            let mut m = manifest::tutoring().clone();
            for a in &mut m.automations.automations {
                let of_it = |x: &&manifest::Action| matches!(x, manifest::Action::Notify(n) if n.template == key);
                let Some(manifest::Action::Notify(n)) = a.actions.iter().find(of_it).cloned()
                else {
                    continue;
                };
                let mut copy = n.clone();
                copy.id = "copy".into();
                copy.also = vec!["email".into()];
                copy.offered = vec!["in_app".into(), "email".into()];
                let at = if copy_first { 0 } else { a.actions.len() };
                a.actions.insert(at, manifest::Action::Notify(copy));
            }
            let got = json!(goes_on(&m, key, &J::Null));
            assert_eq!(
                got["in_app"],
                json!(["in_app"]),
                "the message is HIDDEN by its copy"
            );
            assert_eq!(got["email"], json!([]), "a channel NOBODY ASKED FOR shows");
        }
    }
}
