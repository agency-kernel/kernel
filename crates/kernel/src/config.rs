//! Declared config (ADR 024): settings, tenant overlay values, admin roles (the `Settings` port).
use std::collections::BTreeMap;

use kernel_api::targets::Targets;
use kernel_api::{
    ConfigKey, ListQuery, Op, PortResult, Reason, Record, RecordId, RequestCtx, Settings, TenantId,
    Value,
};
use manifest::{KeyDecl, Scope};
use uuid::Uuid;

use crate::access::{PrincipalInfo, Residual};
use crate::catalog::Table;
use crate::db::tx::TenantTx;
use crate::error::refused;
use crate::platform::audit::Why;
use crate::platform::values::PlatformValues;
use crate::{Kernel, KernelError, Session, automations, db, messaging, modules, query};

/// Declared config (ADR 024) with the pack overlay (ADR 011). The tenant overlay is read from `config_values`.
/// Also the pack's messaging declarations: sending steps, templates and target vocabulary.
pub(crate) struct ConfigSource {
    pub(crate) registry: Vec<KeyDecl>,
    /// Platform level values: the operators' own (ADR 029), or the deployment's before there are any.
    pub(crate) platform: PlatformValues,
    pub(crate) pack: BTreeMap<String, serde_json::Value>,
    /// Pack values under a condition (`config.yaml` `targeted:`), checked at load (no ambiguity, allowed dims).
    pub(crate) targeted: Vec<manifest::TargetedValue>,
    /// The closed targeting vocabulary's values (`targets.yaml`).
    pub(crate) targets: manifest::targets::Vocabulary,
    pub(crate) messaging: messaging::Declarations,
    /// The pack's modules (gap 4): which are on is the `modules.enabled` value.
    pub(crate) modules: modules::Modules,
    /// The agency's calendar: the table of its records, and how its spans read them.
    pub(crate) calendar: Option<(String, manifest::CalendarDecl)>,
    pub(crate) automations: automations::Declarations,
    /// The declared risk of changing each key (`packs/core/config-registry.ui.yaml`, ADR 029 item 7): whether a
    /// tenant publish needs a typed reason (amendment of 23 Dec). A key with no entry is not here.
    pub(crate) risks: BTreeMap<String, manifest::registry_ui::Risk>,
    /// The closed list of connection kinds (`packs/core/connections.yaml`, ADR 037).
    pub(crate) connection_kinds: Vec<manifest::ConnectionKind>,
    /// What an admin confirms before a provider is used, by setting name then language (`SettingType::Confirmed`).
    pub(crate) confirm_texts: crate::connections::SettingTexts,
    /// The words of a test message (`subject`, `text`), the same way.
    pub(crate) trial_texts: crate::connections::SettingTexts,
    /// The names of the providers' other settings, the same way.
    pub(crate) setting_texts: crate::connections::SettingTexts,
    /// The pack's measures (`metrics.yaml`), each with its entity's table.
    pub(crate) metrics: Vec<(String, manifest::MetricDecl)>,
    /// The table of each entity the generic list serves: what an agency's own measure may count.
    pub(crate) listed: BTreeMap<String, String>,
    /// The closed list of AI features (`packs/core/ai-features.yaml`, c-ai-port).
    pub(crate) ai_features: Vec<manifest::AiFeature>,
    /// What the pack lets leave for a CRM (`crm.yaml`, ADR 041).
    pub(crate) crm: manifest::CrmPeople,
    /// Who the pack lets leave for a training platform (`training.yaml`, ADR 044).
    pub(crate) training: manifest::TrainingPeople,
    /// The pack's look, under an agency's own colours.
    pub(crate) theme: manifest::theme::Theme,
    /// The fields an agency's filters may let its lists take (ADR 039).
    pub(crate) addable: crate::ui_overlays::Addable,
    /// What checks and joins an agency's form rules (ADR 033). None: no entity of the pack takes any.
    pub(crate) agency_rules: Option<crate::agency_rules::Source>,
}

/// Admin roles may publish policies and set tenant config.
pub(crate) const ADMIN_ROLES: ConfigKey = ConfigKey("admin.roles");

impl Kernel {
    pub(crate) fn decl(&self, key: &str) -> Result<(&ConfigSource, &KeyDecl), KernelError> {
        let cfg = self
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("no manifest: settings are off".into()))?;
        let d = cfg.registry.iter().find(|k| k.key == key).ok_or_else(|| {
            KernelError::Invalid(Reason::new("config.undeclared_key").with("key", key))
        })?;
        Ok((cfg, d))
    }

    /// Declared default, then the platform value, then the pack overlay without targets.
    pub(crate) fn base_setting(&self, key: &str) -> Result<serde_json::Value, KernelError> {
        self.base_setting_for(key, &Targets::default())
    }

    /// The platform value of a key, or its default: what a `ceiling` key's pack and tenant values cannot exceed.
    pub(crate) fn ceiling_of(&self, key: &str) -> Result<serde_json::Value, KernelError> {
        let (cfg, d) = self.decl(key)?;
        Ok(cfg
            .platform
            .get(key)
            .cloned()
            .unwrap_or_else(|| d.default.clone()))
    }

    /// The platform value of a declared key, or its default, without pack or tenant values: what the HTTP edge
    /// applies before it knows the caller's tenant (the body limit of an unauthenticated request).
    pub fn platform_setting(&self, key: ConfigKey) -> PortResult<serde_json::Value> {
        Ok(self.ceiling_of(key.0)?)
    }

    pub(crate) async fn tenant_value(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        key: &str,
    ) -> Result<Option<(Uuid, serde_json::Value)>, KernelError> {
        let t = self.internal("config_values")?;
        let q = ListQuery::default()
            .filter("key", Op::Eq, Value::Text(key.to_string()))
            .limit(1);
        let rows = tx
            .query(&query::select_list(
                t,
                tenant,
                &q,
                &Residual::Always,
                self.limits.list,
            )?)
            .await?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let r = db::decode(t, row)?;
        match (r.get("id"), r.get("value")) {
            (Some(Value::Uuid(id)), Some(Value::Json(v))) => Ok(Some((*id, v.clone()))),
            _ => Err(KernelError::Db("config value".into())),
        }
    }

    /// A setting read inside a caller's transaction (the tenant overlay as that transaction sees it).
    pub(crate) async fn setting_in(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        key: ConfigKey,
    ) -> Result<serde_json::Value, KernelError> {
        self.setting_in_str(tx, tenant, key.0).await
    }

    /// [`Kernel::setting_in`] for a key named by the manifest (a blueprint timer's `offset_key`).
    pub(crate) async fn setting_in_str(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        key: &str,
    ) -> Result<serde_json::Value, KernelError> {
        let (_, d) = self.decl(key)?;
        if let Some(s) = d.safety {
            return self.safety_in(tx, tenant, key, s).await;
        }
        let mut v = self.base_setting(key)?;
        if d.scopes.contains(&Scope::Tenant)
            && let Some((_, tv)) = self.tenant_value(tx, tenant, key).await?
        {
            v = d.capped(tv, &self.ceiling_of(key)?);
        }
        Ok(v)
    }

    /// The fields a create stamps with the tenant's value of a setting (blueprint `create.from_settings`), whatever the
    /// caller sent; null when the tenant left it empty.
    pub(crate) async fn stamp_settings(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        t: &Table,
        fields: &mut Record,
    ) -> Result<(), KernelError> {
        for (field, key) in &t.create_from_settings {
            let v = self.setting_in_str(tx, tenant, key).await?;
            let v = match v.as_str().map(str::trim) {
                Some(s) if !s.is_empty() => Value::Text(s.to_string()),
                _ => Value::Null,
            };
            fields.insert(field.to_string(), v);
        }
        Ok(())
    }

    /// Does the principal hold one of the roles listed by the declared `text_list` key `roles`?
    pub(crate) fn holds_listed_role(
        &self,
        p: &PrincipalInfo,
        roles: &str,
    ) -> Result<bool, KernelError> {
        let listed = self.base_setting(roles)?;
        Ok(listed.as_array().is_some_and(|a| {
            a.iter()
                .any(|r| r.as_str().is_some_and(|r| p.roles.iter().any(|x| x == r)))
        }))
    }

    /// Does the caller hold one of the roles a declared `text_list` key lists (for example the roles allowed to
    /// use a host feature)? The principal is resolved as for any request.
    pub async fn holds_role(&self, ctx: &RequestCtx, roles: ConfigKey) -> PortResult<bool> {
        let s = self.open(ctx, false).await?;
        let r = self.holds_listed_role(&s.principal, roles.0);
        Ok(self.finish(s, r).await?)
    }

    /// Every id of a `flow_set` value is a declared automation (any version), and none that always runs.
    pub(crate) fn check_flow_set(
        &self,
        key: &str,
        value: &serde_json::Value,
    ) -> Result<(), KernelError> {
        let decls = self.config.as_ref().map(|c| &c.automations);
        for x in value.as_array().into_iter().flatten() {
            let id = x.as_str().unwrap_or_default();
            let code = match decls {
                Some(d) if d.always.contains(id) => "config.flow_always_runs",
                Some(d) if d.ids.contains(id) => continue,
                _ => "config.unknown_flow",
            };
            return Err(KernelError::Invalid(
                Reason::new(code).with("key", key).with("value", id),
            ));
        }
        // Only a flow whose live version declares `can_turn_off` (ADR 008 amendment of 22 Dec).
        if key == crate::automations::tuning::OFF
            && let Some(r) = self
                .config
                .as_ref()
                .and_then(|c| crate::automations::tuning::off_refusal(&c.automations.tuning, value))
        {
            return Err(KernelError::Invalid(r));
        }
        Ok(())
    }

    /// Every flow of a `flow_timing` value is declared, and its live version lets a tenant set each field it sets,
    /// to that value (ADR 008 amendment of 22 Dec).
    pub(crate) fn check_flow_timing(
        &self,
        key: &str,
        value: &serde_json::Value,
    ) -> Result<(), KernelError> {
        let empty = crate::automations::tuning::Tuning::new();
        let t = self
            .config
            .as_ref()
            .map_or(&empty, |c| &c.automations.tuning);
        match crate::automations::tuning::timing_refusal(t, key, value) {
            Some(r) => Err(KernelError::Invalid(r)),
            None => Ok(()),
        }
    }

    pub(crate) fn require_admin(&self, s: &Session) -> Result<(), KernelError> {
        if self.holds_listed_role(&s.principal, ADMIN_ROLES.0)? {
            Ok(())
        } else {
            Err(KernelError::Refused(refused("access.not_admin")))
        }
    }

    /// Sets a tenant overlay value of a declared key (Cedar settings `edit` and a tenant-wide admin, like the
    /// settings document; the key must allow the tenant scope).
    pub async fn set_tenant_setting(
        &self,
        ctx: &RequestCtx,
        key: &str,
        value: serde_json::Value,
    ) -> PortResult<()> {
        Ok(self.k_set_tenant_setting(ctx, key, value).await?)
    }

    pub(crate) async fn k_set_tenant_setting(
        &self,
        ctx: &RequestCtx,
        key: &str,
        value: serde_json::Value,
    ) -> Result<(), KernelError> {
        let (_, d) = self.decl(key)?;
        if !d.scopes.contains(&Scope::Tenant) {
            return Err(KernelError::Refused(
                refused("config.scope_not_allowed")
                    .with("key", key)
                    .with("scope", "tenant"),
            ));
        }
        if !d.accepts(&value) {
            // A zone name that is text but no IANA zone gets its own code: silently using UTC would shift every
            // local time of the tenant.
            let code = match (d.ty, value.as_str()) {
                (manifest::KeyType::TimeZone, Some(_)) => "config.unknown_time_zone",
                _ => "config.bad_value",
            };
            return Err(KernelError::Invalid(Reason::new(code).with("key", key)));
        }
        if d.ty == manifest::KeyType::ModuleSet {
            self.check_module_set(&value)?;
        }
        if d.ty == manifest::KeyType::SpanSet {
            self.check_span_names(key, &value)?;
        }
        if d.ty == manifest::KeyType::FlowSet {
            self.check_flow_set(key, &value)?;
        }
        if d.ty == manifest::KeyType::FlowTiming {
            self.check_flow_timing(key, &value)?;
        }
        if d.ty == manifest::KeyType::MetricSet {
            self.check_own_metrics(&value)?;
        }
        if d.ty == manifest::KeyType::MetricGoals {
            self.check_metric_goals(&value)?;
        }
        if d.ty == manifest::KeyType::MessageTexts {
            self.check_message_texts(&value)?;
        }
        if d.ty == manifest::KeyType::MessageSet {
            self.check_message_set(&value)?;
        }
        if d.ty == manifest::KeyType::MessageChannels {
            self.check_message_channels(&value)?;
        }
        if d.ty == manifest::KeyType::Palette {
            self.check_palette(&value)?;
        }
        let s = self.open(ctx, true).await?;
        let r = async {
            // The same access as the settings document's change: the Cedar `edit` decision, and a tenant value
            // holds for every org unit, so only an admin whose one membership covers them all sets it (like
            // publishing a policy); a site admin sets values for their units (`set_org_unit_setting`).
            if !self.settings_allowed(&s, ctx, "edit")? {
                return Err(KernelError::Forbidden);
            }
            self.require_tenant_wide(&s, ctx).await?;
            if d.ty == manifest::KeyType::FormRuleSet {
                let own = self.own_fields(&s, ctx, &value).await?;
                self.check_agency_rules(&value, &own)?;
            }
            // The version row first, then the value row: the settings document's lock order, so the two writers
            // never wait on each other in opposite orders (a deadlock, answered `write.contended`).
            self.settings_version(&s.tx, ctx.tenant, true).await?;
            // The same write as the settings document's (trail entry, dependents brought up to the value), and
            // the tenant's settings version moves, so a settings form opened before is stale.
            let change = std::collections::BTreeMap::from([(key.to_string(), Some(value.clone()))]);
            self.member_check(&s.tx, ctx.tenant, &change).await?;
            if self
                .put_tenant_value(
                    &s,
                    ctx,
                    key,
                    Some(value),
                    &Why::generated(&[key]),
                    &Default::default(),
                )
                .await?
            {
                self.bump_settings_version(&s.tx, ctx.tenant).await?;
            }
            Ok(())
        }
        .await;
        self.finish(s, r).await
    }
}

impl Settings for Kernel {
    async fn setting_for(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        targets: &Targets,
    ) -> PortResult<serde_json::Value> {
        Ok(self.k_setting_for(ctx, key, targets).await?)
    }

    async fn setting_for_record(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        entity: &str,
        id: RecordId,
    ) -> PortResult<serde_json::Value> {
        Ok(self.k_setting_for_record(ctx, key, entity, id).await?)
    }

    async fn setting_at(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        org_unit: Uuid,
    ) -> PortResult<serde_json::Value> {
        Ok(self.k_setting_at(ctx, key, org_unit).await?)
    }
}
