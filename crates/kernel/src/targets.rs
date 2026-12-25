//! Config values by target (ADR 011, lesson H10): the kernel side of `Settings::setting_for`. The vocabulary, the
//! precedence and the publish check live in `manifest::targets`; this module resolves one key for one request.
use kernel_api::targets::{Dimension, Targets};
use kernel_api::{ConfigKey, Reason, RequestCtx};
use manifest::Scope;
use manifest::targets::{self, AppliesWhen, Entry};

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

    /// The value of a declared key for `targets`: the tenant value if the key allows one and it is set, else the
    /// pack level's most specific match, else the platform value, else the default. Every target value must be
    /// declared (`config.unknown_target`). The audience is the resolved principal's roles, never the caller's: a
    /// key that varies by audience opens a session to know them.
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
        // Refuses a caller-supplied audience too: it is the principal's.
        cfg.targets
            .check_targets(targets)
            .map_err(|(dim, value)| messaging::unknown_target(dim, &value))?;
        let mut t = targets.clone();
        let by_audience = d.targets.iter().any(|x| x == Dimension::Audience.as_str());
        let tenant_scope = d.scopes.contains(&Scope::Tenant);
        let tenant_value = if by_audience {
            let s = self.open(ctx, false).await?;
            t.audience = s.principal.roles.iter().cloned().collect();
            let r = if tenant_scope {
                self.tenant_value(&s.tx, ctx.tenant, key.0).await
            } else {
                Ok(None)
            };
            self.finish(s, r).await?
        } else if tenant_scope {
            let tx = self.begin(ctx.tenant, false).await?;
            let found = self.tenant_value(&tx, ctx.tenant, key.0).await;
            let _ = tx.commit().await;
            found?
        } else {
            None
        };
        match tenant_value {
            Some((_, tv)) => Ok(d.capped(tv, &self.ceiling_of(key.0)?)),
            None => self.base_setting_for(key.0, &t),
        }
    }
}
