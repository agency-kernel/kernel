//! A tenant's own popups (ADR 036 decision 8): one document in the pack's format (`popups/1`) with its texts in it, and
//! the pack popups it switches off: its shape and size at save, every check against the pack at publish.
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::Reason;
use manifest::Manifest;
use manifest::cel;
use manifest::i18n::{ENGLISH, canonical_tag};
use manifest::popups::{FORMAT, Popup, check_one, check_text, keys};
use serde::Deserialize;
use serde_json::Value as Json;

/// The limits of a tenant's document, read from declared config keys (H11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PopupLimits {
    /// The most popups (`popups.live_max`).
    pub popups: usize,
    /// The longest text, in characters (`popups.text_max`).
    pub text_chars: usize,
    /// The most bytes its JSON may take (`popups.document_max_bytes`).
    pub bytes: usize,
}

/// Texts by language tag, then by key.
pub type PopupTexts = BTreeMap<String, BTreeMap<String, String>>;

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Declared {
    format: String,
    #[serde(default)]
    popups: Vec<Popup>,
    #[serde(default)]
    texts: PopupTexts,
    /// Pack popups switched off, by id.
    #[serde(default)]
    off: BTreeSet<String>,
}

/// One tenant's document, as it was sent and as it reads.
#[derive(Debug, Clone, PartialEq)]
pub struct TenantPopups {
    source: Json,
    doc: Declared,
}

impl Default for TenantPopups {
    fn default() -> Self {
        Self {
            source: serde_json::json!({ "format": FORMAT }),
            doc: Declared {
                format: FORMAT.to_string(),
                ..Declared::default()
            },
        }
    }
}

fn invalid(p: &Popup, detail: impl Into<Json>) -> Reason {
    Reason::new("popup.invalid")
        .with("popup", p.id.as_str())
        .with("detail", detail)
}

/// The text of `key` for a reader of `locale`: their language, each shorter tag, English, then any language that has
/// it (an agency need not write in English).
pub fn text_in<'a>(texts: &'a PopupTexts, key: &str, locale: Option<&str>) -> Option<&'a str> {
    let mut tag = locale.and_then(canonical_tag);
    while let Some(t) = tag {
        if let Some(v) = texts.get(&t).and_then(|l| l.get(key)) {
            return Some(v);
        }
        tag = t.rsplit_once('-').map(|(short, _)| short.to_string());
    }
    texts
        .get(ENGLISH)
        .into_iter()
        .chain(texts.values())
        .find_map(|l| l.get(key))
        .map(String::as_str)
}

impl TenantPopups {
    /// A stored document. Its limits were checked when it was saved.
    pub fn read(v: &Json) -> Result<Self, Reason> {
        let doc: Declared = serde_json::from_value(v.clone())
            .map_err(|e| Reason::new("popup.document_format").with("detail", e.to_string()))?;
        if doc.format != FORMAT {
            return Err(Reason::new("popup.document_format").with("detail", "format"));
        }
        Ok(Self {
            source: v.clone(),
            doc,
        })
    }

    /// The document a save sends: its shape, its size and how many popups it holds. Nothing here reads the pack: a
    /// draft may name what the pack lacks until it is published.
    pub fn parse(v: &Json, lim: PopupLimits) -> Result<Self, Reason> {
        let too_large = |max: usize| Reason::new("popup.document_too_large").with("max", max);
        if v.to_string().len() > lim.bytes {
            return Err(too_large(lim.bytes));
        }
        let d = Self::read(v)?;
        if d.doc.popups.len() > lim.popups {
            return Err(too_large(lim.popups));
        }
        Ok(d)
    }

    pub fn source(&self) -> &Json {
        &self.source
    }
    pub fn popups(&self) -> &[Popup] {
        &self.doc.popups
    }
    pub fn texts(&self) -> &PopupTexts {
        &self.doc.texts
    }

    /// Whether this document switches the pack's popup `p` off. Never one the pack locks, even if it was locked
    /// after the document was published.
    pub fn switches_off(&self, p: &Popup) -> bool {
        !p.locked && self.doc.off.contains(&p.id)
    }

    /// Every refusal of a publish against the pack (empty: it may be published), except whether its units and people
    /// exist, which the kernel reads.
    pub fn check(&self, m: &Manifest, lim: PopupLimits) -> Vec<Reason> {
        let mut out = vec![];
        for id in &self.doc.off {
            match m.popups.popups.iter().find(|p| p.id == *id) {
                None => out.push(Reason::new("popup.unknown_id").with("path", format!("off.{id}"))),
                Some(p) if p.locked => {
                    out.push(Reason::new("popup.locked").with("popup", id.as_str()));
                }
                Some(_) => {}
            }
        }
        let max = lim.text_chars;
        let langs = m.languages();
        for (lang, texts) in &self.doc.texts {
            if !langs.contains(&lang.as_str()) {
                out.push(Reason::new("popup.unknown_id").with("path", format!("texts.{lang}")));
            }
            for (key, text) in texts {
                let n = text.chars().count();
                if text.trim().is_empty() || n > max || text.chars().any(unseen) {
                    out.push(
                        Reason::new("popup.text_length")
                            .with("lang", lang.as_str())
                            .with("key", key.as_str())
                            .with("max", max),
                    );
                }
            }
        }
        let mut ids = BTreeSet::new();
        for p in &self.doc.popups {
            if !ids.insert(&p.id) {
                out.push(invalid(p, "declared twice"));
            }
            // The pack's checks first: they bound the condition before it is parsed.
            if let Err(e) = check_one(m, p).and_then(|()| tenant_rules(p)) {
                out.push(invalid(p, e));
            }
            for k in keys(p) {
                let mut found = self.doc.texts.values().filter_map(|l| l.get(k)).peekable();
                if found.peek().is_none() {
                    out.push(
                        Reason::new("popup.no_text")
                            .with("popup", p.id.as_str())
                            .with("key", k.as_str()),
                    );
                }
                for e in found.filter_map(|t| check_text(m, p, t).err()) {
                    out.push(invalid(p, e));
                }
            }
        }
        out
    }
}

/// A character a reader does not see and that may change what they read: a control but the line end, and those that
/// turn the direction of the text around them.
fn unseen(c: char) -> bool {
    (c.is_control() && c != '\n') || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// What only a tenant's popup must hold: a condition that walks a list is refused, since nested walks cost far more
/// than their length says (`x in list` stays), and `locked` is the pack's word. One that blocks can be acknowledged:
/// nobody checks that an agency's condition ever stops holding.
fn tenant_rules(p: &Popup) -> Result<(), String> {
    if p.locked {
        return Err("locked is for a pack's popup".into());
    }
    if p.when.as_deref().is_some_and(cel::walks_a_list) {
        return Err("when: no all, exists, map or filter".into());
    }
    if p.blocking && !p.actions.iter().any(|a| a.acknowledge) {
        return Err("a blocking popup of an agency needs acknowledge".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lim() -> PopupLimits {
        crate::Limits::declared().popup_docs
    }

    fn doc() -> Json {
        json!({
            "format": "popups/1",
            "popups": [{ "id": "news", "as": "dialog", "on": ["sign_in", { "page": "route.sessions" }],
                "for": [{ "audience": "tutor" }], "show": "once", "title": "news.t",
                "units": ["00000000-0000-0000-0000-000000000001"], "when": "person.status == 'active'" }],
            "texts": { "fr": { "news.t": "Bonjour {first_name}" } }
        })
    }

    fn codes(v: &Json) -> Vec<String> {
        let mut m = manifest::tutoring().clone();
        m.popups.person = Some("individual".into());
        let d = TenantPopups::parse(v, lim()).expect("the document reads");
        d.check(&m, lim()).into_iter().map(|r| r.code).collect()
    }

    #[test]
    fn a_tenant_document_is_checked_before_it_is_published() {
        assert_eq!(codes(&doc()), Vec::<String>::new());
        let with = |path: &str, v: Json| {
            let mut d = doc();
            *d.pointer_mut(path).expect("the path is there") = v;
            d
        };
        let when = |w: &str| with("/popups/0/when", json!(w));
        for (d, code) in [
            (
                with("/popups/0/on/1/page", json!("route.nowhere")),
                "popup.invalid",
            ),
            (
                with("/popups/0/for/0/audience", json!("pilot")),
                "popup.invalid",
            ),
            (when("person.nowhere == 1"), "popup.invalid"),
            (when("[1, 2].all(x, x > 0)"), "popup.invalid"),
            (
                with("/popups/0/title", json!("news.other")),
                "popup.no_text",
            ),
            (
                with("/texts/fr/news.t", json!("{nowhere}")),
                "popup.invalid",
            ),
            (with("/texts/fr/news.t", json!("")), "popup.text_length"),
            (with("/texts/fr/news.t", json!(" \n ")), "popup.text_length"),
            (
                with("/texts/fr/news.t", json!("a\u{202e}b")),
                "popup.text_length",
            ),
            (
                with("/texts/fr/news.t", json!("x".repeat(3000))),
                "popup.text_length",
            ),
        ] {
            assert_eq!(codes(&d), [code], "POPUP TENANT CHECK: {d}");
        }
        // One that blocks ends by its own action, whatever its condition does.
        let blocking = |show: &str, action: Json| {
            let mut d = doc();
            let p = &mut d["popups"][0];
            (p["blocking"], p["show"], p["actions"]) = (json!(true), json!(show), json!([action]));
            codes(&d)
        };
        let ok = json!({ "acknowledge": true, "label": "news.t" });
        let away = json!({ "route": "route.sessions", "label": "news.t" });
        assert_eq!(blocking("until_done", ok.clone()), Vec::<String>::new());
        assert_eq!(
            blocking("every_time", ok),
            ["popup.invalid"],
            "POPUP BLOCKING ENDS"
        );
        assert_eq!(
            blocking("until_done", away),
            ["popup.invalid"],
            "POPUP BLOCKING TENANT"
        );
        let mut d = doc();
        d["off"] = json!(["nothing"]);
        d["texts"]["xx"] = json!({});
        d["popups"][0]["locked"] = json!(true);
        assert_eq!(
            codes(&d),
            ["popup.unknown_id", "popup.unknown_id", "popup.invalid"]
        );
    }

    /// A condition that could nest too deep for the parser is refused before it is parsed: it would abort the process.
    #[test]
    fn a_condition_too_deep_or_too_long_is_refused_unparsed() {
        let when = |w: String| {
            let mut d = doc();
            d["popups"][0]["when"] = json!(w);
            codes(&d)
        };
        for deep in [
            format!("{}true{}", "(".repeat(200), ")".repeat(200)),
            format!("{}1{} == []", "[".repeat(200), "]".repeat(200)),
            format!("1{} > 1", "+1".repeat(240)),
            format!("person{}", ".a".repeat(240)),
            format!("true{}", " in true".repeat(60)),
            format!("{}true{}", "(".repeat(20_000), ")".repeat(20_000)),
        ] {
            assert_eq!(when(deep), ["popup.invalid"], "POPUP CONDITION DEPTH");
        }
        let long = format!("person.status == '{}'", "x".repeat(500));
        assert_eq!(when(long), ["popup.invalid"]);
    }

    #[test]
    fn a_locked_pack_popup_is_never_switched_off() {
        let mut m = manifest::tutoring().clone();
        let own: TenantPopups = TenantPopups::read(&doc()).unwrap();
        let pack = |id: &str, locked: bool| Popup {
            id: id.into(),
            locked,
            ..own.popups()[0].clone()
        };
        m.popups.popups = vec![pack("rules", true), pack("tips", false)];
        let off = json!({ "format": "popups/1", "off": ["rules", "tips"] });
        let d = TenantPopups::parse(&off, lim()).unwrap();
        let said: Vec<String> = d.check(&m, lim()).into_iter().map(|r| r.code).collect();
        assert_eq!(said, ["popup.locked"], "POPUP LOCKED REFUSED");
        // One the pack locked after the publish stays on.
        let on: Vec<bool> = m.popups.popups.iter().map(|p| d.switches_off(p)).collect();
        assert_eq!(on, [false, true], "POPUP LOCKED STAYS ON");
    }

    #[test]
    fn a_tenant_document_has_a_shape_and_a_size() {
        let code = |v: &Json| TenantPopups::parse(v, lim()).unwrap_err().code;
        assert_eq!(
            code(&json!({ "format": "popups/2" })),
            "popup.document_format"
        );
        assert_eq!(
            code(&json!({ "format": "popups/1", "x": 1 })),
            "popup.document_format"
        );
        let mut many = doc();
        many["popups"] = json!(vec![doc()["popups"][0].clone(); 500]);
        assert_eq!(code(&many), "popup.document_too_large");
        let mut long = doc();
        long["texts"]["fr"]["news.t"] = json!("x".repeat(2_000_000));
        assert_eq!(code(&long), "popup.document_too_large");
    }

    #[test]
    fn a_text_falls_back_to_any_language() {
        let t: PopupTexts = serde_json::from_value(
            json!({ "fr": { "a": "A fr", "b": "B fr" }, "en": { "a": "A en" } }),
        )
        .unwrap();
        assert_eq!(text_in(&t, "a", Some("fr-CA")), Some("A fr"));
        assert_eq!(text_in(&t, "a", Some("de")), Some("A en"));
        assert_eq!(text_in(&t, "b", Some("en")), Some("B fr"));
        assert_eq!(text_in(&t, "c", None), None);
    }
}
