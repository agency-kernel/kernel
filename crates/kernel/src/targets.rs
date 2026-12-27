//! Config values by target (ADR 011, lesson H10): the kernel side of `Settings::setting_for`. The vocabulary, the
//! precedence and the publish check live in `manifest::targets`; this module resolves one key for one request.
use kernel_api::targets::{Dimension, Targets};
use kernel_api::{ConfigKey, Reason, RequestCtx, TenantId};
use manifest::targets::{self, AppliesWhen, Entry};
use manifest::{Safety, Scope};

use crate::db::tx::TenantTx;
use crate::{Kernel, KernelError, messaging};

impl Kernel {
    /// Declared default, then the platform value, then the pack level: its most specific value whose
    /// `applies_when` holds for `t` (the untargeted pack value is that level's default).
    pub(crate) fn base_setting_for(
        &self,
        key: &str,
        t: &Targets,
    ) -> Result<serde_json::Value, KernelError> {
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
        let v = pack
            .cloned()
            .or_else(|| cfg.platform.get(key).cloned())
            .unwrap_or_else(|| d.default.clone());
        // A `ceiling` key: pack and targeted values can lower the platform value, never raise it (C47).
        Ok(d.capped(v, &self.ceiling_of(key)?))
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

    pub(crate) async fn k_setting_for(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        targets: &Targets,
    ) -> Result<serde_json::Value, KernelError> {
        let (cfg, d) = self.decl(key.0)?;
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
                        .with("key", key.0)
                        .with("dimension", dim.as_str()),
                ));
            }
        }
        let tenant_value = if lists(Dimension::Audience) {
            let s = self.open(ctx, false).await?;
            t.audience = s.principal.roles.iter().cloned().collect();
            let r = if tenant_scope {
                self.tenant_level(&s.tx, ctx.tenant, key.0, &t, groups, safety)
                    .await
            } else {
                Ok(vec![])
            };
            self.finish(s, r).await?
        } else if tenant_scope {
            let tx = self.begin(ctx.tenant, false).await?;
            let found = self
                .tenant_level(&tx, ctx.tenant, key.0, &t, groups, safety)
                .await;
            let _ = tx.commit().await;
            found?
        } else {
            vec![]
        };
        let platform = self.ceiling_of(key.0)?;
        match (d.safety, tenant_value.first()) {
            // A safety key: the strictest of every value that applies, whatever the precedence. The platform value
            // is one of them, so a stored value weaker than a platform value made stricter later is held to it.
            (Some(s), _) => {
                let base = self.base_setting_for(key.0, &t)?;
                self.strictest(key.0, s, &tenant_value, base)
            }
            (None, Some(tv)) => Ok(d.capped(tv.clone(), &platform)),
            (None, None) => self.base_setting_for(key.0, &t),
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
    ) -> Result<Vec<serde_json::Value>, KernelError> {
        let mut out = vec![];
        if groups {
            out = self.group_values(tx, tenant, key, t, safety).await?;
            if !safety && !out.is_empty() {
                return Ok(out);
            }
        }
        out.extend(self.tenant_value(tx, tenant, key).await?.map(|(_, v)| v));
        Ok(out)
    }
}
