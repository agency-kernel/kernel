//! The tenant's screen overlay document (`screen-overlays/1`, ADR 030) and its checks: the format and size at save,
//! every check against the pack at publish, and the label a reader gets with the tenant's overrides.
use std::collections::BTreeMap;

use kernel_api::Reason;
use kernel_api::targets::Dimension;
use manifest::Manifest;
use manifest::i18n::{ENGLISH, canonical_tag};
use manifest::targets::{AppliesWhen, Audiences, Entry, check_slot};
use serde::{Deserialize, Serialize};

use super::filters::FilterOverlay;
use super::narrow::{CALLER_TARGETS, FORM_BLOCK, MenuOverlay, NodeOverlay, kept_fields};
use super::terms::{self, Terms, Texts};

/// The document's format tag.
pub const FORMAT: &str = "screen-overlays/1";
/// The size limits of a document (ADR 030 decision 6), read from declared config keys (`screens.*`, H11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayLimits {
    /// The most bytes a document's JSON may take.
    pub bytes: usize,
    /// The most label overrides of a document, over every language.
    pub labels: usize,
    /// The longest label override, in characters.
    pub label_chars: usize,
    /// The most node entries of a document.
    pub nodes: usize,
    /// The most filters of one block.
    pub filters: usize,
}
/// Keys a tenant never overrides: refusal texts (ADR 030 decision 3).
pub(super) const NOT_LABELS: &str = "reason.";

/// Label overrides: language (a pack language tag) to i18n key to text.
pub type Labels = BTreeMap<String, BTreeMap<String, String>>;

/// One tenant's screen customisation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverlayDoc {
    pub format: String,
    /// Level 1: texts per language.
    #[serde(default)]
    pub labels: Labels,
    /// Level 2: per (page, node id, target), at most one entry each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<NodeOverlay>,
    #[serde(default, skip_serializing_if = "MenuOverlay::is_empty")]
    pub menu: MenuOverlay,
    /// The glossary (decision 10): the tenant's words for the pack's declared terms.
    #[serde(default, skip_serializing_if = "Terms::is_empty")]
    pub terms: Terms,
    /// The filters of each filter block (ADR 039), at most one entry each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<FilterOverlay>,
}

impl Default for OverlayDoc {
    fn default() -> Self {
        OverlayDoc {
            format: FORMAT.to_string(),
            labels: Labels::new(),
            nodes: vec![],
            menu: MenuOverlay::default(),
            terms: Terms::new(),
            filters: vec![],
        }
    }
}

pub(super) fn format_refusal(path: impl Into<serde_json::Value>) -> Reason {
    Reason::new("ui.overlay.format").with("path", path)
}

/// Every condition is one a screen is chosen by, with a value the pack declares.
fn targets_known(m: &Manifest, w: &AppliesWhen) -> bool {
    let taken = |d| d == Dimension::Audience || CALLER_TARGETS.contains(&d);
    w.conditions().all(|(d, _)| taken(d)) && m.targets.check(w, Audiences::Roles).is_ok()
}

/// No reader is given two values of one property by equally specific entries (ADR 011).
fn settled<T: PartialEq>(
    m: &Manifest,
    entries: &[&NodeOverlay],
    get: impl Fn(&NodeOverlay) -> Option<&T>,
) -> bool {
    let set: Vec<Entry<'_, T>> = entries
        .iter()
        .filter_map(|e| {
            let when = &e.applies_when;
            get(e).map(|value| Entry { when, value })
        })
        .collect();
    check_slot(&m.targets, Audiences::Roles, "", &set).is_ok()
}

impl OverlayDoc {
    /// The document a save sends, or why it is not one: its shape (unknown members refused), its format tag and its
    /// size. Nothing here reads the pack: a draft may name what the pack lacks until it is published.
    pub fn parse(v: &serde_json::Value, lim: OverlayLimits) -> Result<OverlayDoc, Reason> {
        let bytes = serde_json::to_vec(v).map_or(usize::MAX, |b| b.len());
        if bytes > lim.bytes {
            return Err(Reason::new("ui.overlay.too_large").with("max", lim.bytes));
        }
        let d: OverlayDoc =
            serde_json::from_value(v.clone()).map_err(|e| format_refusal(e.to_string()))?;
        if d.format != FORMAT {
            return Err(format_refusal("format"));
        }
        let words: usize = d.terms.values().map(|e| e.words.len() * 2).sum();
        if d.labels.values().map(BTreeMap::len).sum::<usize>() + words > lim.labels {
            return Err(Reason::new("ui.overlay.too_large").with("max", lim.labels));
        }
        if d.nodes.len() > lim.nodes {
            return Err(Reason::new("ui.overlay.too_large").with("max", lim.nodes));
        }
        Ok(d)
    }

    /// Every refusal of a publish of this document against the pack `m` (empty: it may be published).
    pub fn check(&self, m: &Manifest, lim: OverlayLimits) -> Vec<Reason> {
        let mut out = vec![];
        let langs = m.languages();
        for (lang, texts) in &self.labels {
            for (key, text) in texts {
                if !langs.contains(&lang.as_str())
                    || key.starts_with(NOT_LABELS)
                    || !m.labels.contains_key(key)
                {
                    out.push(
                        Reason::new("ui.overlay.unknown_label")
                            .with("lang", lang.as_str())
                            .with("key", key.as_str()),
                    );
                    continue;
                }
                let n = text.chars().count();
                if n == 0 || n > lim.label_chars || text.chars().any(char::is_control) {
                    out.push(
                        Reason::new("ui.overlay.label_length")
                            .with("lang", lang.as_str())
                            .with("key", key.as_str())
                            .with("max", lim.label_chars),
                    );
                }
            }
        }
        out.extend(self.check_nodes(m));
        out.extend(terms::check(&self.terms, m, lim.label_chars));
        out
    }

    /// The texts this document gives a reader (its overrides and glossary).
    pub fn texts(&self) -> Texts {
        Texts {
            labels: self.labels.clone(),
            terms: self.terms.clone(),
        }
    }

    /// The level-2 refusals: unknown ids, an entry repeated, the page root hidden, a required field hidden from a
    /// form.
    fn check_nodes(&self, m: &Manifest) -> Vec<Reason> {
        let mut out = vec![];
        let unknown = |path: String| Reason::new("ui.overlay.unknown_id").with("path", path);
        let mut seen = std::collections::BTreeSet::new();
        for (i, e) in self.nodes.iter().enumerate() {
            if !seen.insert((&e.page, &e.node, e.applies_when.describe())) {
                out.push(format_refusal(format!("nodes.{i}")));
            }
            let Some(page) = m.ui.pages.get(&e.page) else {
                out.push(unknown(format!("nodes.{i}.page")));
                continue;
            };
            let mut all = vec![];
            page.root.walk(&mut all);
            let Some(n) = all.into_iter().find(|n| n.id == e.node) else {
                out.push(unknown(format!("nodes.{i}.node")));
                continue;
            };
            if !targets_known(m, &e.applies_when) {
                out.push(unknown(format!("nodes.{i}.applies_when")));
            }
            if e.hidden == Some(true) && n.id == page.root.id {
                out.push(Reason::new("ui.overlay.root_hidden").with("page", e.page.as_str()));
            }
            let kids: Vec<&String> = n.children.iter().map(|c| &c.id).collect();
            for (list, name, of) in [
                (
                    &e.hide_fields,
                    "hide_fields",
                    n.fields.iter().collect::<Vec<_>>(),
                ),
                (&e.field_order, "field_order", n.fields.iter().collect()),
                (&e.child_order, "child_order", kids),
            ] {
                for (j, id) in list.iter().flatten().enumerate() {
                    let list = list.as_deref().unwrap_or_default();
                    if !of.contains(&id) || list[..j].contains(id) {
                        out.push(unknown(format!("nodes.{i}.{name}.{j}")));
                    }
                }
            }
            if n.block == FORM_BLOCK {
                let required = m
                    .blueprint(&page.entity)
                    .map(kept_fields)
                    .unwrap_or_default();
                for f in e
                    .hide_fields
                    .iter()
                    .flatten()
                    .filter(|f| required.contains(*f))
                {
                    out.push(
                        Reason::new("ui.overlay.required_hidden")
                            .with("page", e.page.as_str())
                            .with("node", e.node.as_str())
                            .with("field", f.as_str()),
                    );
                }
            }
        }
        out.extend(self.ambiguous(m));
        for (name, list) in [("order", &self.menu.order), ("hidden", &self.menu.hidden)] {
            for (j, r) in list.iter().enumerate() {
                if !m.ui.routes.contains_key(r) || list[..j].contains(r) {
                    out.push(unknown(format!("menu.{name}.{j}")));
                }
            }
        }
        out
    }

    /// One refusal per node with a property two entries set differently for a same reader, neither more specific.
    fn ambiguous(&self, m: &Manifest) -> Vec<Reason> {
        let mut by_node: BTreeMap<(&str, &str), Vec<&NodeOverlay>> = BTreeMap::new();
        for e in &self.nodes {
            // An unknown target has its own refusal.
            if targets_known(m, &e.applies_when) {
                by_node.entry((&e.page, &e.node)).or_default().push(e);
            }
        }
        by_node
            .into_iter()
            .filter(|(_, es)| {
                !(settled(m, es, |e| e.hidden.as_ref())
                    && settled(m, es, |e| e.hide_fields.as_ref())
                    && settled(m, es, |e| e.field_order.as_ref())
                    && settled(m, es, |e| e.child_order.as_ref()))
            })
            .map(|((page, node), _)| {
                Reason::new("ui.overlay.ambiguous")
                    .with("page", page)
                    .with("node", node)
            })
            .collect()
    }

    /// What this document names that the pack `m` no longer has (a pack upgrade removed it): one path each,
    /// `labels.<lang>.<key>`. Applying the document skips them; the admin read lists them (ADR 030 decision 7).
    pub fn stale(&self, m: &Manifest) -> Vec<String> {
        let langs = m.languages();
        let mut out = vec![];
        for (lang, texts) in &self.labels {
            for key in texts.keys() {
                if !langs.contains(&lang.as_str()) || !m.labels.contains_key(key) {
                    out.push(format!("labels.{lang}.{key}"));
                }
            }
        }
        // Level 2: the same unknown-id test as publish, without the refusals that are not about ids.
        out.extend(
            self.check_nodes(m)
                .iter()
                .filter(|r| r.code == "ui.overlay.unknown_id")
                .filter_map(|r| {
                    r.params
                        .get("path")
                        .and_then(|p| p.as_str())
                        .map(str::to_string)
                }),
        );
        out.extend(terms::stale(&self.terms, m));
        out
    }
}

/// The tenant's text of `key` for a reader of `locale`, when it answers before the pack's: along the RFC 4647 lookup
/// chain of [`Manifest::label_in`] (the canonical tag, then each shorter tag, then English), the tenant's text for a
/// tag comes before the pack's text for that tag. `None`: the pack's label answers. `reason.*` keys are always the
/// pack's.
pub fn override_in<'a>(
    m: &Manifest,
    over: &'a Labels,
    key: &str,
    locale: Option<&str>,
) -> Option<&'a str> {
    if key.starts_with(NOT_LABELS) || !m.labels.contains_key(key) {
        return None;
    }
    // A language the pack no longer has is stale (ADR 030 decision 7): skipped, its overrides never applied.
    let langs = m.languages();
    let mut tag = locale.and_then(canonical_tag);
    loop {
        let t = tag.take().unwrap_or_else(|| ENGLISH.to_string());
        if let Some(v) = over
            .get(&t)
            .filter(|_| langs.contains(&t.as_str()))
            .and_then(|l| l.get(key))
        {
            return Some(v);
        }
        if t == ENGLISH || m.translations.get(&t).is_some_and(|l| l.contains_key(key)) {
            return None;
        }
        tag = Some(
            t.rsplit_once('-')
                .map_or_else(|| ENGLISH.to_string(), |(rest, _)| rest.to_string()),
        );
    }
}

/// The label of `key` for a reader of `locale` with the tenant's overrides `over` ([`override_in`], else the pack's).
pub fn label_in<'a>(
    m: &'a Manifest,
    over: &'a Labels,
    key: &str,
    locale: Option<&str>,
) -> Option<&'a str> {
    override_in(m, over, key, locale).or_else(|| m.label_in(key, locale))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn over(lang: &str, key: &str, text: &str) -> Labels {
        Labels::from([(
            lang.to_string(),
            BTreeMap::from([(key.to_string(), text.to_string())]),
        )])
    }

    #[test]
    fn the_tenant_text_comes_first_along_the_lookup_chain() {
        let m = manifest::tutoring();
        let k = "field.learner.first_name";
        let fr = over("fr", k, "Prénom de l'élève");
        assert_eq!(
            label_in(m, &fr, k, Some("fr-CA")),
            Some("Prénom de l'élève")
        );
        assert_eq!(label_in(m, &fr, k, Some("en")), Some("First name"));
        assert_eq!(label_in(m, &fr, k, None), Some("First name"));
        // An English override does not replace the pack's French text for a French reader.
        let en = over("en", k, "Given name");
        assert_eq!(label_in(m, &en, k, Some("fr")), Some("Prénom"));
        assert_eq!(label_in(m, &en, k, Some("de")), Some("Given name"));
        // Refusal texts are the pack's whatever the document holds.
        let r = over("en", "reason.record.stale", "x");
        assert_eq!(
            label_in(m, &r, "reason.record.stale", None),
            m.label_in("reason.record.stale", None)
        );
    }

    #[test]
    fn ids_the_pack_lost_are_stale_and_skipped() {
        let m = manifest::tutoring();
        let mut d = OverlayDoc {
            labels: over("fr", "field.learner.gone", "x"),
            ..OverlayDoc::default()
        };
        d.labels.insert(
            "xx".into(),
            BTreeMap::from([("entity.learner".to_string(), "y".to_string())]),
        );
        assert_eq!(
            d.stale(m),
            vec!["labels.fr.field.learner.gone", "labels.xx.entity.learner"]
        );
        assert_eq!(
            label_in(m, &d.labels, "field.learner.gone", Some("fr")),
            None
        );
        // A language the pack lost: its override is skipped, the reader gets the pack's fallback.
        assert_eq!(
            label_in(m, &d.labels, "entity.learner", Some("xx")),
            m.label_in("entity.learner", Some("xx")),
            "an override in a language the pack no longer has is skipped"
        );
    }
}
