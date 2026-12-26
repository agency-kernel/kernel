//! Groups (ADR 011, amendment of 26 Dec, row k-config-groups): an agency's own targeted values. A group is a name, a
//! label and conditions on `mode`, `programme`, `audience` and the tenant's own org units; it is never a list of
//! people. It sets values for the keys whose registry `targets:` list every dimension it conditions on.
//!
//! Groups travel with the tenant's other values: a draft's `changes` holds `group:<name>` (the group, or `null` to
//! remove it with its values) and `group:<name>:<key>` (its value of a key, or `null`). Publish and restore check
//! them all at once ([`Kernel::group_refusals`]) and write them in the same version ([`Kernel::apply_groups`]); the
//! version's snapshot holds them under the same names, so history and restore need nothing more.
//! This part stores and checks groups; reads do not use them yet.

use std::collections::{BTreeMap, BTreeSet};

use kernel_api::targets::Dimension;
use kernel_api::{ConfigKey, Dir, ListQuery, Op, Reason, Record, RequestCtx, TenantId, Value};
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
const UNITS_MAX: ConfigKey = ConfigKey("config.group_units_max");
/// Which of the ids are units of the tenant's own tree, in one query, whether or not another tenant has them.
const UNITS_IN_TREE: &str = "SELECT descendant FROM org_closure \
     WHERE tenant_id = $1 AND ancestor = descendant AND descendant = ANY($2)";

/// Fixed statements of this module (lint test).
pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![UNITS_IN_TREE]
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

    /// Every refusal of the groups `changes` leaves, at once: a definition that does not parse or names an unknown
    /// dimension, value or unit, a name that spells a target value, a value for no group or out of its key's bounds.
    pub(crate) async fn group_refusals(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        changes: &BTreeMap<String, Option<J>>,
    ) -> Result<(), KernelError> {
        if changes.keys().all(|k| matches!(entry(k), Entry::Key(_))) {
            return Ok(());
        }
        let cfg = self
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("no manifest: settings are off".into()))?;
        let after = self.stored_groups(tx, tenant).await?.after(changes);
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
                let distinct: BTreeSet<&String> = values.iter().collect();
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
                    continue;
                }
                for value in values {
                    if !cfg.targets.allows(dim, value) {
                        refusals.push(
                            Reason::new("config.unknown_target")
                                .with("dimension", dim.as_str())
                                .with("value", value.as_str()),
                        );
                    }
                }
            }
        }
        // Values: the ones changed, and every value of a group whose conditions changed.
        let changed_group = |g: &str| changes.contains_key(&format!("{PREFIX}{g}"));
        for ((g, k), v) in &after.values {
            if !changes.contains_key(&format!("{PREFIX}{g}:{k}")) && !changed_group(g) {
                continue;
            }
            if !after.defs.contains_key(g) {
                refusals.push(Reason::new("config.unknown_group").with("group", g.as_str()));
                continue;
            }
            if let Some(r) = self.tenant_value_refusal(k, v)? {
                refusals.push(r);
            }
        }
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
    use super::{Entry, entry, good_name};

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
