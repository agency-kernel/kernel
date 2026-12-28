//! One closed targeting vocabulary for everything a pack varies by context (ADR 011, H10): config values, screens
//! (route variants), UI overlays, message template variants, and automations once flows carry `applies_when`
//! ([`check_slot`] and [`resolve`] are the hook: a new consumer declares its slots and calls both).
//!
//! The dimensions are the kernel's ([`Dimension`]); the values each dimension may take come from the pack's
//! `targets.yaml`, either listed (`values`, each labelled `target.<dimension>.<value>`) or read from a blueprint
//! field's options (`field: <entity>.<field>`, one source with the field). Audience values must be roles the pack's
//! policies name; the kernel's own audiences (how a message reached its Party) are always declared.
//!
//! Precedence (documented in `docs/ui-config.md` §2.8 and `docs/messaging.md`):
//! 1. a higher config level answers before a lower one (tenant, then pack, then platform, then the default);
//!    screens and overlays live at the pack level;
//! 2. within one level, the matching entry naming the most dimensions wins (no condition = 0, the default);
//! 3. two matching entries naming as many dimensions, with different values, are ambiguous. [`check_slot`]
//!    refuses at publish every pair that some context could match with nothing more specific matching it
//!    (`config.ambiguous_target`); [`resolve`] refuses at run time too (fail closed).
use std::collections::{BTreeMap, BTreeSet};

pub use kernel_api::targets::{
    AMBIGUOUS_TARGET, Dimension, TARGET_IN_NAME, TARGET_NOT_ALLOWED, Targets, UNKNOWN_TARGET,
};
use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};

use crate::model::{Json, TemplateDecl, Variant};

/// A condition over the closed vocabulary: every named dimension must hold its value. The audience may list several
/// roles (`audience: [tutor, coordinator]`): all of them must be in the principal's role set. Empty: always holds
/// (the default entry of a slot). An unknown dimension, a list on another dimension and a repeated key are load
/// errors.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(try_from = "serde_yaml_ng::Mapping")]
pub struct AppliesWhen {
    one: BTreeMap<Dimension, String>,
    audience: BTreeSet<String>,
}

impl TryFrom<serde_yaml_ng::Mapping> for AppliesWhen {
    type Error = String;
    // A `Mapping` refuses repeated keys (`{ mode: a, mode: b }`); a map type would keep the last one silently.
    fn try_from(m: serde_yaml_ng::Mapping) -> Result<Self, String> {
        use serde_yaml_ng::Value as Y;
        let mut out = AppliesWhen::default();
        for (k, v) in m {
            let k = k
                .as_str()
                .ok_or("applies_when: a key is not text")?
                .to_string();
            let d = Dimension::parse(&k).ok_or_else(|| {
                let known: Vec<&str> = Dimension::ALL.iter().map(|d| d.as_str()).collect();
                format!(
                    "{UNKNOWN_TARGET}: dimension {k} is not in the vocabulary ({})",
                    known.join(", ")
                )
            })?;
            let values: Vec<String> = match (&v, d) {
                (Y::String(x), _) => vec![x.clone()],
                (Y::Sequence(xs), Dimension::Audience) if !xs.is_empty() => xs
                    .iter()
                    .map(|x| x.as_str().map(str::to_string))
                    .collect::<Option<_>>()
                    .ok_or("applies_when: audience values are text")?,
                _ => {
                    return Err(format!(
                        "applies_when: {k} takes one value (only audience takes a list)"
                    ));
                }
            };
            for x in values {
                if !out.insert(d, x.clone()) {
                    return Err(format!("applies_when: {k} {x} repeated"));
                }
            }
        }
        Ok(out)
    }
}

/// As it is written: one value per dimension, a list for several audience roles.
impl Serialize for AppliesWhen {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        for (d, v) in &self.one {
            m.serialize_entry(d.as_str(), v)?;
        }
        match self.audience.first() {
            Some(a) if self.audience.len() == 1 => {
                m.serialize_entry(Dimension::Audience.as_str(), a)?
            }
            Some(_) => m.serialize_entry(Dimension::Audience.as_str(), &self.audience)?,
            None => {}
        }
        m.end()
    }
}

impl AppliesWhen {
    pub fn new(conds: impl IntoIterator<Item = (Dimension, String)>) -> Self {
        let mut w = AppliesWhen::default();
        for (d, v) in conds {
            w.insert(d, v);
        }
        w
    }
    /// Adds a condition; `false` if it was already there (or the dimension already had a value).
    fn insert(&mut self, d: Dimension, v: String) -> bool {
        match d {
            Dimension::Audience => self.audience.insert(v),
            _ => self.one.insert(d, v).is_none(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.one.is_empty() && self.audience.is_empty()
    }
    /// How specific the condition is: the number of conditions (each listed audience role counts).
    pub fn specificity(&self) -> usize {
        self.one.len() + self.audience.len()
    }
    pub fn conditions(&self) -> impl Iterator<Item = (Dimension, &str)> {
        self.one.iter().map(|(d, v)| (*d, v.as_str())).chain(
            self.audience
                .iter()
                .map(|a| (Dimension::Audience, a.as_str())),
        )
    }
    pub fn get(&self, d: Dimension) -> Option<&str> {
        self.one.get(&d).map(String::as_str)
    }
    /// Every condition holds for `t`.
    pub fn matches(&self, t: &Targets) -> bool {
        self.conditions().all(|(d, v)| t.holds(d, v))
    }
    /// Shown in errors: `{ mode: remote, audience: [coordinator, tutor] }`.
    pub fn describe(&self) -> String {
        let mut parts: Vec<String> = self
            .one
            .iter()
            .map(|(d, v)| format!("{}: {v}", d.as_str()))
            .collect();
        match self.audience.len() {
            0 => {}
            1 => parts.push(format!(
                "audience: {}",
                self.audience.iter().next().unwrap_or(&String::new())
            )),
            _ => parts.push(format!(
                "audience: [{}]",
                self.audience.iter().cloned().collect::<Vec<_>>().join(", ")
            )),
        }
        format!("{{ {} }}", parts.join(", "))
    }
}

/// What the audience means in a slot. Config values and screens are chosen for a principal: the audience is its
/// role set (roles hold together). Message variants are chosen for a delivery: the audience is how the Party was
/// reached (the kernel's `recipient` or `guardian`, which exclude each other). A value of one kind in a slot of the
/// other could never match, so it is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audiences {
    Roles,
    Delivery,
}

/// Where a dimension's values come from (`targets.yaml`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, untagged)]
pub enum DimensionSource {
    /// Listed here; each value is labelled `target.<dimension>.<value>`.
    Values { values: Vec<String> },
    /// The options of a blueprint field (`<entity>.<field>`).
    Field { field: String },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TargetsFile {
    #[allow(dead_code)]
    pub format: String,
    #[serde(default)]
    pub dimensions: BTreeMap<String, DimensionSource>,
}

/// The pack's vocabulary: the values each declared dimension may take. A dimension the pack does not declare has
/// no values, so any condition on it is `config.unknown_target`. Audience values here are roles; the kernel's
/// delivery audiences are [`kernel_audiences`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Vocabulary {
    pub sources: BTreeMap<Dimension, DimensionSource>,
    /// Resolved at load (field options read).
    pub values: BTreeMap<Dimension, BTreeSet<String>>,
}

/// The kernel's audiences: how a message reached its Party. They exclude each other.
pub fn kernel_audiences() -> BTreeSet<String> {
    kernel_api::messaging::Audience::ALL
        .iter()
        .map(|a| a.as_str().to_string())
        .collect()
}

impl Vocabulary {
    pub fn allows(&self, d: Dimension, v: &str) -> bool {
        self.values.get(&d).is_some_and(|s| s.contains(v))
    }

    /// Every value of the condition is declared, audiences of the slot's kind.
    pub fn check(&self, w: &AppliesWhen, kind: Audiences) -> Result<(), String> {
        for (d, v) in w.conditions() {
            let ok = match (d, kind) {
                (Dimension::Audience, Audiences::Delivery) => kernel_audiences().contains(v),
                _ => self.allows(d, v),
            };
            if !ok {
                let what = match (d, kind) {
                    (Dimension::Audience, Audiences::Delivery) => {
                        "is not a delivery audience (recipient, guardian)"
                    }
                    (Dimension::Audience, Audiences::Roles) => {
                        "is not a role declared in targets.yaml"
                    }
                    _ => "is not declared in targets.yaml",
                };
                return Err(format!("{UNKNOWN_TARGET}: {} {v} {what}", d.as_str()));
            }
        }
        if kind == Audiences::Delivery && w.audience.len() > 1 {
            return Err(format!(
                "{UNKNOWN_TARGET}: delivery audiences exclude each other, {} can never hold",
                w.describe()
            ));
        }
        Ok(())
    }

    /// What a caller passes: every value declared, and no audience (the kernel sets it from the principal or the
    /// delivery, never from the caller).
    pub fn check_targets(&self, t: &Targets) -> Result<(), (Dimension, String)> {
        for (d, v) in t.pairs() {
            if d == Dimension::Audience || !self.allows(d, v) {
                return Err((d, v.to_string()));
            }
        }
        Ok(())
    }

    /// H10: the first declared target value a key or id spells out, as whole words (`_` and `.` separate words):
    /// `message.late_remote` names `remote`, `remotely` names nothing. Only declared values are known: a mode
    /// named `presentiel` is caught once the pack declares it.
    pub fn named_in(&self, name: &str) -> Option<(Dimension, String)> {
        let words: Vec<&str> = name.split(['.', '_', '-']).collect();
        let kernel = kernel_audiences();
        let all = self
            .values
            .iter()
            .flat_map(|(d, vals)| vals.iter().map(move |v| (*d, v.clone())))
            .chain(kernel.into_iter().map(|v| (Dimension::Audience, v)));
        for (d, v) in all {
            let vw: Vec<&str> = v.split(['.', '_', '-']).collect();
            if !vw.is_empty() && words.windows(vw.len()).any(|w| w == vw.as_slice()) {
                return Some((d, v));
            }
        }
        None
    }

    /// The smallest context both conditions hold in, if any: single-valued dimensions must agree; audiences add up
    /// (a principal holds several roles), except delivery audiences, which exclude each other.
    fn meet(&self, a: &AppliesWhen, b: &AppliesWhen, kind: Audiences) -> Option<Targets> {
        let mut t = Targets::default();
        for (d, v) in a.conditions().chain(b.conditions()) {
            if let Some(x) = t.one(d)
                && x != v
            {
                return None;
            }
            t.set(d, v);
        }
        if kind == Audiences::Delivery && t.audience.len() > 1 {
            return None;
        }
        Some(t)
    }
}

/// One entry of a slot: a value that applies when its condition holds.
#[derive(Debug, Clone, Copy)]
pub struct Entry<'a, T> {
    pub when: &'a AppliesWhen,
    pub value: &'a T,
}

/// The value of the most specific matching entry; `Ok(None)` if nothing matches. Two matching entries as specific
/// as each other with different values are refused (`Err` with both conditions), never decided by order.
pub fn resolve<'a, T: PartialEq>(
    entries: &[Entry<'a, T>],
    t: &Targets,
) -> Result<Option<&'a T>, String> {
    let matching: Vec<&Entry<'a, T>> = entries.iter().filter(|e| e.when.matches(t)).collect();
    let Some(top) = matching.iter().map(|e| e.when.specificity()).max() else {
        return Ok(None);
    };
    let winners: Vec<&Entry<'a, T>> = matching
        .into_iter()
        .filter(|e| e.when.specificity() == top)
        .collect();
    let first = winners[0];
    if let Some(other) = winners.iter().find(|e| e.value != first.value) {
        return Err(format!(
            "{AMBIGUOUS_TARGET}: {} and {} both apply",
            first.when.describe(),
            other.when.describe()
        ));
    }
    Ok(Some(first.value))
}

/// Publish check of one slot (a config key, a template, a route, an overlay property): every condition is
/// declared, and no context lets two equally specific entries with different values win together. For each such
/// pair the check looks at the smallest context both hold in: an entry naming more dimensions that holds there
/// holds in every larger context too and settles the pair; otherwise the slot is ambiguous.
pub fn check_slot<T: PartialEq>(
    vocab: &Vocabulary,
    kind: Audiences,
    slot: &str,
    entries: &[Entry<'_, T>],
) -> Result<(), String> {
    for e in entries {
        vocab
            .check(e.when, kind)
            .map_err(|m| format!("{slot}: {m}"))?;
    }
    for (i, a) in entries.iter().enumerate() {
        for b in &entries[i + 1..] {
            if a.when.specificity() != b.when.specificity() || a.value == b.value {
                continue;
            }
            let Some(ctx) = vocab.meet(a.when, b.when, kind) else {
                continue;
            };
            let settled = entries
                .iter()
                .any(|c| c.when.specificity() > a.when.specificity() && c.when.matches(&ctx));
            if !settled {
                return Err(format!(
                    "{slot}: {AMBIGUOUS_TARGET}: {} and {} both apply to {}; add an entry naming all of it",
                    a.when.describe(),
                    b.when.describe(),
                    describe_targets(&ctx)
                ));
            }
        }
    }
    Ok(())
}

/// Shown in errors: `{ programme: mentoring, audience: coordinator, audience: manager }`.
pub fn describe_targets(t: &Targets) -> String {
    let parts: Vec<String> = t
        .pairs()
        .into_iter()
        .map(|(d, v)| format!("{}: {v}", d.as_str()))
        .collect();
    format!("{{ {} }}", parts.join(", "))
}

/// A pack value of a declared key that applies when its condition holds. The key must list every dimension the
/// condition names in its registry `targets`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetedValue {
    pub key: String,
    pub applies_when: AppliesWhen,
    pub value: Json,
}

impl TemplateDecl {
    /// The variant for `t`; `Err` if two equally specific variants hold (refused at load, so never in practice).
    pub fn variant(&self, t: &Targets) -> Result<Option<&Variant>, String> {
        let entries: Vec<Entry<'_, String>> = self
            .variants
            .iter()
            .map(|v| Entry {
                when: &v.applies_when,
                value: &v.id,
            })
            .collect();
        let Some(id) = resolve(&entries, t)? else {
            return Ok(None);
        };
        Ok(self.variants.iter().find(|v| &v.id == id))
    }
}

/// The targeting files of one pack while it loads: `targets.yaml` and `ui/` (screens, overlays, pages).
#[derive(Default)]
pub(crate) struct Sources {
    pub targets: Option<TargetsFile>,
    pub ui: crate::ui::Ui,
    pub theme: crate::theme::Theme,
}

impl Sources {
    /// `rest` is the path under the pack folder.
    pub(crate) fn load(
        &mut self,
        rest: &[&str],
        path: &str,
        text: &str,
    ) -> Result<(), crate::ManifestError> {
        use crate::{err, ui, yaml};
        let ui = &mut self.ui;
        match rest {
            ["targets.yaml"] => {
                let tf: TargetsFile = yaml(path, text)?;
                if tf.format != "targets/1" {
                    return Err(err(path, format!("format {}", tf.format)));
                }
                self.targets = Some(tf);
            }
            ["ui", "screens.yaml"] => {
                let sf: ui::ScreensFile = yaml(path, text)?;
                if sf.format != "screens/1" {
                    return Err(err(path, format!("format {}", sf.format)));
                }
                ui.routes = sf.routes;
            }
            ["ui", "overlays.yaml"] => {
                let of: ui::OverlaysFile = yaml(path, text)?;
                if of.format != "ui-overlays/1" {
                    return Err(err(path, format!("format {}", of.format)));
                }
                ui.overlays = of.overlays;
            }
            // The pack's design tokens (ADR 012 point 5): validated by the UI compiler; read here for what an agency
            // changes in them (`theme`).
            ["ui", "theme.yaml"] => self.theme = yaml(path, text)?,
            ["ui", "pages", f] if f.ends_with(".yaml") => {
                let pg: ui::Page = yaml(path, text)?;
                if pg.format != "page/1" {
                    return Err(err(path, format!("format {}", pg.format)));
                }
                if ui.pages.insert(pg.id.clone(), pg).is_some() {
                    return Err(err(path, "page defined twice"));
                }
            }
            _ => return Err(err(path, "unknown file")),
        }
        Ok(())
    }
}
