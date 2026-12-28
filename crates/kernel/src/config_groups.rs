//! Groups (ADR 011, amendment of 26 Dec, row k-config-groups): an agency's own targeted values. A group is a name, a
//! label and conditions on `mode`, `programme`, `audience` and the tenant's own org units; it is never a list of
//! people. It sets values for the keys whose registry `targets:` list every dimension it conditions on.
//!
//! Groups travel with the tenant's other values: a draft's `changes` holds `group:<name>` (the group, or `null` to
//! remove it with its values) and `group:<name>:<key>` (its value of a key, or `null`). Publish and restore check
//! them all at once ([`Kernel::group_refusals`]) and write them in the same version ([`Kernel::apply_groups`]); the
//! version's snapshot holds them under the same names, so history and restore need nothing more.
//! A read takes the value of the groups that hold in its context ([`Kernel::group_values`]); two groups that can
//! both apply and disagree are refused at publish and fail closed at read (`config.ambiguous_group`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use kernel_api::targets::{Dimension, Targets};
use kernel_api::{ConfigKey, Dir, ListQuery, Op, Reason, Record, RequestCtx, TenantId, Value};
use manifest::KeyDecl;
use manifest::targets::Vocabulary;
use serde::{Deserialize, Serialize};
use serde_json::Value as J;
use uuid::Uuid;

use crate::access::Residual;
use crate::db::Param;
use crate::db::tx::TenantTx;
use crate::org_scope::fixed;
use crate::platform::audit::{Change as Audited, Why};
use crate::{Kernel, KernelError, Session, db, query};

/// The draft and snapshot names of groups and their values.
pub(crate) const PREFIX: &str = "group:";
const GROUPS: &str = "config_groups";
const VALUES: &str = "config_group_values";
/// The dimensions a group may condition on (ADR 011: `period` and `kind` are not yet).
const DIMENSIONS: [Dimension; 4] = [
    Dimension::Mode,
    Dimension::Programme,
    Dimension::Audience,
    Dimension::OrgUnit,
];
const NAME_MAX: ConfigKey = ConfigKey("config.group_name_max_length");
const GROUPS_MAX: ConfigKey = ConfigKey("config.groups_max");
const GROUP_VALUES_MAX: ConfigKey = ConfigKey("config.group_values_max");
const UNITS_MAX: ConfigKey = ConfigKey("config.group_units_max");
/// Which of the ids are units of the tenant's own tree, in one query, whether or not another tenant has them.
const UNITS_IN_TREE: &str = "SELECT descendant FROM org_closure \
     WHERE tenant_id = $1 AND ancestor = descendant AND descendant = ANY($2)";

/// A key's value in every group, with the group's conditions.
const VALUES_OF_KEY: &str = "SELECT v.group_name, v.value, g.conditions \
     FROM config_group_values v, config_groups g \
     WHERE v.tenant_id = $1 AND g.tenant_id = $1 AND g.name = v.group_name AND v.key = $2 ORDER BY v.group_name";
/// A unit and every unit above it.
const UNITS_ABOVE: &str =
    "SELECT ancestor FROM org_closure WHERE tenant_id = $1 AND descendant = $2";
/// Of the ids, each pair where the first is the second or contains it.
const NESTED: &str = "SELECT ancestor, descendant FROM org_closure \
     WHERE tenant_id = $1 AND ancestor = ANY($2) AND descendant = ANY($2)";

/// Fixed statements of this module (lint test).
pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![UNITS_IN_TREE, VALUES_OF_KEY, UNITS_ABOVE, NESTED]
}

type Conditions = BTreeMap<String, Vec<String>>;

/// Whether a group conditioned on `when` holds for `t`, whose unit is in `units` (it and the units above it): each
/// condition matches, `audience` when every listed role is held, `org_unit` when the unit is one of them or under one.
fn holds(when: &Conditions, t: &Targets, units: &BTreeSet<Uuid>) -> bool {
    when.iter()
        .all(|(dim, values)| match Dimension::parse(dim) {
            Some(Dimension::Audience) => values.iter().all(|v| t.audience.contains(v)),
            Some(Dimension::OrgUnit) => values
                .iter()
                .any(|v| Uuid::parse_str(v).is_ok_and(|u| units.contains(&u))),
            Some(d @ (Dimension::Mode | Dimension::Programme)) => {
                t.one(d).is_some_and(|x| values.iter().any(|v| v == x))
            }
            _ => false,
        })
}

/// Whether one context can match both groups: on each dimension both condition on, a value in both lists, their
/// sites meeting (`sites_meet`: one unit is, or is inside, the other), or always for `audience` (one person can hold
/// every role of both). A dimension only one of them conditions on does not separate them.
fn overlap(a: &Conditions, b: &Conditions, sites_meet: bool) -> bool {
    a.iter().all(|(dim, av)| {
        let Some(bv) = b.get(dim) else {
            return true;
        };
        match Dimension::parse(dim) {
            Some(Dimension::Audience) => true,
            Some(Dimension::OrgUnit) => sites_meet,
            _ => av.iter().any(|x| bv.contains(x)),
        }
    })
}

/// A pair of group names, the smaller first.
fn pair<'a>(a: &'a str, b: &'a str) -> (&'a str, &'a str) {
    if a < b { (a, b) } else { (b, a) }
}

/// The pairs of groups whose sites meet: a unit of one is, or is inside, a unit of the other (`nested`, which holds
/// each unit with itself too). Built once for every key, so a publish compares no list of units per pair of groups
/// (rev8 #212: 200 groups of 200 units took two minutes). The work is bounded by pairs of groups, not by pairs of
/// nested units times the groups at each (rev5 #219: 200 groups naming the same 200 sites in a chain took 97 s):
/// each group's reach (its units and every unit nested with one of them) is built once, shared by groups that name
/// the same units, and a pair stops at its first unit in reach.
fn sites_meet<'a>(g: &'a Groups, nested: &BTreeSet<(Uuid, Uuid)>) -> BTreeSet<(&'a str, &'a str)> {
    let mut near: HashMap<Uuid, HashSet<Uuid>> = HashMap::new();
    for (x, y) in nested {
        near.entry(*x).or_default().insert(*y);
        near.entry(*y).or_default().insert(*x);
    }
    let named: Vec<(&str, BTreeSet<Uuid>)> = g
        .defs
        .iter()
        .map(|(name, d)| {
            let units = d
                .when
                .get(Dimension::OrgUnit.as_str())
                .into_iter()
                .flatten();
            (
                name.as_str(),
                units.filter_map(|u| Uuid::parse_str(u).ok()).collect(),
            )
        })
        .filter(|(_, units): &(&str, BTreeSet<Uuid>)| !units.is_empty())
        .collect();
    let mut reaches: HashMap<&BTreeSet<Uuid>, HashSet<Uuid>> = HashMap::new();
    let mut out = BTreeSet::new();
    for (i, (a, ua)) in named.iter().enumerate() {
        let reach = reaches.entry(ua).or_insert_with(|| {
            ua.iter()
                .flat_map(|u| near.get(u).into_iter().flatten())
                .copied()
                .collect()
        });
        for (b, ub) in &named[i + 1..] {
            if ub.iter().any(|u| reach.contains(u)) {
                out.insert(pair(a, b));
            }
        }
    }
    out
}

fn ambiguous<'a>(key: &str, groups: impl IntoIterator<Item = &'a str>) -> Reason {
    let groups: Vec<&str> = groups.into_iter().collect();
    Reason::new("config.ambiguous_group")
        .with("key", key)
        .with("groups", groups)
}

/// For each key, a pair of groups that can both apply and give it different values, whichever is more specific: one
/// pair per key, so a tenant with many such groups gets an answer it can read, and the next save shows the next. A
/// safety key (`safety`) has none: its read takes the strictest value, whatever the order.
fn ambiguities(
    g: &Groups,
    nested: &BTreeSet<(Uuid, Uuid)>,
    safety: impl Fn(&str) -> bool,
) -> Vec<Reason> {
    let mut by_key: BTreeMap<&str, Vec<(&str, &Conditions, &J)>> = BTreeMap::new();
    for ((group, key), v) in &g.values {
        if safety(key) {
            continue;
        }
        if let Some(d) = g.defs.get(group) {
            by_key.entry(key).or_default().push((group, &d.when, v));
        }
    }
    let meet = sites_meet(g, nested);
    let mut out = vec![];
    'keys: for (key, set) in by_key {
        for (i, (ga, wa, va)) in set.iter().enumerate() {
            for (gb, wb, vb) in &set[i + 1..] {
                if va != vb && overlap(wa, wb, meet.contains(&pair(ga, gb))) {
                    out.push(ambiguous(key, [*ga, *gb]));
                    continue 'keys;
                }
            }
        }
    }
    out
}

/// What one name of a draft's changes is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Entry<'a> {
    /// A key's tenant value.
    Key(&'a str),
    /// A group.
    Group(&'a str),
    /// A group's value of a key.
    Value { group: &'a str, key: &'a str },
}

pub(crate) fn entry(name: &str) -> Entry<'_> {
    match name.strip_prefix(PREFIX) {
        None => Entry::Key(name),
        Some(rest) => match rest.split_once(':') {
            None => Entry::Group(rest),
            Some((group, key)) => Entry::Value { group, key },
        },
    }
}

/// A group as a draft or a snapshot holds it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GroupDef {
    pub label: String,
    /// Dimension name to the values any of which matches (`audience`: every listed role held).
    pub when: BTreeMap<String, Vec<String>>,
}

/// The groups as the settings answers show them: the groups and their values, per key the pair of groups that can
/// both apply and give it different values in today's tree (a unit moved since the publish), and the groups that
/// name a unit the tree no longer has (they hold nowhere).
pub(crate) struct GroupReport {
    pub groups: Groups,
    pub ambiguous: BTreeMap<String, Vec<String>>,
    pub gone: BTreeSet<String>,
}

impl GroupReport {
    /// The groups of `key` that name a unit the tree no longer has.
    pub(crate) fn units_gone_of(&self, key: &str) -> Vec<String> {
        self.groups
            .values
            .keys()
            .filter(|(g, k)| k == key && self.gone.contains(g))
            .map(|(g, _)| g.clone())
            .collect()
    }

    /// Each group's value of `key`: `{ group, label, when, value }`, by group name.
    pub(crate) fn values_of(&self, key: &str) -> Vec<J> {
        self.groups
            .values
            .iter()
            .filter(|((_, k), _)| k == key)
            .filter_map(|((g, _), v)| {
                let d = self.groups.defs.get(g)?;
                Some(
                    serde_json::json!({ "group": g, "label": d.label, "when": d.when, "value": v }),
                )
            })
            .collect()
    }
}

/// A tenant's groups and their values.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Groups {
    pub defs: BTreeMap<String, GroupDef>,
    pub values: BTreeMap<(String, String), J>,
}

impl Groups {
    /// Under the names a draft and a snapshot use.
    pub(crate) fn overlay(&self) -> BTreeMap<String, J> {
        let defs = self.defs.iter().map(|(n, d)| {
            (
                format!("{PREFIX}{n}"),
                serde_json::to_value(d).unwrap_or(J::Null),
            )
        });
        let values = self
            .values
            .iter()
            .map(|((g, k), v)| (format!("{PREFIX}{g}:{k}"), v.clone()));
        defs.chain(values).collect()
    }

    /// With `changes` applied; a group removed takes its values. A definition that does not parse is left out
    /// (refused by [`Kernel::group_refusals`]).
    fn after(&self, changes: &BTreeMap<String, Option<J>>) -> Self {
        let mut out = self.clone();
        for (name, v) in changes {
            match (entry(name), v) {
                (Entry::Group(g), Some(v)) => match serde_json::from_value::<GroupDef>(v.clone()) {
                    Ok(d) => {
                        out.defs.insert(g.to_string(), d);
                    }
                    Err(_) => {
                        out.defs.remove(g);
                    }
                },
                (Entry::Group(g), None) => {
                    out.defs.remove(g);
                    out.values.retain(|(vg, _), _| vg != g);
                }
                (Entry::Value { group, key }, Some(v)) => {
                    out.values
                        .insert((group.to_string(), key.to_string()), v.clone());
                }
                (Entry::Value { group, key }, None) => {
                    out.values.remove(&(group.to_string(), key.to_string()));
                }
                (Entry::Key(_), _) => {}
            }
        }
        out
    }
}

/// The condition values `targets` does not declare. Units are the tenant's own tree, checked against the store;
/// a dimension groups do not take is `config.bad_group`.
pub(crate) fn unknown_targets(
    targets: &Vocabulary,
    when: &BTreeMap<String, Vec<String>>,
) -> Vec<Reason> {
    let mut out = vec![];
    for (dim, values) in when {
        let Some(dim) = Dimension::parse(dim).filter(|x| DIMENSIONS.contains(x)) else {
            continue;
        };
        if dim == Dimension::OrgUnit {
            continue;
        }
        for value in values.iter().filter(|v| !targets.allows(dim, v)) {
            out.push(
                Reason::new("config.unknown_target")
                    .with("dimension", dim.as_str())
                    .with("value", value.as_str()),
            );
        }
    }
    out
}

/// Why `decl` takes no value from group `group` conditioned on `when`: a dimension its registry `targets:` does not
/// list, or a key a draft cannot set for a group (a `member_of` key, whose list is the tenant's, and a `confirm` key,
/// which only the settings document confirms).
pub(crate) fn key_refusals(
    decl: &KeyDecl,
    group: &str,
    when: &BTreeMap<String, Vec<String>>,
) -> Vec<Reason> {
    if decl.member_of.is_some() || decl.confirm {
        return vec![
            Reason::new("config.group_value_not_allowed")
                .with("key", decl.key.as_str())
                .with("group", group),
        ];
    }
    when.keys()
        .filter(|dim| !decl.targets.iter().any(|t| t == *dim))
        .map(|dim| {
            Reason::new("config.group_not_allowed")
                .with("key", decl.key.as_str())
                .with("group", group)
                .with("dimension", dim.as_str())
        })
        .collect()
}

/// What the audit shows of a row: a group's label and conditions, or a group value.
fn shown(table: &str, r: &Record) -> Option<J> {
    match (table, r.get("label"), r.get("conditions"), r.get("value")) {
        (GROUPS, Some(Value::Text(l)), Some(Value::Json(w)), _) => {
            Some(serde_json::json!({ "label": l, "when": w }))
        }
        (VALUES, _, _, Some(Value::Json(v))) => Some(v.clone()),
        _ => None,
    }
}

fn bad_group(group: &str) -> Reason {
    Reason::new("config.bad_group").with("group", group)
}

fn good_name(n: &str, max: usize) -> bool {
    let mut c = n.chars();
    c.next().is_some_and(|x| x.is_ascii_lowercase())
        && n.len() <= max
        && c.all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '_')
}

impl Kernel {
    /// Every row of `table`, read in pages of one list read, by id. The limits on groups and their values bound the
    /// total, not the page size.
    async fn group_rows(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        table: &str,
    ) -> Result<Vec<Record>, KernelError> {
        let t = self.internal(table)?;
        let page = self.limits.list.max;
        let mut out: Vec<Record> = vec![];
        loop {
            let mut q = ListQuery::default().order("id", Dir::Asc).limit(page);
            if let Some(Value::Uuid(last)) = out.last().and_then(|r| r.get("id")) {
                q = q.filter("id", Op::Gt, Value::Uuid(*last));
            }
            let rows = tx
                .query(&query::select_list(
                    t,
                    tenant,
                    &q,
                    &Residual::Always,
                    self.limits.list,
                )?)
                .await?;
            for r in &rows {
                out.push(db::decode(t, r)?);
            }
            if rows.len() < page as usize {
                return Ok(out);
            }
        }
    }

    /// The values of `ids` that are not units of the tenant's own tree (an id that does not parse is not one).
    async fn units_not_in_tree(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        ids: &[String],
    ) -> Result<Vec<String>, KernelError> {
        let parsed: Vec<Uuid> = ids.iter().filter_map(|v| Uuid::parse_str(v).ok()).collect();
        let found: BTreeSet<Uuid> = tx
            .query(&fixed(
                tenant,
                UNITS_IN_TREE,
                vec![Param::UuidArray(parsed)],
            ))
            .await?
            .iter()
            .map(|row| row.get::<_, Uuid>(0))
            .collect();
        Ok(ids
            .iter()
            .filter(|v| Uuid::parse_str(v).map_or(true, |u| !found.contains(&u)))
            .cloned()
            .collect())
    }

    /// What the settings answers show of the groups, in today's tree (ADR 011, 26 Dec, "What a read shows").
    pub(crate) async fn group_report(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
    ) -> Result<GroupReport, KernelError> {
        let groups = self.stored_groups(tx, tenant).await?;
        let nested = self.nested(tx, tenant, &groups).await?;
        let safety = |k: &str| self.decl(k).is_ok_and(|(_, d)| d.safety.is_some());
        let mut ambiguous = BTreeMap::new();
        for r in ambiguities(&groups, &nested, safety) {
            if let (Some(J::String(key)), Some(pair)) =
                (r.params.get("key"), r.params.get("groups"))
            {
                let pair: Vec<String> = serde_json::from_value(pair.clone()).unwrap_or_default();
                ambiguous.insert(key.clone(), pair);
            }
        }
        let units: Vec<String> = groups
            .defs
            .values()
            .filter_map(|d| d.when.get(Dimension::OrgUnit.as_str()))
            .flatten()
            .cloned()
            .collect();
        let missing: BTreeSet<String> = self
            .units_not_in_tree(tx, tenant, &units)
            .await?
            .into_iter()
            .collect();
        let gone = groups
            .defs
            .iter()
            .filter(|(_, d)| {
                d.when
                    .get(Dimension::OrgUnit.as_str())
                    .is_some_and(|us| us.iter().any(|u| missing.contains(u)))
            })
            .map(|(n, _)| n.clone())
            .collect();
        Ok(GroupReport {
            groups,
            ambiguous,
            gone,
        })
    }

    /// The tenant's groups and values as this transaction sees them.
    pub(crate) async fn stored_groups(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
    ) -> Result<Groups, KernelError> {
        let mut out = Groups::default();
        for r in self.group_rows(tx, tenant, GROUPS).await? {
            if let (Some(Value::Text(n)), Some(Value::Text(label)), Some(Value::Json(c))) =
                (r.get("name"), r.get("label"), r.get("conditions"))
            {
                let when = serde_json::from_value(c.clone())
                    .map_err(|e| KernelError::Db(format!("{GROUPS}: {e}")))?;
                out.defs.insert(
                    n.clone(),
                    GroupDef {
                        label: label.clone(),
                        when,
                    },
                );
            }
        }
        for r in self.group_rows(tx, tenant, VALUES).await? {
            if let (Some(Value::Text(g)), Some(Value::Text(k)), Some(Value::Json(v))) =
                (r.get("group_name"), r.get("key"), r.get("value"))
            {
                out.values.insert((g.clone(), k.clone()), v.clone());
            }
        }
        Ok(out)
    }

    /// The group level of `key` for `t`: the value of the groups that hold, if any. A unit the tenant's tree does
    /// not have is refused; groups that hold and disagree (a unit moved since the publish that checked them) fail
    /// closed with `config.ambiguous_group`, never decided by order or specificity. A `safety` key gets every value
    /// that holds: its read takes the strictest.
    /// A key's value in every group of the tenant, whatever its conditions (a safety read without a record).
    pub(crate) async fn every_group_value(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        key: &str,
    ) -> Result<Vec<J>, KernelError> {
        let rows = tx
            .query(&fixed(tenant, VALUES_OF_KEY, vec![Param::Text(key.into())]))
            .await?;
        Ok(rows.iter().map(|row| row.get(1)).collect())
    }

    pub(crate) async fn group_values(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        key: &str,
        t: &Targets,
        safety: bool,
    ) -> Result<Vec<(String, J)>, KernelError> {
        let mut units = BTreeSet::new();
        if let Some(u) = &t.org_unit {
            let unknown = || {
                KernelError::Invalid(
                    Reason::new("config.unknown_org_unit").with("unit", u.as_str()),
                )
            };
            let id = Uuid::parse_str(u).map_err(|_| unknown())?;
            let rows = tx
                .query(&fixed(tenant, UNITS_ABOVE, vec![Param::Uuid(id)]))
                .await?;
            units.extend(rows.iter().map(|row| row.get::<_, Uuid>(0)));
            if units.is_empty() {
                return Err(unknown());
            }
        }
        let rows = tx
            .query(&fixed(tenant, VALUES_OF_KEY, vec![Param::Text(key.into())]))
            .await?;
        let mut held: Vec<(String, J)> = vec![];
        for row in &rows {
            let when: Conditions = serde_json::from_value(row.get(2))
                .map_err(|e| KernelError::Db(format!("{GROUPS}: {e}")))?;
            if holds(&when, t, &units) {
                held.push((row.get(0), row.get(1)));
            }
        }
        let Some((_, first)) = held.first() else {
            return Ok(vec![]);
        };
        if !safety && held.iter().any(|(_, v)| v != first) {
            let names = held.iter().map(|(g, _)| g.as_str());
            return Err(KernelError::Invalid(ambiguous(key, names)));
        }
        Ok(held)
    }

    /// Of the units the groups name, each pair where the first is the second or contains it, in today's tree.
    async fn nested(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        g: &Groups,
    ) -> Result<BTreeSet<(Uuid, Uuid)>, KernelError> {
        let ids: BTreeSet<Uuid> = g
            .defs
            .values()
            .filter_map(|d| d.when.get(Dimension::OrgUnit.as_str()))
            .flatten()
            .filter_map(|v| Uuid::parse_str(v).ok())
            .collect();
        if ids.is_empty() {
            return Ok(BTreeSet::new());
        }
        let rows = tx
            .query(&fixed(
                tenant,
                NESTED,
                vec![Param::UuidArray(ids.into_iter().collect())],
            ))
            .await?;
        Ok(rows.iter().map(|row| (row.get(0), row.get(1))).collect())
    }

    /// Every refusal of the groups `changes` leaves, at once: a definition that does not parse or names an unknown
    /// dimension, value or unit, a name that spells a target value, a value for no group, out of its key's bounds or
    /// for a key that does not take the group's dimensions, more groups or values than the limits, and two groups
    /// that can both apply and disagree. That last one is checked at every publish, against the tree as it is then.
    pub(crate) async fn group_refusals(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        changes: &BTreeMap<String, Option<J>>,
    ) -> Result<(), KernelError> {
        let groups_changed = changes.keys().any(|k| !matches!(entry(k), Entry::Key(_)));
        let Some(cfg) = self.config.as_ref() else {
            return match groups_changed {
                true => Err(KernelError::Config("no manifest: settings are off".into())),
                false => Ok(()),
            };
        };
        let after = self.stored_groups(tx, tenant).await?.after(changes);
        if !groups_changed && after.defs.len() < 2 {
            return Ok(());
        }
        let name_max = self.setting_in_str(tx, tenant, NAME_MAX.0).await?;
        let name_max = name_max.as_u64().unwrap_or(0) as usize;
        let units_max = self.setting_in_str(tx, tenant, UNITS_MAX.0).await?;
        let units_max = units_max.as_u64().unwrap_or(0) as usize;
        let mut refusals = vec![];
        for (name, v) in changes {
            let (Entry::Group(g), Some(v)) = (entry(name), v) else {
                continue;
            };
            let Ok(d) = serde_json::from_value::<GroupDef>(v.clone()) else {
                refusals.push(bad_group(g));
                continue;
            };
            let label = d.label.trim().chars().count();
            if !good_name(g, name_max)
                || label == 0
                || label > name_max
                || d.label.chars().any(char::is_control)
                || d.when.is_empty()
            {
                refusals.push(bad_group(g));
                continue;
            }
            if cfg.targets.named_in(g).is_some() {
                refusals.push(Reason::new("config.target_in_name").with("name", g));
            }
            for (dim, values) in &d.when {
                // A unit written in upper and lower case is one unit.
                let distinct: BTreeSet<String> = values
                    .iter()
                    .map(|v| Uuid::parse_str(v).map_or_else(|_| v.clone(), |u| u.to_string()))
                    .collect();
                let Some(dim) = Dimension::parse(dim).filter(|x| DIMENSIONS.contains(x)) else {
                    refusals.push(bad_group(g));
                    continue;
                };
                // Each value once; the units, a list an agency writes, also bounded.
                let units = dim == Dimension::OrgUnit;
                if values.is_empty()
                    || distinct.len() < values.len()
                    || (units && values.len() > units_max)
                {
                    refusals.push(bad_group(g));
                    continue;
                }
                if units {
                    let unknown = self.units_not_in_tree(tx, tenant, values).await?;
                    refusals.extend(
                        unknown.into_iter().map(|u| {
                            Reason::new("config.unknown_org_unit").with("unit", u.as_str())
                        }),
                    );
                }
            }
            refusals.extend(unknown_targets(&cfg.targets, &d.when));
        }
        // Values: the ones changed, and every value of a group whose conditions changed.
        let changed_group = |g: &str| changes.contains_key(&format!("{PREFIX}{g}"));
        for ((g, k), v) in &after.values {
            if !changes.contains_key(&format!("{PREFIX}{g}:{k}")) && !changed_group(g) {
                continue;
            }
            let Some(d) = after.defs.get(g) else {
                refusals.push(Reason::new("config.unknown_group").with("group", g.as_str()));
                continue;
            };
            if let Some(r) = self.tenant_value_refusal(k, v)? {
                refusals.push(r);
                continue;
            }
            let (_, decl) = self.decl(k)?;
            refusals.extend(key_refusals(decl, g, &d.when));
        }
        let max = |key: ConfigKey| async move {
            let v = self.setting_in_str(tx, tenant, key.0).await?;
            Ok::<usize, KernelError>(v.as_u64().unwrap_or(0) as usize)
        };
        let groups_max = max(GROUPS_MAX).await?;
        if groups_changed && after.defs.len() > groups_max {
            refusals.push(Reason::new("config.too_many_groups").with("max", groups_max as i64));
        }
        let values_max = max(GROUP_VALUES_MAX).await?;
        for g in after.defs.keys().filter(|_| groups_changed) {
            if after.values.keys().filter(|(vg, _)| vg == g).count() > values_max {
                refusals.push(
                    Reason::new("config.too_many_group_values")
                        .with("group", g.as_str())
                        .with("max", values_max as i64),
                );
            }
        }
        let nested = self.nested(tx, tenant, &after).await?;
        let safety = |k: &str| self.decl(k).is_ok_and(|(_, d)| d.safety.is_some());
        refusals.extend(ambiguities(&after, &nested, safety));
        match Reason::gather(refusals) {
            Some(r) => Err(KernelError::Invalid(r)),
            None => Ok(()),
        }
    }

    /// The row of `table` matching `by`, as `(id, what the audit shows of it)`.
    async fn group_row(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        table: &str,
        by: &[(&str, &str)],
    ) -> Result<Option<(Uuid, J)>, KernelError> {
        let t = self.internal(table)?;
        let mut q = ListQuery::default().limit(1);
        for (c, v) in by {
            q = q.filter(c, Op::Eq, Value::Text(v.to_string()));
        }
        let rows =
            s.tx.query(&query::select_list(
                t,
                ctx.tenant,
                &q,
                &Residual::Always,
                self.limits.list,
            )?)
            .await?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let r = db::decode(t, row)?;
        match (r.get("id"), shown(table, &r)) {
            (Some(Value::Uuid(id)), Some(v)) => Ok(Some((*id, v))),
            _ => Err(KernelError::Db(table.into())),
        }
    }

    /// Writes one row of `table` (`None`: removes it) with an audit entry; a row left as it is writes nothing.
    #[allow(clippy::too_many_arguments)]
    async fn put_group_row(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        table: &str,
        by: &[(&str, &str)],
        set: Option<Record>,
        action: &str,
        why: &Why,
    ) -> Result<(), KernelError> {
        let t = self.internal(table)?;
        let old = self.group_row(s, ctx, table, by).await?;
        let to = set.as_ref().and_then(|r| shown(table, r));
        match (&old, set) {
            (None, None) => return Ok(()),
            (Some((_, o)), Some(_)) if Some(o) == to.as_ref() => return Ok(()),
            (Some((id, _)), None) => {
                s.tx.query(&query::delete_by_id(t, ctx.tenant, *id)?)
                    .await?;
            }
            (Some((id, _)), Some(set)) => {
                s.tx.query(&query::update(t, ctx.tenant, *id, &set, &Residual::Always)?)
                    .await?;
            }
            (None, Some(mut rec)) => {
                for (c, v) in by {
                    rec.insert(c.to_string(), Value::Text(v.to_string()));
                }
                s.tx.query(&query::insert(t, ctx.tenant, &rec)?.0).await?;
            }
        }
        let object = by.iter().map(|(_, v)| *v).collect::<Vec<_>>().join(" ");
        self.audit(
            s,
            ctx,
            Audited {
                action,
                object: &object,
                from: old.map(|(_, o)| o),
                to,
                why,
            },
        )
        .await
    }

    /// Writes the groups and group values of `changes`: groups first, then values, then the groups removed with
    /// every value they still hold. The caller checked them ([`Kernel::group_refusals`]).
    pub(crate) async fn apply_groups(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        changes: &BTreeMap<String, Option<J>>,
        why: &Why,
    ) -> Result<(), KernelError> {
        for (name, v) in changes {
            if let (Entry::Group(g), Some(v)) = (entry(name), v) {
                let d: GroupDef = serde_json::from_value(v.clone())
                    .map_err(|e| KernelError::Config(format!("group {g}: {e}")))?;
                let when = serde_json::to_value(&d.when).unwrap_or(J::Null);
                let set = Record::from([
                    ("label".to_string(), Value::Text(d.label.clone())),
                    ("conditions".to_string(), Value::Json(when)),
                ]);
                self.put_group_row(
                    s,
                    ctx,
                    GROUPS,
                    &[("name", g)],
                    Some(set),
                    "settings.set_group",
                    why,
                )
                .await?;
            }
        }
        for (name, v) in changes {
            if let Entry::Value { group, key } = entry(name) {
                let set = v
                    .as_ref()
                    .map(|v| Record::from([("value".to_string(), Value::Json(v.clone()))]));
                self.put_group_row(
                    s,
                    ctx,
                    VALUES,
                    &[("group_name", group), ("key", key)],
                    set,
                    "settings.set_group_value",
                    why,
                )
                .await?;
            }
        }
        for (name, v) in changes {
            if let (Entry::Group(g), None) = (entry(name), v) {
                let left: Vec<String> = self
                    .stored_groups(&s.tx, ctx.tenant)
                    .await?
                    .values
                    .keys()
                    .filter(|(vg, _)| vg == g)
                    .map(|(_, k)| k.clone())
                    .collect();
                for k in left {
                    self.put_group_row(
                        s,
                        ctx,
                        VALUES,
                        &[("group_name", g), ("key", &k)],
                        None,
                        "settings.set_group_value",
                        why,
                    )
                    .await?;
                }
                self.put_group_row(
                    s,
                    ctx,
                    GROUPS,
                    &[("name", g)],
                    None,
                    "settings.unset_group",
                    why,
                )
                .await?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::time::{Duration, Instant};

    use serde_json::json;
    use uuid::Uuid;

    use super::{Entry, GroupDef, Groups, ambiguities, entry, good_name};

    /// `n` groups on one mode, each with `units` sites of its own, and a value of each of `keys` keys; group 0 and
    /// group 1 disagree on every key. Self links only: no site is inside another.
    fn groups(n: usize, units: usize, keys: usize) -> (Groups, BTreeSet<(Uuid, Uuid)>) {
        let mut g = Groups {
            defs: BTreeMap::new(),
            values: BTreeMap::new(),
        };
        let mut nested = BTreeSet::new();
        for i in 0..n {
            let sites: Vec<Uuid> = (0..units).map(|_| Uuid::new_v4()).collect();
            nested.extend(sites.iter().map(|u| (*u, *u)));
            let name = format!("g{i:03}");
            let when = BTreeMap::from([
                ("mode".to_string(), vec!["remote".to_string()]),
                (
                    "org_unit".to_string(),
                    sites.iter().map(Uuid::to_string).collect(),
                ),
            ]);
            for k in 0..keys {
                g.values
                    .insert((name.clone(), format!("k{k}")), json!(i.min(1)));
            }
            g.defs.insert(
                name,
                GroupDef {
                    label: String::new(),
                    when,
                },
            );
        }
        (g, nested)
    }

    /// rev8 #212: the overlap check at publish stays fast at the shipped maximums (200 groups of 200 sites; it took
    /// two minutes for one key), and names one pair per key, not every pair.
    #[test]
    fn the_overlap_check_is_fast_at_the_maximums_and_names_one_pair_per_key() {
        let (g, nested) = groups(200, 200, 1);
        let start = Instant::now();
        assert!(
            ambiguities(&g, &nested, |_| false).is_empty(),
            "sites apart do not overlap"
        );
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "THE OVERLAP CHECK IS SLOW AT THE MAXIMUMS: {:?}",
            start.elapsed()
        );
        // Every group meets every other through one shared site: one refusal per key, not one per pair.
        let (mut g, mut nested) = groups(50, 1, 10);
        let shared = Uuid::new_v4();
        nested.insert((shared, shared));
        for d in g.defs.values_mut() {
            d.when.get_mut("org_unit").unwrap().push(shared.to_string());
        }
        let r = ambiguities(&g, &nested, |_| false);
        assert_eq!(r.len(), 10, "NOT ONE PAIR PER KEY: {} refusals", r.len());
    }

    /// rev5 #219: the shape that made the check slow, 200 groups naming the same 200 sites nested in a chain, stays
    /// fast, and groups naming a unit and a unit inside it still meet.
    #[test]
    fn the_overlap_check_is_fast_for_shared_nested_sites() {
        let chain: Vec<Uuid> = (0..200).map(|_| Uuid::new_v4()).collect();
        let mut nested = BTreeSet::new();
        for (i, a) in chain.iter().enumerate() {
            nested.extend(chain[i..].iter().map(|d| (*a, *d)));
        }
        let (mut g, _) = groups(200, 0, 1);
        for d in g.defs.values_mut() {
            d.when.insert(
                "org_unit".into(),
                chain.iter().map(Uuid::to_string).collect(),
            );
        }
        // Every group agrees: the check reads every pair.
        for v in g.values.values_mut() {
            *v = json!(1);
        }
        let start = Instant::now();
        assert!(ambiguities(&g, &nested, |_| false).is_empty());
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "THE OVERLAP CHECK IS SLOW FOR SHARED NESTED SITES: {:?}",
            start.elapsed()
        );
        // A group at the bottom of the chain and one at its top meet (the first named is the one inside); a site
        // apart meets neither.
        let (mut g, _) = groups(3, 0, 1);
        let apart = Uuid::new_v4();
        nested.insert((apart, apart));
        for (d, u) in g.defs.values_mut().zip([chain[199], chain[0], apart]) {
            d.when.insert("org_unit".into(), vec![u.to_string()]);
        }
        let met = super::sites_meet(&g, &nested);
        assert_eq!(
            met.into_iter().collect::<Vec<_>>(),
            [("g000", "g001")],
            "A UNIT AND A UNIT INSIDE IT DID NOT MEET"
        );
    }

    #[test]
    fn a_change_name_is_a_key_a_group_or_a_groups_value() {
        assert_eq!(entry("tenant.time_zone"), Entry::Key("tenant.time_zone"));
        assert_eq!(
            entry("group:remote_schools"),
            Entry::Group("remote_schools")
        );
        assert_eq!(
            entry("group:north:booking.slots_max"),
            Entry::Value {
                group: "north",
                key: "booking.slots_max"
            }
        );
    }

    #[test]
    fn a_group_name_is_short_lowercase_words() {
        assert!(good_name("north_sites", 40));
        for bad in ["", "North", "9th", "a-b", "a:b", &"x".repeat(41)] {
            assert!(!good_name(bad, 40), "{bad}");
        }
    }
}
