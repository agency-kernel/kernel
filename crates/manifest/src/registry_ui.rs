//! How a console shows the config registry (ADR 029 item 7): `packs/core/config-registry.ui.yaml` gives every
//! declared key a group, a help text key, the risk of changing it (`low`, `medium`, `high`), its order inside the
//! group and its level (`simple`, `advanced`, `platform`); a key may add a sentence with a `{value}` slot, an example
//! of its effect and everyday search words. Help texts and group labels live in `packs/core/i18n/registry.<lang>.yaml`.
//! The kernel carries it to the settings explain answer and decides one thing on it (ADR 029 amendment of 23 Dec): a
//! tenant publish with a `high`-risk change, or a change to a key with no entry, needs a typed reason; one of `low`
//! and `medium` changes only gets a generated reason. The level only decides where a console shows a key.
//!
//! Checked at load: every entry names a declared key, every group is declared once, no two keys of a group share an
//! order, and every help, group label, sentence, effect and words text has English text. A sentence has exactly the
//! slot `{value}` (other languages keep the English placeholders, `i18n::check`); a `simple` key has a sentence; a
//! key a tenant may set is never `platform`; an effect goes with a sentence; words are a comma-separated list. That every declared key has an entry is held by the test
//! `every_registry_key_has_one_presentation_entry` on the shipped core (`RegistryUi::missing`), not at load: test
//! fixtures declare keys of their own, and a key without an entry is still served (without presentation).
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::validate::placeholders;
use crate::{KeyDecl, ManifestError, Scope, err};

/// The file's path, as `Sources` names it.
pub const FILE: &str = "packs/core/config-registry.ui.yaml";
const FORMAT: &str = "config-registry-ui/1";

/// The risk of changing a key, as the console warns about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Risk {
    Low,
    Medium,
    High,
}

impl Risk {
    pub fn as_str(self) -> &'static str {
        match self {
            Risk::Low => "low",
            Risk::Medium => "medium",
            Risk::High => "high",
        }
    }
}

/// Who a key is shown to: in the agency's plain view, under Advanced, or only in the platform console.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Simple,
    Advanced,
    Platform,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Simple => "simple",
            Level::Advanced => "advanced",
            Level::Platform => "platform",
        }
    }
}

/// The only placeholder a sentence has: where the console puts the key's value.
pub const VALUE_SLOT: &str = "value";

/// A group of keys, in file order.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegistryGroup {
    pub id: String,
    /// i18n key of the group's name.
    pub label: String,
}

/// How one key is shown.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyUi {
    pub group: String,
    /// Position inside its group, lowest first.
    pub order: u32,
    pub risk: Risk,
    /// i18n key of the help text.
    pub help: String,
    pub level: Level,
    /// i18n key of the setting as a sentence, with the slot `{value}` (a key without one shows label and help).
    #[serde(default)]
    pub sentence: Option<String>,
    /// i18n key of an example of the effect, shown under the sentence.
    #[serde(default)]
    pub effect: Option<String>,
    /// i18n key of everyday search words, comma-separated.
    #[serde(default)]
    pub words: Option<String>,
}

impl KeyUi {
    /// The i18n keys this entry names, with the field each comes from.
    pub fn texts(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [
            ("help", Some(self.help.as_str())),
            ("sentence", self.sentence.as_deref()),
            ("effect", self.effect.as_deref()),
            ("words", self.words.as_deref()),
        ]
        .into_iter()
        .filter_map(|(f, k)| Some((f, k?)))
    }
}

/// A words text as its list: trimmed, empty parts dropped.
pub fn words_of(text: &str) -> Vec<&str> {
    text.split(',')
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .collect()
}

/// The registry's presentation, checked against the registry.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegistryUi {
    format: String,
    pub groups: Vec<RegistryGroup>,
    pub keys: BTreeMap<String, KeyUi>,
}

impl RegistryUi {
    /// How `key` is shown (every declared key has an entry once loaded).
    pub fn key(&self, key: &str) -> Option<&KeyUi> {
        self.keys.get(key)
    }

    /// The declared keys without an entry, in registry order.
    pub fn missing<'a>(&self, registry: &'a [KeyDecl]) -> Vec<&'a str> {
        registry
            .iter()
            .filter(|k| !self.keys.contains_key(&k.key))
            .map(|k| k.key.as_str())
            .collect()
    }

    /// The position of a group in the file (the console's group order).
    pub fn group_position(&self, id: &str) -> Option<usize> {
        self.groups.iter().position(|g| g.id == id)
    }
}

/// The help text files: `registry.<lang>.yaml` in `packs/core/i18n/`. The language part, when the name is one.
pub(crate) fn language_of_help_file(name: &str) -> Option<&str> {
    crate::i18n::language_of_file(name.strip_prefix("registry.")?)
}

/// Checks the presentation against the registry and the English labels.
pub(crate) fn check(
    ui: &RegistryUi,
    registry: &[KeyDecl],
    labels: &BTreeMap<String, String>,
) -> Result<(), ManifestError> {
    let e = |m: String| Err(err(FILE, m));
    if ui.format != FORMAT {
        return e(format!("format {}", ui.format));
    }
    let mut groups = BTreeSet::new();
    for g in &ui.groups {
        if !groups.insert(g.id.as_str()) {
            return e(format!("group {} declared twice", g.id));
        }
        if !labels.contains_key(&g.label) {
            return e(format!(
                "group {}: label {} has no English text",
                g.id, g.label
            ));
        }
    }
    let declared: BTreeSet<&str> = registry.iter().map(|k| k.key.as_str()).collect();
    if let Some(k) = ui.keys.keys().find(|k| !declared.contains(k.as_str())) {
        return e(format!("entry {k} names no key of config-registry.yaml"));
    }
    let mut orders = BTreeSet::new();
    for (k, x) in &ui.keys {
        if !groups.contains(x.group.as_str()) {
            return e(format!("key {k}: group {} is not declared", x.group));
        }
        if !orders.insert((x.group.as_str(), x.order)) {
            return e(format!(
                "key {k}: order {} is taken in group {}",
                x.order, x.group
            ));
        }
        for (field, key) in x.texts() {
            if !labels.get(key).is_some_and(|t| !t.trim().is_empty()) {
                return e(format!("key {k}: {field} {key} has no English text"));
            }
        }
        let tenant_sets = registry.iter().find(|d| d.key == *k).is_some_and(|d| {
            d.scopes
                .iter()
                .any(|s| matches!(s, Scope::Tenant | Scope::OrgUnit))
        });
        if x.level == Level::Platform && tenant_sets {
            return e(format!(
                "key {k}: level platform, but a tenant may set it (advanced or simple)"
            ));
        }
        if x.level == Level::Simple && x.sentence.is_none() {
            return e(format!("key {k}: level simple needs a sentence"));
        }
        if x.effect.is_some() && x.sentence.is_none() {
            return e(format!("key {k}: an effect needs a sentence"));
        }
        if let Some(s) = &x.sentence {
            let slots = placeholders(&labels[s]);
            if slots.len() != 1 || !slots.contains(VALUE_SLOT) {
                return e(format!(
                    "key {k}: sentence {s} must have exactly the slot {{{VALUE_SLOT}}}"
                ));
            }
        }
        if let Some(w) = &x.words {
            let t = &labels[w];
            if t.split(',').any(|p| p.trim().is_empty()) {
                return e(format!("key {k}: words {w} has an empty word"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::{Manifest, Sources, tutoring, tutoring_sources};

    /// The shipped core with its presentation file replaced (`edit` gets the shipped text).
    fn load_with(edit: impl Fn(&str) -> String) -> Result<Manifest, String> {
        load_files(|p, t| {
            if p == super::FILE {
                edit(t)
            } else {
                t.to_string()
            }
        })
    }

    /// The shipped core with every file passed through `edit` (path, shipped text).
    fn load_files(edit: impl Fn(&str, &str) -> String) -> Result<Manifest, String> {
        let owned: Vec<(String, String)> = tutoring_sources()
            .files
            .iter()
            .map(|(p, t)| (p.to_string(), edit(p, t)))
            .collect();
        let src = Sources {
            files: owned
                .iter()
                .map(|(p, t)| (p.as_str(), t.as_str()))
                .collect(),
        };
        Manifest::from_sources(&src).map_err(|e| e.to_string())
    }

    #[test]
    fn every_registry_key_has_one_presentation_entry() {
        let m = tutoring();
        let ui = m
            .registry_ui
            .as_ref()
            .expect("the core ships config-registry.ui.yaml");
        assert_eq!(
            ui.missing(&m.registry),
            Vec::<&str>::new(),
            "REGISTRY KEY WITHOUT PRESENTATION: add it to packs/core/config-registry.ui.yaml"
        );
        assert_eq!(ui.keys.len(), m.registry.len(), "one entry per key");
        let k = ui.key("tenant.time_zone").expect("time zone entry");
        assert_eq!(k.group, "organisation");
        assert_eq!(
            m.label_in(&k.help, Some("fr"))
                .map(|s| s.starts_with("Les heures locales")),
            Some(true),
            "help text reads French"
        );
    }

    #[test]
    fn every_registry_text_reads_in_french() {
        let m = tutoring();
        let ui = m.registry_ui.as_ref().expect("presentation");
        let fr = m.translations.get("fr").expect("French labels");
        let missing: Vec<&str> = ui
            .keys
            .values()
            .flat_map(|k| k.texts().map(|(_, t)| t))
            .filter(|t| !fr.contains_key(*t))
            .collect();
        assert_eq!(missing, Vec::<&str>::new(), "REGISTRY TEXT WITHOUT FRENCH");
    }

    #[test]
    fn a_sentence_with_a_second_slot_is_refused() {
        let e = load_files(|p, t| {
            if p.ends_with("i18n/registry.en.yaml") || p.ends_with("i18n/registry.fr.yaml") {
                let (from, to) = if p.ends_with("en.yaml") {
                    (
                        "in the {value} time zone.",
                        "in the {value} time zone {zone}.",
                    )
                } else {
                    ("dans le fuseau {value}.", "dans le fuseau {value} {zone}.")
                };
                assert!(t.contains(from), "fixture text moved");
                t.replacen(from, to, 1)
            } else {
                t.to_string()
            }
        })
        .expect_err("a sentence with two slots loads");
        assert!(
            e.contains(
                "sentence registry.sentence.tenant.time_zone must have exactly the slot {value}"
            ),
            "SENTENCE WITH A SECOND SLOT: {e}"
        );
    }

    #[test]
    fn words_blank_texts_and_unit_keys_are_checked() {
        const EN: &str = "i18n/registry.en.yaml";
        const REGISTRY: &str = "packs/core/config-registry.yaml";
        for (what, edits, want) in [
            (
                "a word list with an empty word",
                vec![(EN, "\"time zone, local time,", "\"time zone, , local time,")],
                "key tenant.time_zone: words registry.words.tenant.time_zone has an empty word",
            ),
            (
                "a blank English text",
                vec![(
                    EN,
                    "registry.words.tenant.time_zone: \"time zone, local time, clock, hour\"",
                    "registry.words.tenant.time_zone: \"   \"",
                )],
                "key tenant.time_zone: words registry.words.tenant.time_zone has no English text",
            ),
            (
                "a key a unit may set at platform level",
                vec![
                    (
                        REGISTRY,
                        "    scopes: [pack, tenant, org_unit]",
                        "    scopes: [pack, org_unit]",
                    ),
                    (
                        super::FILE,
                        "registry.help.calendar.closed_days, level: simple,",
                        "registry.help.calendar.closed_days, level: platform,",
                    ),
                ],
                "key calendar.closed_days: level platform, but a tenant may set it",
            ),
        ] {
            let e = load_files(|p, t| {
                let mut t = t.to_string();
                for (file, from, to) in &edits {
                    if p.ends_with(file) {
                        assert!(t.contains(from), "{what}: fixture text moved ({from})");
                        t = t.replacen(from, to, 1);
                    }
                }
                t
            })
            .expect_err(what);
            assert!(e.contains(want), "{what}: {e}");
        }
    }

    #[test]
    fn a_registry_key_without_an_entry_is_found() {
        let m = load_with(|t| {
            t.lines()
                .filter(|l| !l.trim_start().starts_with("tenant.time_zone:"))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .expect("a key without an entry still loads");
        let ui = m.registry_ui.as_ref().expect("presentation");
        assert_eq!(ui.missing(&m.registry), vec!["tenant.time_zone"]);
    }

    #[test]
    fn an_entry_naming_no_key_is_refused() {
        let e = load_with(|t| {
            format!(
                "{t}\n  tenant.no_such_key: {{ group: organisation, order: 999, risk: low, help: registry.help.tenant.time_zone, level: advanced }}\n"
            )
        })
        .expect_err("an entry for an undeclared key loads");
        assert!(
            e.contains("entry tenant.no_such_key names no key"),
            "ENTRY WITHOUT KEY: {e}"
        );
    }

    #[test]
    fn groups_orders_risks_and_help_texts_are_checked() {
        for (what, from, to, want) in [
            (
                "undeclared group",
                "tenant.time_zone: { group: organisation,",
                "tenant.time_zone: { group: nowhere,",
                "group nowhere is not declared",
            ),
            (
                "order taken twice",
                "tenant.week_starts_on: { group: organisation, order: 20,",
                "tenant.week_starts_on: { group: organisation, order: 10,",
                "order 10 is taken in group organisation",
            ),
            (
                "help without English text",
                "help: registry.help.tenant.time_zone,",
                "help: registry.help.nothing,",
                "help registry.help.nothing has no English text",
            ),
            (
                "unknown risk",
                "tenant.time_zone: { group: organisation, order: 10, risk: high,",
                "tenant.time_zone: { group: organisation, order: 10, risk: extreme,",
                "unknown variant `extreme`",
            ),
            (
                "unknown level",
                "risk: high, help: registry.help.tenant.time_zone, level: simple,",
                "risk: high, help: registry.help.tenant.time_zone, level: expert,",
                "unknown variant `expert`",
            ),
            (
                "a tenant key at platform level",
                "registry.help.edge.read_per_minute, level: advanced }",
                "registry.help.edge.read_per_minute, level: platform }",
                "key edge.read_per_minute: level platform, but a tenant may set it",
            ),
            (
                "a simple key without a sentence",
                "level: simple, sentence: registry.sentence.tenant.time_zone, effect: registry.effect.tenant.time_zone,",
                "level: simple,",
                "key tenant.time_zone: level simple needs a sentence",
            ),
            (
                "an effect without a sentence",
                "level: simple, sentence: registry.sentence.tenant.time_zone,",
                "level: advanced,",
                "key tenant.time_zone: an effect needs a sentence",
            ),
            (
                "a sentence without its slot",
                "sentence: registry.sentence.tenant.time_zone,",
                "sentence: registry.help.tenant.time_zone,",
                "sentence registry.help.tenant.time_zone must have exactly the slot {value}",
            ),
            (
                "words without English text",
                "words: registry.words.tenant.time_zone }",
                "words: registry.words.nothing }",
                "words registry.words.nothing has no English text",
            ),
            (
                "group declared twice",
                "  - { id: sessions, label: registry.group.sessions }",
                "  - { id: organisation, label: registry.group.organisation }",
                "group organisation declared twice",
            ),
        ] {
            let e = load_with(|t| {
                assert!(t.contains(from), "{what}: fixture text moved");
                t.replacen(from, to, 1)
            })
            .expect_err(what);
            assert!(e.contains(want), "{what}: {e}");
        }
    }
}
