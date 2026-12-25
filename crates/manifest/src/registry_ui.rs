//! How a console shows the config registry (ADR 029 item 7): `packs/core/config-registry.ui.yaml` gives every
//! declared key a group, a help text key, the risk of changing it (`low`, `medium`, `high`) and its order inside the
//! group. Help texts and group labels live in `packs/core/i18n/registry.<lang>.yaml`. The kernel carries it to the
//! settings explain answer and decides one thing on it (ADR 029 amendment of 23 Dec): a tenant publish with a
//! `high`-risk change, or a change to a key with no entry, needs a typed reason; one of `low` and `medium` changes
//! only gets a generated reason.
//!
//! Checked at load: every entry names a declared key, every group is declared once, no two keys of a group share an
//! order, and every help and group label has English text. That every declared key has an entry is held by the test
//! `every_registry_key_has_one_presentation_entry` on the shipped core (`RegistryUi::missing`), not at load: test
//! fixtures declare keys of their own, and a key without an entry is still served (without presentation).
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::{KeyDecl, ManifestError, err};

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
        if !labels.contains_key(&x.help) {
            return e(format!("key {k}: help {} has no English text", x.help));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::{Manifest, Sources, tutoring, tutoring_sources};

    /// The shipped core with its presentation file replaced (`edit` gets the shipped text).
    fn load_with(edit: impl Fn(&str) -> String) -> Result<Manifest, String> {
        let owned: Vec<(String, String)> = tutoring_sources()
            .files
            .iter()
            .map(|(p, t)| {
                let t = if *p == super::FILE {
                    edit(t)
                } else {
                    t.to_string()
                };
                (p.to_string(), t)
            })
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
                "{t}  tenant.no_such_key: {{ group: organisation, order: 999, risk: low, help: registry.help.tenant.time_zone }}\n"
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
                "help: registry.help.tenant.time_zone }",
                "help: registry.help.nothing }",
                "help registry.help.nothing has no English text",
            ),
            (
                "unknown risk",
                "tenant.time_zone: { group: organisation, order: 10, risk: high,",
                "tenant.time_zone: { group: organisation, order: 10, risk: extreme,",
                "unknown variant `extreme`",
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
