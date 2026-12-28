//! Config values by target (ADR 011, lesson H10): the kernel side of `Settings::setting_for`. The vocabulary, the
//! precedence and the publish check live in `manifest::targets`; this module resolves one key for one request.
use kernel_api::targets::{Dimension, Targets};
use kernel_api::{ConfigKey, Reason, Record, RecordId, RequestCtx, TenantId, Value};
use manifest::targets::{self, AppliesWhen, DimensionSource, Entry};
use manifest::{Safety, Scope};

use crate::db::tx::TenantTx;
use crate::{Kernel, KernelError, Session, messaging};

impl Kernel {
    /// Declared default, then the platform value, then the pack level: its most specific value whose
    /// `applies_when` holds for `t` (the untargeted pack value is that level's default).
    pub(crate) fn base_setting_for(
        &self,
        key: &str,
        t: &Targets,
    ) -> Result<serde_json::Value, KernelError> {
        Ok(self.base_traced(key, t)?.0)
    }

    /// The base value and the level it came from: `pack` (a targeted or plain pack value), `platform` or `default`.
    fn base_traced(
        &self,
        key: &str,
        t: &Targets,
    ) -> Result<(serde_json::Value, &'static str), KernelError> {
        let (cfg, d) = self.decl(key)?;
        let none = AppliesWhen::default();
        let mut entries: Vec<Entry<'_, serde_json::Value>> = cfg
            .targeted
            .iter()
            .filter(|x| x.key == key)
            .map(|x| Entry {
                when: &x.applies_when,
                value: &x.value,
            })
            .collect();
        if let Some(v) = cfg.pack.get(key) {
            entries.push(Entry {
                when: &none,
                value: v,
            });
        }
        // Refused at load; refused here again rather than decided by order (fail closed).
        let pack = targets::resolve(&entries, t).map_err(|_| {
            KernelError::Invalid(Reason::new("config.ambiguous_target").with("key", key))
        })?;
        let (v, level) = match (pack, cfg.platform.get(key).cloned()) {
            (Some(v), _) => (v.clone(), "pack"),
            (None, Some(v)) => (v, "platform"),
            (None, None) => (d.default.clone(), "default"),
        };
        // A `ceiling` key: pack and targeted values can lower the platform value, never raise it (C47).
        Ok((d.capped(v, &self.ceiling_of(key)?), level))
    }

    /// The value of a declared key for `targets`: the value of the tenant's groups that hold, else the tenant value
    /// if the key allows one and it is set, else the pack level's most specific match, else the platform value, else
    /// the default. Every target value must be declared (`config.unknown_target`); a unit is the tenant's own. The
    /// audience is the resolved principal's roles, never the caller's: a key that varies by audience opens a session
    /// to know them. A key that takes groups (a tenant key with `targets:`) needs each listed dimension set or named
    /// absent (`config.target_missing`), so leaving one out cannot skip a group (ADR 011, 26 Dec).
    pub(crate) async fn k_setting(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
    ) -> Result<serde_json::Value, KernelError> {
        self.k_setting_for(ctx, key, &Targets::default()).await
    }

    /// The value of a declared key for one record the caller reads (ADR 011, groups, 26 Dec; lesson cg-3): the
    /// targets come from the record, never from the caller. Its `mode`, `programme` and `kind` are the fields the
    /// vocabulary reads them from (`mode: { field: learner.mode }`), else the access attribute of that name; its `org_unit` is
    /// the unit it sits in (its org-unit closure). A dimension the record does not give is absent. The audience is
    /// the principal's, as for every read. A record the caller may not read is not found.
    pub(crate) async fn k_setting_for_record(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        entity: &str,
        id: RecordId,
    ) -> Result<serde_json::Value, KernelError> {
        let s = self.open(ctx, false).await?;
        let r = self.s_stored_row(&s, ctx, entity, id).await;
        let rec = self.finish(s, r).await?;
        let t = self.record_targets(entity, &rec)?;
        let t = self.record_targets_of_key(key.0, &t)?;
        self.k_setting_for(ctx, key, &t).await
    }

    /// The stored row of a record the caller reads (rev7 #243): the caller's read decides whether the record is found,
    /// and the targets come from the row as stored, so a field masked from this reader (a child's programme seen by a
    /// parent as a summary) is never read as absent, and the answer depends on the record, not on who asks.
    pub(crate) async fn s_stored_row(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
    ) -> Result<Record, KernelError> {
        self.s_get(s, ctx, entity, id).await?;
        let t = self.exposed(entity)?;
        let rows =
            s.tx.query(&crate::query::select_by_id(
                t,
                ctx.tenant,
                id.0,
                &crate::access::Residual::Always,
            )?)
            .await?;
        rows.first()
            .map(|row| crate::db::decode(t, row))
            .ok_or(KernelError::NotFound)?
    }

    /// Of a record's targets, the dimensions `key` lists: a key that does not vary by the record's site (or mode)
    /// is read without it, as a caller would, instead of refused for a target its vocabulary does not hold.
    /// A dimension the key lists that the record holds but the kernel cannot map (a programme id, a record in two
    /// units) fails closed with `config.target_missing`: it is never read as absent, which could skip a stricter group.
    pub(crate) fn record_targets_of_key(
        &self,
        key: &str,
        rt: &RecordTargets,
    ) -> Result<Targets, KernelError> {
        let (_, d) = self.decl(key)?;
        let lists = |x: Dimension| d.targets.iter().any(|t| t == x.as_str());
        if let Some(dim) = rt.unmapped.iter().find(|x| lists(**x)) {
            return Err(KernelError::Invalid(
                Reason::new("config.target_missing")
                    .with("key", key)
                    .with("dimension", dim.as_str()),
            ));
        }
        let t = &rt.targets;
        let mut out = Targets::default();
        if lists(Dimension::Mode) {
            out.mode = t.mode.clone();
        }
        if lists(Dimension::Programme) {
            out.programme = t.programme.clone();
        }
        if lists(Dimension::Kind) {
            out.kind = t.kind.clone();
        }
        if lists(Dimension::OrgUnit) {
            out.org_unit = t.org_unit.clone();
        }
        out.absent = t.absent.iter().copied().filter(|x| lists(*x)).collect();
        Ok(out)
    }

    /// `table` is the record's table, as the record ports name it; the vocabulary names fields by entity. Each of
    /// mode, programme and kind is read from the field the vocabulary names, else the record's own access attribute
    /// of that name (`mode: { field: delivery_mode }`): a text value is the target,
    /// none is absent, any other value is unmapped. The unit is the record itself when it sits in the org tree by its
    /// own id (a unit), else the one unit it sits in; none is absent, two are unmapped.
    pub(crate) fn record_targets(
        &self,
        table: &str,
        rec: &Record,
    ) -> Result<RecordTargets, KernelError> {
        let cfg = self
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("no manifest: settings are off".into()))?;
        let entity = cfg
            .listed
            .iter()
            .find(|(_, t)| *t == table)
            .map(|(e, _)| e.as_str());
        let table = self.exposed(table)?;
        let mut out = RecordTargets::default();
        for d in [Dimension::Mode, Dimension::Programme, Dimension::Kind] {
            let from_vocabulary = match cfg.targets.sources.get(&d) {
                Some(DimensionSource::Field { field }) => {
                    entity.and_then(|e| field.strip_prefix(e)?.strip_prefix('.'))
                }
                _ => None,
            };
            let from_access = table
                .access
                .as_ref()
                .and_then(|a| a.attrs.get(d.as_str()))
                .map(|a| a.column);
            match from_vocabulary.or(from_access).and_then(|f| rec.get(f)) {
                Some(Value::Text(v)) => out.targets.set(d, v),
                None | Some(Value::Null) => {
                    out.targets.absent.insert(d);
                }
                Some(_) => {
                    out.unmapped.insert(d);
                }
            }
        }
        let closures: Vec<&str> = table
            .access
            .iter()
            .flat_map(|a| &a.closures)
            // The kernel's own org tree closure: the unit the record sits in.
            .filter(|c| c.table == "org_closure")
            .map(|c| c.column)
            .collect();
        match unit_column(&closures) {
            UnitColumn::Two => {
                out.unmapped.insert(Dimension::OrgUnit);
            }
            UnitColumn::One(c) => match rec.get(c) {
                Some(Value::Uuid(u)) => out.targets.org_unit = Some(u.to_string()),
                _ => {
                    out.targets.absent.insert(Dimension::OrgUnit);
                }
            },
            UnitColumn::None => {
                out.targets.absent.insert(Dimension::OrgUnit);
            }
        }
        Ok(out)
    }

    pub(crate) async fn k_setting_for(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        targets: &Targets,
    ) -> Result<serde_json::Value, KernelError> {
        Ok(self
            .k_setting_traced(ctx, key.0, targets, None)
            .await?
            .value)
    }

    /// [`Kernel::k_setting_for`] in a transaction already open for `ctx`'s tenant.
    pub(crate) async fn setting_for_in(
        &self,
        tx: &TenantTx,
        ctx: &RequestCtx,
        key: ConfigKey,
        targets: &Targets,
    ) -> Result<serde_json::Value, KernelError> {
        let roles = self.principal(tx, ctx).await?.roles;
        let on = ReadIn { tx, roles: &roles };
        let read = self.k_setting_traced(ctx, key.0, targets, Some(on)).await?;
        Ok(read.value)
    }

    /// The read of [`Kernel::k_setting_for`] with where its value came from (ADR 011, "What a read shows"): the
    /// explain answer for a record shows this trace, so it cannot differ from what a read returns.
    ///
    /// `on`: the transaction to read in (the explain answer for a record reads every key and its report in one; a
    /// command's check reads in the command's own), else the read opens its own.
    pub(crate) async fn k_setting_traced(
        &self,
        ctx: &RequestCtx,
        key: &str,
        targets: &Targets,
        on: Option<ReadIn<'_>>,
    ) -> Result<Trace, KernelError> {
        let (cfg, d) = self.decl(key)?;
        let lists = |x: Dimension| d.targets.iter().any(|t| t == x.as_str());
        let mut t = targets.clone();
        let tenant_scope = d.scopes.contains(&Scope::Tenant);
        let safety = d.safety.is_some();
        // A tenant key's unit is one of the tenant's, checked against its tree by the group level; any other key's
        // unit is held to the pack's vocabulary like every other target (rev6 #205).
        let unit = if lists(Dimension::OrgUnit) && tenant_scope {
            t.org_unit.take()
        } else {
            None
        };
        // Refuses a caller-supplied audience too: it is the principal's.
        cfg.targets
            .check_targets(&t)
            .map_err(|(dim, value)| messaging::unknown_target(dim, &value))?;
        if unit.is_some() {
            t.org_unit = unit;
        }
        let groups = tenant_scope
            && [
                Dimension::Mode,
                Dimension::Programme,
                Dimension::Audience,
                Dimension::OrgUnit,
            ]
            .into_iter()
            .any(lists);
        if groups {
            let named = [Dimension::Mode, Dimension::Programme, Dimension::OrgUnit];
            if let Some(dim) = named
                .into_iter()
                .find(|x| lists(*x) && t.one(*x).is_none() && !t.absent.contains(x))
            {
                return Err(KernelError::Invalid(
                    Reason::new("config.target_missing")
                        .with("key", key)
                        .with("dimension", dim.as_str()),
                ));
            }
        }
        let tenant_value = if let Some(on) = on {
            if lists(Dimension::Audience) {
                t.audience = on.roles.iter().cloned().collect();
            }
            if tenant_scope {
                self.tenant_level(on.tx, ctx.tenant, key, &t, groups, safety)
                    .await?
            } else {
                vec![]
            }
        } else if lists(Dimension::Audience) {
            let s = self.open(ctx, false).await?;
            t.audience = s.principal.roles.iter().cloned().collect();
            let r = if tenant_scope {
                self.tenant_level(&s.tx, ctx.tenant, key, &t, groups, safety)
                    .await
            } else {
                Ok(vec![])
            };
            self.finish(s, r).await?
        } else if tenant_scope {
            let tx = self.begin(ctx.tenant, false).await?;
            let found = self
                .tenant_level(&tx, ctx.tenant, key, &t, groups, safety)
                .await;
            let _ = tx.commit().await;
            found?
        } else {
            vec![]
        };
        let platform = self.ceiling_of(key)?;
        let (base, base_level) = self.base_traced(key, &t)?;
        let at = |(group, value): (Option<String>, serde_json::Value)| Applied {
            level: if group.is_some() { "group" } else { "tenant" },
            group,
            value,
        };
        match (d.safety, tenant_value.first()) {
            // A safety key: the strictest of every value that applies, whatever the precedence. The platform value
            // is one of them, so a stored value weaker than a platform value made stricter later is held to it. On
            // a tie the most specific level is the one marked taken.
            (Some(s), _) => {
                // Each level once, in order of specificity (ADR 011, "Safety keys"): every group that holds, the
                // agency's, the pack's, then the platform's or, when the platform sets none, the default; the same
                // values the read without a record takes (rev1 #262).
                let mut applied: Vec<Applied> = tenant_value.into_iter().map(at).collect();
                let platform_value = cfg.platform.get(key).cloned();
                let default = platform_value.is_none().then(|| d.default.clone());
                let below = [
                    ("pack", (base_level == "pack").then(|| base.clone())),
                    ("platform", platform_value),
                    ("default", default),
                ];
                applied.extend(below.into_iter().filter_map(|(level, v)| {
                    v.map(|value| Applied {
                        level,
                        group: None,
                        value,
                    })
                }));
                // The one rule (rev5 #219); the level taken is the most specific that holds the value (on a tie,
                // the earlier entry), the platform when a ceiling capped it.
                let values: Vec<serde_json::Value> =
                    applied.iter().map(|a| a.value.clone()).collect();
                let value = self.strictest(key, s, &values, base)?;
                let (level, group) = applied
                    .iter()
                    .find(|a| a.value == value)
                    .map_or(("platform", None), |a| (a.level, a.group.clone()));
                Ok(Trace {
                    value,
                    level,
                    group,
                    applied,
                })
            }
            (None, Some(_)) => {
                let first = at(tenant_value.into_iter().next().unwrap_or_default());
                Ok(Trace {
                    value: d.capped(first.value, &platform),
                    level: first.level,
                    group: first.group,
                    applied: vec![],
                })
            }
            (None, None) => Ok(Trace {
                value: base,
                level: base_level,
                group: None,
                applied: vec![],
            }),
        }
    }

    /// The one rule of every safety key read (ADR 011, "Safety keys"): the strictest of the values that apply and
    /// `base` (the pack level), the platform value among them, so a stored value weaker than a platform value made
    /// stricter later is held to it. Every reader of a safety key goes through here (rev5 #219).
    pub(crate) fn strictest(
        &self,
        key: &str,
        s: Safety,
        applied: &[serde_json::Value],
        base: serde_json::Value,
    ) -> Result<serde_json::Value, KernelError> {
        let (_, d) = self.decl(key)?;
        let platform = self.ceiling_of(key)?;
        let v = applied
            .iter()
            .chain([&base, &platform])
            .filter_map(serde_json::Value::as_i64)
            .reduce(|a, b| s.stricter(a, b));
        Ok(d.capped(v.map_or(base, Into::into), &platform))
    }

    /// A safety key read where the record is not known (a timer's offset, a derived instant, any kernel reader
    /// without targets): every value that could apply counts, each group's and each targeted pack value
    /// included, so the read is never weaker than the one any record of the tenant would get (fail closed).
    pub(crate) async fn safety_in(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        key: &str,
        s: Safety,
    ) -> Result<serde_json::Value, KernelError> {
        let (cfg, d) = self.decl(key)?;
        let mut applied: Vec<serde_json::Value> = cfg
            .targeted
            .iter()
            .filter(|x| x.key == key)
            .map(|x| x.value.clone())
            .collect();
        if d.scopes.contains(&Scope::Tenant) {
            applied.extend(self.every_group_value(tx, tenant, key).await?);
            applied.extend(self.tenant_value(tx, tenant, key).await?.map(|(_, v)| v));
        }
        let base = self.base_setting(key)?;
        self.strictest(key, s, &applied, base)
    }

    /// The group level, then the tenant (the agency) level: the first that has a value. A safety key gets both
    /// levels' values, every group that holds included.
    async fn tenant_level(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        key: &str,
        t: &Targets,
        groups: bool,
        safety: bool,
    ) -> Result<Vec<(Option<String>, serde_json::Value)>, KernelError> {
        let mut out = vec![];
        if groups {
            out = self
                .group_values(tx, tenant, key, t, safety)
                .await?
                .into_iter()
                .map(|(g, v)| (Some(g), v))
                .collect();
            if !safety && !out.is_empty() {
                return Ok(out);
            }
        }
        out.extend(
            self.tenant_value(tx, tenant, key)
                .await?
                .map(|(_, v)| (None, v)),
        );
        Ok(out)
    }
}

/// Where a setting is read when a unit of work already holds a connection: its transaction, and the roles the reader
/// has in it. A second connection taken while the first one holds locks waits for ever once every other connection of
/// the pool waits for those locks.
#[derive(Clone, Copy)]
pub(crate) struct ReadIn<'a> {
    pub(crate) tx: &'a TenantTx,
    pub(crate) roles: &'a [String],
}

/// A read and where its value came from: `level` is `group` (with `group`), `tenant`, `pack`, `platform` or
/// `default`. For a safety key, `applied` lists every value that applied, in order of specificity; `level` and
/// `group` mark the one taken (the strictest).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Trace {
    pub value: serde_json::Value,
    pub level: &'static str,
    pub group: Option<String>,
    pub applied: Vec<Applied>,
}

/// One value that applied to a safety key's read.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Applied {
    pub level: &'static str,
    pub group: Option<String>,
    pub value: serde_json::Value,
}

/// A record's targets, and the dimensions it holds a value of that the kernel cannot map to one.
#[derive(Debug, Clone, Default)]
pub(crate) struct RecordTargets {
    pub targets: Targets,
    pub unmapped: std::collections::BTreeSet<Dimension>,
}

/// Which column gives a record's unit, of the columns it sits in the org tree by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnitColumn<'a> {
    One(&'a str),
    None,
    /// More than one, none of them the record's own id: which one a group of sites means is not decided.
    Two,
}

/// A unit sits in itself (the closure's self links), so its own `id` is its unit even beside its `parent`.
pub(crate) fn unit_column<'a>(closures: &[&'a str]) -> UnitColumn<'a> {
    if closures.contains(&"id") {
        return UnitColumn::One("id");
    }
    match closures {
        [c] => UnitColumn::One(c),
        [] => UnitColumn::None,
        _ => UnitColumn::Two,
    }
}

#[cfg(test)]
mod unit_tests {
    use super::{UnitColumn, unit_column};

    #[test]
    fn a_record_in_two_units_has_no_unit_and_a_unit_is_its_own() {
        assert_eq!(unit_column(&["site_id"]), UnitColumn::One("site_id"));
        assert_eq!(
            unit_column(&["site_id", "home_id"]),
            UnitColumn::Two,
            "A RECORD IN TWO UNITS WAS READ AT ONE OF THEM"
        );
        assert_eq!(
            unit_column(&["parent_id", "id"]),
            UnitColumn::One("id"),
            "A UNIT WAS NOT READ AT ITSELF"
        );
        assert_eq!(unit_column(&[]), UnitColumn::None);
    }
}
