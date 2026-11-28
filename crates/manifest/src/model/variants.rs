//! Lifecycle variants (ADR 018, planning step 9): one entity, several lifecycles, chosen by fields fixed at
//! creation through the closed targeting vocabulary (`applies_when`, ADR 011). Never a copy of the entity per mode
//! or type (GD18). Also declared instants: a timestamp field plus a configured offset (`ends_at` plus the overrun
//! grace), readable by derived rules and usable as a derivation instant.
use super::*;

use crate::targets::{Dimension, Entry, Targets, resolve};

/// The variants of a blueprint's lifecycle. Every state is the base lifecycle's (one state list, so lists and
/// metrics span variants), and so are the commands; a variant adds transitions and read-only states, may start
/// elsewhere, and may derive its status by its own rules.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LifecycleVariants {
    /// Dimension -> field: the record field that gives each dimension (`kind: kind`, `mode: delivery_mode`). The
    /// fields are fixed at creation: a plain update or a command that names one is refused (`field.immutable`).
    pub by: BTreeMap<String, String>,
    /// Chosen like any targeted value: the matching entry naming the most dimensions wins. Every combination of
    /// the `by` fields' options must find exactly one (checked at load).
    pub list: Vec<LifecycleVariant>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LifecycleVariant {
    pub applies_when: AppliesWhen,
    /// Initial state (default: the base lifecycle's).
    pub initial: Option<String>,
    /// Added to the base lifecycle's transitions (which hold in every variant).
    #[serde(default)]
    pub transitions: Vec<Transition>,
    /// Added to the base lifecycle's read-only states.
    #[serde(default)]
    pub read_only: Vec<String>,
    /// The variant's derived status (default: the blueprint's `derived`).
    pub derived: Option<Derived>,
}

/// A derived instant: `field` plus (or, with `before`, minus) the minutes of a declared int config key, so the
/// offset is bounded by the key's min and max and a tenant can only lower it. Named like a field in derived rules
/// and timers, and listed in `derived.at` like a timestamp field.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstantDecl {
    pub name: String,
    pub field: String,
    pub offset_key: String,
    #[serde(default)]
    pub before: bool,
}

impl InstantDecl {
    /// Signed offset in minutes for the key's value.
    pub fn minutes(&self, value: i64) -> i64 {
        if self.before { -value } else { value }
    }
}

/// The variant chosen for a record, and the lifecycle it runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Chosen<'a> {
    pub variant: Option<&'a LifecycleVariant>,
    pub lifecycle: Lifecycle,
}

impl Blueprint {
    /// The (dimension, field) pairs that choose the variant (unknown dimensions are refused at load).
    pub fn variant_fields(&self) -> Vec<(Dimension, &str)> {
        self.variants
            .iter()
            .flat_map(|v| v.by.iter())
            .filter_map(|(d, f)| Some((Dimension::parse(d)?, f.as_str())))
            .collect()
    }

    /// Is `field` one of the fields fixed at creation that choose the variant?
    pub fn fixes_variant(&self, field: &str) -> bool {
        self.variant_fields().iter().any(|(_, f)| *f == field)
    }

    /// The targets of a record: each `by` field's value (`value` gives a field's text, `None` when absent).
    pub fn variant_targets<'v>(&self, value: impl Fn(&str) -> Option<&'v str>) -> Targets {
        let mut t = Targets::default();
        for (d, f) in self.variant_fields() {
            if let Some(v) = value(f) {
                t.set(d, v);
            }
        }
        t
    }

    /// The variant for `t` and its lifecycle (base plus variant). No variants: the base lifecycle. `Err` when none
    /// or two equally specific variants match (refused at load for every value the fields allow).
    pub fn variant_for(&self, t: &Targets) -> Result<Option<Chosen<'_>>, String> {
        let Some(base) = &self.lifecycle else {
            return Ok(None);
        };
        let Some(vs) = &self.variants else {
            return Ok(Some(Chosen {
                variant: None,
                lifecycle: base.clone(),
            }));
        };
        let idx: Vec<usize> = (0..vs.list.len()).collect();
        let entries: Vec<Entry<'_, usize>> = vs
            .list
            .iter()
            .zip(&idx)
            .map(|(v, i)| Entry {
                when: &v.applies_when,
                value: i,
            })
            .collect();
        let i = resolve(&entries, t)?
            .ok_or_else(|| format!("{}: no lifecycle variant for these values", self.entity))?;
        let v = &vs.list[*i];
        let mut lc = base.clone();
        if let Some(init) = &v.initial {
            lc.initial = init.clone();
        }
        lc.transitions.extend(v.transitions.iter().cloned());
        lc.read_only.extend(v.read_only.iter().cloned());
        Ok(Some(Chosen {
            variant: Some(v),
            lifecycle: lc,
        }))
    }

    /// The derived status a variant runs (its own, else the blueprint's).
    pub fn derived_of<'a>(&'a self, c: Option<&Chosen<'a>>) -> Option<&'a Derived> {
        c.and_then(|c| c.variant)
            .and_then(|v| v.derived.as_ref())
            .or(self.derived.as_ref())
    }

    /// Every derived status the blueprint declares: its own and each variant's.
    pub fn all_derived(&self) -> impl Iterator<Item = &Derived> {
        self.derived.iter().chain(
            self.variants
                .iter()
                .flat_map(|v| v.list.iter().filter_map(|x| x.derived.as_ref())),
        )
    }
}
