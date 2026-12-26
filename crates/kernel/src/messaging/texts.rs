//! An agency's own message texts (`messaging.texts`): template, variant, channel, language, text. What is not in the
//! map reads the pack's text, so taking an entry out is the return to standard.
//!
//! - Checked when it is set, a draft included: each entry names a declared template, variant, channel and language,
//!   its text is not blank, fits `messaging.text_max_length` and uses only the template's variables. It
//!   shows the variables the template cannot do without (`shows`, such as a code to type in).
//! - Chosen when the message is sent. At each step of the reader's language (`fr-CA`, `fr`, English) the agency's
//!   text wins, then the pack's: an agency that wrote English only does not turn its French messages English.
//! - Plain words, never markup: the text itself is escaped for the channel, as its values are.
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::messaging::{TextFormat, escape_text, render};
use kernel_api::{ConfigKey, Reason, RequestCtx};
use manifest::Manifest;
use manifest::i18n::{ENGLISH, canonical_tag};
use serde_json::Value as J;

use crate::{Kernel, KernelError};

const TEXTS: ConfigKey = ConfigKey("messaging.texts");
const TEXT_MAX: ConfigKey = ConfigKey("messaging.text_max_length");

/// The setting's value: template, variant, channel, language, text.
pub(crate) type OwnTexts = BTreeMap<String, ByVariant>;
type ByVariant = BTreeMap<String, BTreeMap<String, BTreeMap<String, String>>>;

/// What an agency's text may name.
#[derive(Debug, Clone, Default)]
pub(crate) struct Wording {
    channels: BTreeSet<String>,
    languages: BTreeSet<String>,
    /// The languages the pack words each (template, variant) in.
    pack: BTreeMap<(String, String), BTreeSet<String>>,
}

impl Wording {
    pub(crate) fn from_manifest(m: &Manifest) -> Self {
        let languages: BTreeSet<String> = m.languages().into_iter().map(String::from).collect();
        let worded = |key: &str| {
            let has = |l: &&String| {
                *l == ENGLISH || m.translations.get(*l).is_some_and(|t| t.contains_key(key))
            };
            languages.iter().filter(has).cloned().collect()
        };
        let pack = m
            .messaging
            .templates
            .iter()
            .flat_map(|t| t.variants.iter().map(move |v| (t, v)))
            .map(|(t, v)| ((t.key.clone(), v.id.clone()), worded(&v.text)))
            .collect();
        Self {
            channels: m.messaging.channels.iter().cloned().collect(),
            languages,
            pack,
        }
    }

    pub(crate) fn has_channel(&self, channel: &str) -> bool {
        self.channels.contains(channel)
    }

    /// The agency's text for one message, or `None` for the pack's.
    pub(crate) fn own<'a>(
        &self,
        texts: &'a OwnTexts,
        (template, variant): (&str, &str),
        channel: &str,
        locale: Option<&str>,
    ) -> Option<&'a str> {
        let own = texts.get(template)?.get(variant)?.get(channel)?;
        let pack = self
            .pack
            .get(&(template.to_string(), variant.to_string()))?;
        let mut tag = locale.and_then(canonical_tag);
        while let Some(t) = tag.take().filter(|t| t != ENGLISH) {
            if let Some(text) = own.get(&t) {
                return Some(text);
            }
            if pack.contains(&t) {
                return None;
            }
            tag = t.rsplit_once('-').map(|(rest, _)| rest.to_string());
        }
        own.get(ENGLISH).map(String::as_str)
    }
}

/// `text` with its values filled in, all of it escaped for the channel's `format`. `None` when it names a variable the
/// message does not carry (the pack changed since the text was checked): the pack's text is sent instead.
pub(crate) fn fill(format: TextFormat, text: &str, params: &J) -> Option<String> {
    let known = |p: &String| params.get(p).is_some_and(|v| !v.is_null());
    manifest::placeholders(text)
        .iter()
        .all(known)
        .then(|| render(&escape_text(text, format), params, format))
}

/// A brace that opens or closes no placeholder: it would be sent as written.
fn stray_brace(text: &str) -> Option<String> {
    let rest = manifest::placeholders(text)
        .iter()
        .fold(text.to_string(), |t, p| t.replace(&format!("{{{p}}}"), ""));
    rest.chars()
        .find(|c| matches!(c, '{' | '}'))
        .map(String::from)
}

impl Kernel {
    pub(crate) async fn own_texts(&self, ctx: &RequestCtx) -> Result<OwnTexts, KernelError> {
        serde_json::from_value(self.k_setting(ctx, TEXTS).await?)
            .map_err(|e| KernelError::Config(format!("messaging.texts: {e}")))
    }

    /// Refuses a value of `messaging.texts` that names something undeclared or could not be sent.
    pub(crate) fn check_message_texts(&self, value: &J) -> Result<(), KernelError> {
        let bad = |code: &str, at: String| Reason::new(code).with("at", at);
        let Some(decl) = self.config.as_ref().map(|c| &c.messaging) else {
            return Err(KernelError::Config("no manifest: messaging is off".into()));
        };
        let max = self.base_setting(TEXT_MAX.0)?.as_u64().unwrap_or_default();
        let w = &decl.wording;
        let entries = |v: &J| v.as_object().cloned().unwrap_or_default();
        for (template, variants) in entries(value) {
            for (variant, channels) in entries(&variants) {
                let id = (template.clone(), variant.clone());
                let declared = decl
                    .templates
                    .get(&template)
                    .filter(|_| w.pack.contains_key(&id));
                let Some(t) = declared else {
                    let at = format!("{template}/{variant}");
                    return Err(KernelError::Invalid(bad("messaging.text_unknown", at)));
                };
                for (channel, languages) in entries(&channels) {
                    for (language, text) in entries(&languages) {
                        let at = format!("{template}/{variant}/{channel}/{language}");
                        let text = text.as_str().unwrap_or_default();
                        let shown = manifest::placeholders(text);
                        let unknown = (shown.iter())
                            .find(|p| !t.variables.contains_key(*p))
                            .cloned()
                            .or_else(|| stray_brace(text));
                        let r = if !w.channels.contains(&channel)
                            || !w.languages.contains(&language)
                        {
                            bad("messaging.text_unknown", at)
                        } else if text.trim().is_empty() {
                            bad("messaging.text_empty", at)
                        } else if text.chars().count() as u64 > max {
                            bad("messaging.text_too_long", at).with("max", max as i64)
                        } else if let Some(p) = unknown {
                            bad("messaging.text_unknown_variable", at).with("variable", p)
                        } else if let Some(v) = t.shows.iter().find(|v| !shown.contains(*v)) {
                            bad("messaging.text_lacks_variable", at).with("variable", v.as_str())
                        } else {
                            continue;
                        };
                        return Err(KernelError::Invalid(r));
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const CANCELLED: (&str, &str) = ("message.occurrence.cancelled", "default");

    /// The pack words this template in English and French.
    #[test]
    fn the_reader_keeps_their_language() {
        let w = Wording::from_manifest(manifest::tutoring());
        let texts = |t: J| -> OwnTexts {
            let all = json!({ CANCELLED.0: { CANCELLED.1: { "sms": t } } });
            serde_json::from_value(all).unwrap()
        };
        let own = |t: &OwnTexts, l: Option<&str>| w.own(t, CANCELLED, "sms", l).map(String::from);
        let english = texts(json!({ "en": "Off" }));
        assert_eq!(own(&english, Some("en")).as_deref(), Some("Off"));
        assert_eq!(own(&english, None).as_deref(), Some("Off"));
        assert_eq!(
            own(&english, Some("fr-CA")),
            None,
            "an English text replaced the pack's French one"
        );
        let both = texts(json!({ "en": "Off", "fr": "Annulé" }));
        assert_eq!(own(&both, Some("fr-CA")).as_deref(), Some("Annulé"));
        assert_eq!(own(&both, Some("de")).as_deref(), Some("Off"));
        assert_eq!(w.own(&both, CANCELLED, "email", Some("fr")), None);
    }

    #[test]
    fn an_agencys_text_is_words_never_markup() {
        let html = TextFormat::Html;
        let p = json!({ "title": "A & B" });
        assert_eq!(
            fill(html, "<b>{title}", &p).as_deref(),
            Some("&lt;b&gt;A &amp; B"),
            "markup in an agency's text was sent as markup"
        );
        let two = json!({ "title": "A\nB" });
        for (format, sent) in [(TextFormat::Plain, "Hi\n\nA B"), (html, "Hi<br><br>A B")] {
            assert_eq!(
                fill(format, "Hi\r\n\n{title}", &two).as_deref(),
                Some(sent),
                "an agency's line breaks stay, a value's do not"
            );
        }
        assert_eq!(
            fill(html, "On: {room}", &p),
            None,
            "a variable the message does not carry"
        );
    }
}
