//! Pack upgrade dry run (row bo-packs-versions): what a candidate version of a pack would do to one tenant's
//! changes, before anyone deploys it. Pure: it reads two manifests and the tenant's stored changes (an export, see
//! [`TenantChanges`]) and writes nothing. The operator route follows once the platform door exists (ADR 029); until
//! then the `pack-upgrade-dry-run` command runs it on an export.
//!
//! What it reports, per finding a declared reason code with its parameters:
//! - **refused**: a value the tenant (or one of its units, or its open draft) stores that the candidate would not
//!   accept: the key is gone, is no longer settable at that level, is now secret (ADR 034: its value lives only in
//!   the secret store), changed type, is out of the new range or allowed values, or names a flow or module set the
//!   candidate refuses. A refused value is not read; the tenant must change it.
//! - **stale**: a screen overlay entry (ADR 030) that names a label, page, node or term the candidate no longer
//!   has. Applying the overlay skips it (ADR 030 decision 7); the admin read lists it.
//! - **overlay refused**: a publish check of the overlay the candidate fails where the current pack passes (a
//!   field became required and the overlay hides it). The live overlay still applies; its next publish is refused.
//! - **default changed**: a key the tenant may set but does not, whose value for a tenant that sets nothing differs
//!   (the pack's own `config.yaml` value, else the declared default; `upgrade.default_changed`), or whose targeted
//!   values (`applies_when`) differ (`upgrade.targeted_changed`): the tenant's behaviour changes without any change
//!   of theirs.
//!
//! - Groups (ADR 011) count as values: a group's value is refused as above, and the group is refused where the
//!   candidate no longer declares one of its condition values or a key it sets no longer takes it.
//!
//! Findings the current pack already has are not repeated: only what the upgrade changes is reported.
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::Reason;
use manifest::{KeyDecl, KeyType, Manifest, Scope};
use serde::Deserialize;
use serde_json::Value as Json;

use crate::config_groups::{Entry, entry, key_refusals, unknown_targets};
use crate::ui_overlays::{OverlayDoc, OverlayLimits};

/// The export's format tag.
pub const FORMAT: &str = "tenant-changes/1";

/// One tenant's stored changes, as an export carries them.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TenantChanges {
    pub format: String,
    /// Tenant values (`config_values`), by key.
    #[serde(default)]
    pub values: BTreeMap<String, Json>,
    /// Values of org units (`org_unit_config_values`): unit id to key to value.
    #[serde(default)]
    pub unit_values: BTreeMap<String, BTreeMap<String, Json>>,
    /// The open settings draft's changes (`null`: the key is removed).
    #[serde(default)]
    pub draft: BTreeMap<String, Option<Json>>,
    /// The tenant's groups (ADR 011, `config_groups` and `config_group_values`), by name.
    #[serde(default)]
    pub groups: BTreeMap<String, GroupExport>,
    /// The live screen overlay document (`screen-overlays/1`), if any.
    #[serde(default)]
    pub overlay: Option<OverlayDoc>,
    /// The grants of the tenant's live policy overlay (ADR 004), if it has one.
    #[serde(default)]
    pub access_grants: Option<Vec<crate::policy_overlay::Grant>>,
    /// The platform's value of `access.role_order`, if it sets one: the roles grants may name where a pack sets none.
    #[serde(default)]
    pub platform_role_order: Option<Vec<String>>,
}

/// One group as an export carries it: its label, its conditions and its values by key.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupExport {
    pub label: String,
    pub when: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub values: BTreeMap<String, Json>,
}

/// What kind of change a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Refused,
    OverlayRefused,
    AccessRefused,
    Stale,
    DefaultChanged,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Refused => "refused",
            Kind::OverlayRefused => "overlay_refused",
            Kind::AccessRefused => "access_refused",
            Kind::Stale => "stale",
            Kind::DefaultChanged => "default_changed",
        }
    }
}

/// One finding: its kind and its reason (code and parameters).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub kind: Kind,
    pub reason: Reason,
}

/// Where a stored value sits.
#[derive(Debug, Clone, Copy)]
enum Level<'a> {
    Tenant,
    Unit(&'a str),
    Draft,
    /// A group's value, stored or in the draft.
    Group(&'a str),
}

impl Level<'_> {
    fn scope(self) -> Scope {
        match self {
            Level::Tenant | Level::Draft | Level::Group(_) => Scope::Tenant,
            Level::Unit(_) => Scope::OrgUnit,
        }
    }

    fn tag(self, r: Reason) -> Reason {
        match self {
            Level::Tenant => r.with("level", "tenant"),
            Level::Unit(u) => r.with("level", "unit").with("unit", u),
            Level::Draft => r.with("level", "unpublished"),
            Level::Group(g) => r.with("level", "group").with("group", g),
        }
    }
}

/// The refusal the pack `m` gives a stored value `v` of `key` at `level`, if any.
fn value_refusal(m: &Manifest, key: &str, v: &Json, level: Level<'_>) -> Option<Reason> {
    let r = |code: &str| Some(level.tag(Reason::new(code).with("key", key)));
    let Some(d) = m.registry.iter().find(|d| d.key == key) else {
        return r("upgrade.key_removed");
    };
    if !d.scopes.contains(&level.scope()) {
        return r("upgrade.not_settable");
    }
    if d.secret {
        return r("upgrade.now_secret");
    }
    if !d.accepts(v) {
        return Some(level.tag(range_refusal(d, v)));
    }
    let deep = match d.ty {
        // A narrower live version is reported here, before the upgrade: a flow it no longer lets a tenant turn off,
        // a timing outside its range (ADR 008 amendment of 22 Dec).
        KeyType::FlowSet => flow_refusal(m, v).or_else(|| {
            (key == crate::automations::tuning::OFF)
                .then(|| {
                    crate::automations::tuning::off_refusal(
                        &crate::automations::tuning::tuning_of(m),
                        v,
                    )
                })
                .flatten()
        }),
        KeyType::FlowTiming => crate::automations::tuning::timing_refusal(
            &crate::automations::tuning::tuning_of(m),
            key,
            v,
        ),
        KeyType::ModuleSet => m
            .resolve_modules(&strings(v), &kernel_api::CAPABILITIES)
            .err()
            .map(crate::modules::refusal),
        KeyType::Palette => crate::theme::palette_refusal(&m.theme, v),
        _ => None,
    };
    deep.map(|x| {
        // A stored timing outside the narrower version's range is its own finding, with the field and the new
        // range, so the console can say what to change before the upgrade.
        if x.code == crate::automations::tuning::OUT_OF_RANGE {
            let p = |n: &str| x.params.get(n).cloned().unwrap_or(Json::Null);
            return level.tag(
                Reason::new("upgrade.timing_out_of_range")
                    .with("key", key)
                    .with("field", p("field"))
                    .with("range", p("range")),
            );
        }
        level.tag(
            Reason::new("upgrade.value_refused")
                .with("key", key)
                .with("cause", x.code.as_str()),
        )
    })
}

/// A value `d` does not accept: out of range when an int, otherwise not of the declared type or allowed values.
fn range_refusal(d: &KeyDecl, v: &Json) -> Reason {
    if d.ty == KeyType::Int && v.is_i64() {
        Reason::new("upgrade.out_of_range")
            .with("key", d.key.as_str())
            .with("min", d.min)
            .with("max", d.max)
    } else {
        Reason::new("upgrade.value_refused")
            .with("key", d.key.as_str())
            .with("cause", "config.bad_value")
    }
}

fn strings(v: &Json) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(String::from))
        .collect()
}

fn flow_refusal(m: &Manifest, v: &Json) -> Option<Reason> {
    let ids: BTreeSet<&str> = m
        .automations
        .automations
        .iter()
        .map(|a| a.id.as_str())
        .collect();
    let always: BTreeSet<&str> = m.always_running().collect();
    strings(v).into_iter().find_map(|id| {
        let code = match id.as_str() {
            x if always.contains(x) => "config.flow_always_runs",
            x if ids.contains(x) => return None,
            _ => "config.unknown_flow",
        };
        Some(Reason::new(code).with("value", id))
    })
}

/// The value a tenant that sets nothing gets from pack `m` for `d`: the pack's own `config.yaml` value, which wins
/// at run time (`base_setting_for`), else the declared default. Targeted values are compared apart ([`targeted`]).
fn base<'a>(m: &'a Manifest, d: &'a KeyDecl) -> &'a Json {
    m.pack_config.get(&d.key).unwrap_or(&d.default)
}

/// The pack's targeted values of `key` (`applies_when`), in declaration order.
fn targeted<'a>(m: &'a Manifest, key: &str) -> Vec<&'a manifest::TargetedValue> {
    m.targeted_config.iter().filter(|x| x.key == key).collect()
}

/// Every stored value with its level.
fn stored(t: &TenantChanges) -> Vec<(Level<'_>, &str, &Json)> {
    let mut out: Vec<(Level<'_>, &str, &Json)> = t
        .values
        .iter()
        .map(|(k, v)| (Level::Tenant, k.as_str(), v))
        .collect();
    for (unit, values) in &t.unit_values {
        out.extend(
            values
                .iter()
                .map(|(k, v)| (Level::Unit(unit), k.as_str(), v)),
        );
    }
    for (k, v) in &t.draft {
        let Some(v) = v else { continue };
        match entry(k) {
            Entry::Key(k) => out.push((Level::Draft, k, v)),
            Entry::Value { group, key } => out.push((Level::Group(group), key, v)),
            Entry::Group(_) => {}
        }
    }
    for (g, x) in &t.groups {
        out.extend(
            x.values
                .iter()
                .map(|(k, v)| (Level::Group(g), k.as_str(), v)),
        );
    }
    out
}

/// A group's conditions: dimension to the values any of which matches.
type Conditions = BTreeMap<String, Vec<String>>;

/// Every group the export holds, its draft applied: name to conditions and the keys it sets.
fn groups(t: &TenantChanges) -> BTreeMap<String, (Conditions, BTreeSet<String>)> {
    let mut out: BTreeMap<_, _> = t
        .groups
        .iter()
        .map(|(g, x)| {
            (
                g.clone(),
                (
                    x.when.clone(),
                    x.values.keys().cloned().collect::<BTreeSet<_>>(),
                ),
            )
        })
        .collect();
    for (k, v) in &t.draft {
        match (entry(k), v) {
            (Entry::Group(g), Some(v)) => {
                let when = v.get("when").cloned().unwrap_or_default();
                let when = serde_json::from_value(when).unwrap_or_default();
                out.entry(g.to_string()).or_insert_with(Default::default).0 = when;
            }
            (Entry::Group(g), None) => {
                out.remove(g);
            }
            (Entry::Value { group, key }, Some(_)) => {
                out.entry(group.to_string())
                    .or_insert_with(Default::default)
                    .1
                    .insert(key.to_string());
            }
            _ => {}
        }
    }
    out
}

/// The refusals the pack `m` gives the tenant's groups: a condition value it no longer declares, a key that no
/// longer takes the group (`config_groups`; values out of range are `value_refusal`'s).
fn group_refusals(m: &Manifest, t: &TenantChanges) -> Vec<Reason> {
    let mut out = vec![];
    for (g, (when, keys)) in groups(t) {
        let tag = |r: Reason| Level::Group(&g).tag(r);
        out.extend(unknown_targets(&m.targets, &when).into_iter().map(tag));
        for k in &keys {
            if let Some(d) = m.registry.iter().find(|d| &d.key == k) {
                out.extend(key_refusals(d, &g, &when).into_iter().map(tag));
            }
        }
    }
    out
}

/// What `candidate`'s own access policies refuse that `current`'s do not ([`crate::policy_overlay::own_check`]): the
/// candidate is checked on the tables and actions its added and changed policies name (all of them for another
/// shape), and reported when it fails there while the live pack passes on the same ones. So a live failure on
/// another table hides nothing, and one the live pack already has on the same tables is not reported again. Once
/// per upgrade, the same for every tenant, so not in [`dry_run`]; slow on a whole set, so never on a thread that
/// serves requests. A candidate the translator cannot read for some role would refuse that table's readers once live
/// (it fails closed); an overlay grant on another table would not show it. Blueprint-only changes (an entity's access
/// map) are not checked here (ADR 004 (a)).
pub fn pack_access(current: &Manifest, candidate: &Manifest) -> Option<Finding> {
    let found = |why: Reason| Finding {
        kind: Kind::AccessRefused,
        reason: Reason::new("upgrade.pack_access_refused").with("cause", why.code.as_str()),
    };
    let new = match crate::policy_overlay::added(&current.policies, &candidate.policies) {
        Ok(new) if new.is_empty() => return None,
        Ok(new) => new,
        Err(why) => return Some(found(why)),
    };
    let only = crate::policy_overlay::touched(&new);
    let why = crate::policy_overlay::own_check(candidate, only.as_ref()).err()?;
    crate::policy_overlay::own_check(current, only.as_ref())
        .is_ok()
        .then(|| found(why))
}

/// What `candidate` would change for the tenant whose changes are `t`, compared with `current`. Refused when the
/// export is not one (its format, or its overlay's); an overlay of the wrong shape is refused when it is read.
pub fn dry_run(
    current: &Manifest,
    candidate: &Manifest,
    t: &TenantChanges,
) -> Result<Vec<Finding>, Reason> {
    if t.format != FORMAT {
        return Err(Reason::new("upgrade.not_an_export").with("format", t.format.as_str()));
    }
    let mut out = vec![];
    for (level, key, v) in stored(t) {
        if let Some(r) = value_refusal(candidate, key, v, level)
            && value_refusal(current, key, v, level).is_none()
        {
            out.push(Finding {
                kind: Kind::Refused,
                reason: r,
            });
        }
    }
    let had = group_refusals(current, t);
    for r in group_refusals(candidate, t) {
        if !had.contains(&r) {
            out.push(Finding {
                kind: Kind::Refused,
                reason: r,
            });
        }
    }
    for d in &current.registry {
        let settable = d.scopes.contains(&Scope::Tenant);
        if !settable || t.values.contains_key(&d.key) {
            continue;
        }
        let Some(n) = candidate.registry.iter().find(|n| n.key == d.key) else {
            continue;
        };
        let (from, to) = (base(current, d), base(candidate, n));
        if from != to {
            out.push(Finding {
                kind: Kind::DefaultChanged,
                reason: Reason::new("upgrade.default_changed")
                    .with("key", d.key.as_str())
                    .with("from", from.clone())
                    .with("to", to.clone()),
            });
        }
        if targeted(current, &d.key) != targeted(candidate, &d.key) {
            out.push(Finding {
                kind: Kind::DefaultChanged,
                reason: Reason::new("upgrade.targeted_changed").with("key", d.key.as_str()),
            });
        }
    }
    // A policy overlay the candidate refuses: reported before the upgrade goes live, naming the grant (ADR 004 (a)).
    // The candidate first: the current pack is checked only when the candidate refuses (a grant that already failed
    // is not the upgrade's doing), each check a translation of the tables the grants name.
    if let Some(g) = &t.access_grants
        && let Err(reason) =
            crate::policy_overlay::check_on(candidate, t.platform_role_order.as_deref(), g)
        && crate::policy_overlay::check_on(current, t.platform_role_order.as_deref(), g).is_ok()
    {
        out.push(Finding {
            kind: Kind::AccessRefused,
            reason,
        });
    }
    if let Some(doc) = &t.overlay {
        if doc.format != crate::ui_overlays::FORMAT {
            return Err(Reason::new("upgrade.not_an_export").with("overlay", doc.format.as_str()));
        }
        let before: BTreeSet<String> = doc.stale(current).into_iter().collect();
        for path in doc.stale(candidate) {
            if !before.contains(&path) {
                out.push(Finding {
                    kind: Kind::Stale,
                    reason: Reason::new("upgrade.overlay_stale").with("path", path),
                });
            }
        }
        let lim = OverlayLimits::declared();
        let passed: Vec<Reason> = doc.check(current, lim);
        for r in doc.check(candidate, lim) {
            if r.code != "ui.overlay.unknown_id"
                && r.code != "ui.overlay.unknown_label"
                && r.code != "ui.overlay.unknown_term"
                && !passed.contains(&r)
            {
                out.push(Finding {
                    kind: Kind::OverlayRefused,
                    reason: Reason::new("upgrade.overlay_refused")
                        .with("cause", r.code.as_str())
                        .with(
                            "params",
                            serde_json::Value::Object(r.params.into_iter().collect()),
                        ),
                });
            }
        }
    }
    out.sort_by_key(|f| f.kind);
    Ok(out)
}
