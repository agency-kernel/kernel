//! Agency settings (docs/ui-directory-settings-api.md §2): the effective value of every declared config key a
//! tenant may set (`scopes` holds `tenant`), read and changed as one document with a version.
//!
//! Access is a Cedar decision on the kernel entity `Settings` (the tenant): `view` to read, `edit` to change; its
//! `editors` attribute is the declared `admin.roles` list. A change runs as one unit of work: every per-key refusal
//! at once (`config.not_tenant_scoped`, `config.out_of_range`, `config.bad_value`, ...), then the version compared
//! on the tenant's version row locked `FOR UPDATE` (409 `record.stale`), then the writes, one trail entry each.
//! `null` removes the tenant value (the pack or platform value applies again). Every read and write goes through
//! the tenant-bound query builder in the caller's tenant transaction, so RLS holds underneath.
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::{Dir, ListQuery, PortResult, Reason, Record, RequestCtx, TenantId, Value};
use manifest::{KeyDecl, KeyType, Safety, Scope};
use uuid::Uuid;

use crate::access::Residual;
use crate::agency_fields::OwnFields;
use crate::db::tx::TenantTx;
use crate::error::refused;
use crate::platform::audit::{Change, Why, shown};
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{ADMIN_ROLES, Kernel, KernelError, Session, db, query};

/// The kernel table of the tenant's settings version (one row per tenant).
const VERSIONS: &str = "config_versions";
/// The kernel table of tenant config values.
const VALUES: &str = "config_values";
/// The `entity` of a settings refusal `record.stale` (the records' shape, not a blueprint).
pub const SETTINGS_ENTITY: &str = "settings";
/// Trail actions of a settings change: a tenant value set, or removed.
const SET: &str = "settings.set";
const UNSET: &str = "settings.unset";

/// Which layer a key's effective value comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingSource {
    Platform,
    Pack,
    Tenant,
}

impl SettingSource {
    pub fn as_str(self) -> &'static str {
        match self {
            SettingSource::Platform => "platform",
            SettingSource::Pack => "pack",
            SettingSource::Tenant => "tenant",
        }
    }
}

/// One key of the settings document.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingItem {
    pub key: String,
    /// The key's declared type (`int`, `time_zone`, ...).
    pub ty: &'static str,
    /// The i18n key of its label (the edge resolves it in the caller's locale).
    pub label: String,
    pub value: serde_json::Value,
    pub source: SettingSource,
    /// What the key falls back to without a tenant value: the pack value, else the platform value, else the
    /// declared default.
    pub default: serde_json::Value,
    /// Effective bounds of a tenant value: the declared ones, the maximum lowered to the platform value for a
    /// `ceiling` key.
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub options: Vec<String>,
    pub can_edit: bool,
    /// A duration's unit (`seconds`, `minutes`, `hours`, `days`): the value counts in it (G-PCL-30); none for any
    /// other key.
    pub unit: Option<&'static str>,
    /// Two of the agency's groups that can both apply and give the key different values in today's tree (a unit
    /// moved since the publish), else empty (ADR 011).
    pub ambiguous: Vec<String>,
    /// The key's groups that name a unit the tree no longer has: they hold nowhere.
    pub units_gone: Vec<String>,
}

/// Every tenant-settable key in registry order, and the version of the tenant's values.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsDoc {
    pub items: Vec<SettingItem>,
    pub version: i64,
}

/// A change of the tenant's settings: the version it was computed from, and per key the new value (`None`:
/// remove the tenant value).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SettingsChange {
    pub version: i64,
    pub values: BTreeMap<String, Option<serde_json::Value>>,
    /// Why, for the audit log; without one the log names the changed keys.
    pub reason: Option<String>,
    /// The values the admin confirmed by name, per key: a key declared `confirm` takes no new value without it
    /// (ADR 041).
    pub confirmed: Confirmed,
}

/// Values confirmed by name, per key.
pub type Confirmed = BTreeMap<String, Vec<String>>;

/// The texts of a list value.
fn texts(v: Option<&serde_json::Value>) -> Vec<&str> {
    let list = v.and_then(|v| v.as_array()).into_iter().flatten();
    list.filter_map(|x| x.as_str()).collect()
}

impl Kernel {
    /// The declared keys a tenant may set, in registry order.
    pub(crate) fn tenant_keys(&self) -> Result<Vec<&KeyDecl>, KernelError> {
        let cfg = self
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("no manifest: settings are off".into()))?;
        Ok(cfg
            .registry
            .iter()
            .filter(|d| d.scopes.contains(&Scope::Tenant))
            .collect())
    }

    /// The Cedar decision on the tenant's `Settings` for this session's principal.
    pub(crate) fn settings_allowed(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        action: &str,
    ) -> Result<bool, KernelError> {
        let editors: Vec<String> = self
            .base_setting(ADMIN_ROLES.0)?
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r.as_str().map(String::from))
            .collect();
        Ok(s.engine.settings_allowed(
            ctx.tenant,
            ctx.actor,
            &s.principal,
            &editors,
            action,
            self.clock.now(ctx.tenant).timestamp(),
        ))
    }

    /// Effective bounds of a tenant value of `d`: a `ceiling` int key's maximum is the platform value at most.
    pub(crate) fn tenant_bounds(
        &self,
        d: &KeyDecl,
    ) -> Result<(Option<i64>, Option<i64>), KernelError> {
        let mut max = d.max;
        if d.ceiling
            && d.ty == KeyType::Int
            && let Some(top) = self.ceiling_of(&d.key)?.as_i64()
        {
            max = Some(max.map_or(top, |m| m.min(top)));
        }
        Ok((d.min, max))
    }

    /// The bounds a settings form offers: [`Kernel::tenant_bounds`], and for a safety key no value weaker than the
    /// platform's, which a save refuses with `config.weaker_than_platform` (rev5 #219). The save checks the plain
    /// bounds first, so its refusal still names the platform.
    pub(crate) fn shown_bounds(
        &self,
        d: &KeyDecl,
    ) -> Result<(Option<i64>, Option<i64>), KernelError> {
        let (mut min, mut max) = self.tenant_bounds(d)?;
        if let Some(s) = d.safety
            && d.ty == KeyType::Int
            && let Some(p) = self.ceiling_of(&d.key)?.as_i64()
        {
            match s {
                Safety::Lower => max = Some(max.map_or(p, |m| m.min(p))),
                Safety::Higher => min = Some(min.map_or(p, |m| m.max(p))),
            }
        }
        Ok((min, max))
    }

    /// A value of a safety key weaker than the platform value (or the default, when the platform sets none): no
    /// agency, group or unit value may relax what the platform holds (ADR 011, 26 Dec).
    pub(crate) fn weaker_than_platform(
        &self,
        d: &KeyDecl,
        v: &serde_json::Value,
    ) -> Result<Option<Reason>, KernelError> {
        let (Some(s), Some(x)) = (d.safety, v.as_i64()) else {
            return Ok(None);
        };
        let Some(limit) = self.ceiling_of(&d.key)?.as_i64() else {
            return Ok(None);
        };
        Ok((s.stricter(x, limit) != x).then(|| {
            Reason::new("config.weaker_than_platform")
                .with("key", d.key.as_str())
                .with("limit", limit)
        }))
    }

    /// [`Kernel::tenant_value_refusal_with`], of an agency that added no field.
    pub(crate) fn tenant_value_refusal(
        &self,
        key: &str,
        v: &serde_json::Value,
    ) -> Result<Option<Reason>, KernelError> {
        self.tenant_value_refusal_with(key, v, &OwnFields::default())
    }

    /// The refusal a tenant value `v` of `key` gets, if any. `own`: the fields the agency added, which its form rules
    /// may name.
    pub(crate) fn tenant_value_refusal_with(
        &self,
        key: &str,
        v: &serde_json::Value,
        own: &OwnFields,
    ) -> Result<Option<Reason>, KernelError> {
        let Some(d) = self.tenant_keys()?.into_iter().find(|d| d.key == key) else {
            // Unknown and declared-but-not-tenant keys answer the same.
            return Ok(Some(
                Reason::new("config.not_tenant_scoped").with("key", key),
            ));
        };
        // A secret key's tenant value lives only in the secret store, sealed (ADR 034 decision 3).
        if d.secret {
            return Ok(Some(Reason::new("settings.secret_key").with("key", key)));
        }
        let (min, max) = self.tenant_bounds(d)?;
        if d.ty == KeyType::Int
            && let Some(x) = v.as_i64()
            && (min.is_some_and(|lo| x < lo) || max.is_some_and(|hi| x > hi))
        {
            return Ok(Some(
                Reason::new("config.out_of_range")
                    .with("key", key)
                    .with("min", min)
                    .with("max", max),
            ));
        }
        if let Some(r) = self.weaker_than_platform(d, v)? {
            return Ok(Some(r));
        }
        if !d.accepts(v) {
            let code = match (d.ty, v.as_str()) {
                (KeyType::TimeZone, Some(_)) => "config.unknown_time_zone",
                _ => "config.bad_value",
            };
            return Ok(Some(Reason::new(code).with("key", key)));
        }
        let deep = match d.ty {
            KeyType::SpanSet => self.check_span_names(key, v),
            KeyType::ModuleSet => self.check_module_set(v),
            KeyType::FlowSet => self.check_flow_set(key, v),
            KeyType::FlowTiming => self.check_flow_timing(key, v),
            KeyType::MetricSet => self.check_own_metrics(v),
            KeyType::MetricGoals => self.check_metric_goals(v),
            KeyType::MessageTexts => self.check_message_texts(v),
            KeyType::MessageSet => self.check_message_set(v),
            KeyType::FormRuleSet => self.check_agency_rules(v, own),
            KeyType::MessageChannels => self.check_message_channels(v),
            KeyType::Palette => self.check_palette(v),
            _ => Ok(()),
        };
        match deep {
            Ok(()) => Ok(None),
            Err(KernelError::Invalid(r) | KernelError::Refused(r)) => Ok(Some(r)),
            Err(e) => Err(e),
        }
    }

    /// The names of a `span_set` value are no longer than a screen's label (`screens.label_max_length`), nor than the
    /// field of each record a create cascade names after one: a longer one would refuse every such create.
    pub(crate) fn check_span_names(
        &self,
        key: &str,
        v: &serde_json::Value,
    ) -> Result<(), KernelError> {
        let mut longest = self.limits.overlay.label_chars;
        for t in self.catalog.tables() {
            for c in &t.cascades {
                let Some(x) = c.create.as_ref().filter(|x| x.setting == key) else {
                    continue;
                };
                let made = t.relations.get(&c.relation).map(|r| r.table);
                let rules = made
                    .and_then(|n| self.catalog.table(n))
                    .and_then(|t| t.rules.get(x.name.as_str()));
                if let Some(max) = rules.and_then(|r| r.max_len) {
                    longest = longest.min(max as usize);
                }
            }
        }
        let fits = |s: &manifest::YearSpan| s.name.chars().count() <= longest;
        if !manifest::YearSpan::set_of(v).is_some_and(|set| set.iter().all(fits)) {
            return Err(KernelError::Invalid(
                Reason::new("config.bad_value").with("key", key),
            ));
        }
        Ok(())
    }

    /// The tenant's settings version, `(row id, version)`; no row yet is version 0. `lock`: the row is locked
    /// for this transaction (created first if missing, so two first writers serialize on it too).
    pub(crate) async fn settings_version(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        lock: bool,
    ) -> Result<(Option<Uuid>, i64), KernelError> {
        let t = self.internal(VERSIONS)?;
        if lock {
            let rec = Record::from([("version".to_string(), Value::Int(0))]);
            tx.query(&query::ignoring_duplicates(
                query::insert(t, tenant, &rec)?.0,
            ))
            .await?;
        }
        let mut q = query::select_list(
            t,
            tenant,
            &ListQuery::default().limit(1),
            &Residual::Always,
            self.limits.list,
        )?;
        if lock {
            q.sql.push_str(" FOR UPDATE");
        }
        let rows = tx.query(&q).await?;
        let Some(row) = rows.first() else {
            return Ok((None, 0));
        };
        let r = db::decode(t, row)?;
        match (r.get("id"), r.get("version")) {
            (Some(Value::Uuid(id)), Some(Value::Int(v))) => Ok((Some(*id), *v)),
            _ => Err(KernelError::Db("settings version".into())),
        }
    }

    /// One more on the tenant's settings version (any writer of a tenant value calls it once per unit of work).
    pub(crate) async fn bump_settings_version(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
    ) -> Result<i64, KernelError> {
        let (id, v) = self.settings_version(tx, tenant, true).await?;
        let id = id.ok_or_else(|| KernelError::Db("settings version row".into()))?;
        let next = v + 1;
        let set = Record::from([("version".to_string(), Value::Int(next))]);
        let t = self.internal(VERSIONS)?;
        tx.query(&query::update(t, tenant, id, &set, &Residual::Always)?)
            .await?;
        Ok(next)
    }

    /// The values `new` adds to `old` for a key declared `confirm` (none for any other key), or the refusal that
    /// names those `confirmed` does not hold.
    pub(crate) fn newly_confirmed(
        &self,
        key: &str,
        old: Option<&serde_json::Value>,
        new: Option<&serde_json::Value>,
        confirmed: &Confirmed,
    ) -> Result<Vec<String>, KernelError> {
        if !self.decl(key).is_ok_and(|(_, d)| d.confirm) {
            return Ok(vec![]);
        }
        let had = texts(old);
        let added: BTreeSet<&str> = texts(new)
            .into_iter()
            .filter(|x| !had.contains(x))
            .collect();
        let said = confirmed.get(key);
        let missing: Vec<&str> = added
            .iter()
            .filter(|x| !said.is_some_and(|c| c.iter().any(|y| y == *x)))
            .copied()
            .collect();
        if !missing.is_empty() {
            return Err(KernelError::Invalid(
                Reason::new("settings.confirm_needed")
                    .with("key", key)
                    .with("values", missing.join(", ")),
            ));
        }
        Ok(added.into_iter().map(String::from).collect())
    }

    /// Writes (`Some`) or removes (`None`) the tenant value of `key`, with a trail entry and what depends on the
    /// value brought up to it. Whether anything changed (a value equal to the stored one writes nothing). Every
    /// writer of a tenant value passes here, so none adds an unconfirmed value to a key declared `confirm`.
    pub(crate) async fn put_tenant_value(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        key: &str,
        value: Option<serde_json::Value>,
        why: &Why,
        confirmed: &Confirmed,
    ) -> Result<bool, KernelError> {
        let t = self.internal(VALUES)?;
        let old = self.tenant_value(&s.tx, ctx.tenant, key).await?;
        let before = old.as_ref().map(|(_, o)| o);
        let added = self.newly_confirmed(key, before, value.as_ref(), confirmed)?;
        let (id, action) = match (&old, &value) {
            (None, None) => return Ok(false),
            (Some((_, o)), Some(v)) if o == v => return Ok(false),
            (Some((id, _)), None) => {
                s.tx.query(&query::delete_by_id(t, ctx.tenant, *id)?)
                    .await?;
                (*id, UNSET)
            }
            (Some((id, _)), Some(v)) => {
                let set = Record::from([("value".to_string(), Value::Json(v.clone()))]);
                s.tx.query(&query::update(t, ctx.tenant, *id, &set, &Residual::Always)?)
                    .await?;
                (*id, SET)
            }
            (None, Some(v)) => {
                let rec = Record::from([
                    ("key".to_string(), Value::Text(key.to_string())),
                    ("value".to_string(), Value::Json(v.clone())),
                ]);
                let (b, id) = query::insert(t, ctx.tenant, &rec)?;
                s.tx.query(&b).await?;
                (id, SET)
            }
        };
        let secret = self.decl(key)?.1.secret;
        let (from, to) = (shown(secret, old.map(|(_, o)| o)), shown(secret, value));
        let json = |v: &Option<serde_json::Value>| {
            Value::Json(v.clone().unwrap_or(serde_json::Value::Null))
        };
        let mut inputs = Record::from([
            ("key".to_string(), Value::Text(key.to_string())),
            ("from".to_string(), json(&from)),
            ("to".to_string(), json(&to)),
        ]);
        // The entry names who confirmed (its actor) and what.
        if !added.is_empty() {
            inputs.insert("confirmed".to_string(), Value::Json(added.into()));
        }
        self.trail(&s.tx, ctx, t, id, action, None, None, Some(&inputs))
            .await?;
        self.audit(
            s,
            ctx,
            Change {
                action,
                object: key,
                from,
                to,
                why,
            },
        )
        .await?;
        // What depends on the value is brought up to it in the same transaction (automations: zone).
        self.on_tenant_setting(s, ctx, key).await?;
        Ok(true)
    }

    /// The document as this session sees it (the caller's view was checked).
    async fn settings_doc(
        &self,
        s: &Session,
        ctx: &RequestCtx,
    ) -> Result<SettingsDoc, KernelError> {
        let keys = self.tenant_keys()?;
        let t = self.internal(VALUES)?;
        // Only tenant-scoped keys are ever stored, one row each: the whole set fits one bounded read.
        if keys.len() >= self.limits.list.max as usize {
            return Err(KernelError::Config(
                "more tenant keys than one list reads".into(),
            ));
        }
        let q = ListQuery::default()
            .order("key", Dir::Asc)
            .limit(self.limits.list.max);
        let mut stored: BTreeMap<String, serde_json::Value> = BTreeMap::new();
        for row in
            s.tx.query(&query::select_list(
                t,
                ctx.tenant,
                &q,
                &Residual::Always,
                self.limits.list,
            )?)
            .await?
        {
            let r = db::decode(t, &row)?;
            if let (Some(Value::Text(k)), Some(Value::Json(v))) = (r.get("key"), r.get("value")) {
                stored.insert(k.clone(), v.clone());
            }
        }
        // What a change would be allowed: the Cedar `edit` decision and a tenant-wide admin (a site's coordinator
        // holds `edit` but every change of theirs is refused, so their form must not offer Save). A refusal is
        // `false`; a database error stays an error.
        let can_edit = self.settings_allowed(s, ctx, "edit")?
            && match self.require_tenant_wide(s, ctx).await {
                Ok(()) => true,
                Err(KernelError::Refused(_)) => false,
                Err(e) => return Err(e),
            };
        let mut items = vec![];
        let report = self.group_report(&s.tx, ctx.tenant).await?;
        for d in keys {
            // What a read returns (rev5 #219): a safety key's strictest level, not the stored value.
            let (value, source, base) = self.tenant_wide_value(d, stored.get(&d.key))?;
            let (min, max) = self.shown_bounds(d)?;
            // A secret key's value is never answered (none is tenant-scoped today; the rule holds for any).
            let hide = |v: serde_json::Value| if d.secret { serde_json::Value::Null } else { v };
            items.push(SettingItem {
                key: d.key.clone(),
                ty: d.ty.as_str(),
                label: d.label.clone(),
                value: hide(value),
                source,
                default: hide(base),
                min,
                max,
                // The roles of `role:id` entries are no choices of the list itself.
                options: if d.role_entries() {
                    vec![]
                } else {
                    d.allowed.clone()
                },
                can_edit,
                unit: d.unit.map(|u| u.as_str()),
                ambiguous: report.ambiguous.get(&d.key).cloned().unwrap_or_default(),
                units_gone: report.units_gone_of(&d.key),
            });
        }
        let (_, version) = self.settings_version(&s.tx, ctx.tenant, false).await?;
        Ok(SettingsDoc { items, version })
    }

    /// A tenant key's value outside any context, with its level and its base (what it falls back to without a tenant
    /// value). A safety key's is its strictest level, the read's own rule, not the precedence winner (ADR 011); on a
    /// tie the most specific level that sets it. The settings document and the explain answer both show this.
    pub(crate) fn tenant_wide_value(
        &self,
        d: &KeyDecl,
        stored: Option<&serde_json::Value>,
    ) -> Result<(serde_json::Value, SettingSource, serde_json::Value), KernelError> {
        let cfg = self
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("no manifest: settings are off".into()))?;
        let base = self.base_setting(&d.key)?;
        let platform = self.ceiling_of(&d.key)?;
        let pack_source = if cfg.pack.contains_key(&d.key) {
            SettingSource::Pack
        } else {
            SettingSource::Platform
        };
        let (value, source) = match (d.safety, stored) {
            (Some(safe), _) => {
                let mut levels = vec![(platform.clone(), SettingSource::Platform)];
                levels.push((base.clone(), pack_source));
                levels.extend(stored.map(|v| (v.clone(), SettingSource::Tenant)));
                let strictest = levels
                    .into_iter()
                    .filter_map(|(v, src)| Some((v.as_i64()?, src)))
                    .reduce(|a, b| if safe.stricter(a.0, b.0) == b.0 { b } else { a });
                strictest.map_or((base.clone(), pack_source), |(v, src)| (v.into(), src))
            }
            (None, Some(v)) => (d.capped(v.clone(), &platform), SettingSource::Tenant),
            (None, None) => (base.clone(), pack_source),
        };
        Ok((value, source, base))
    }

    /// `GET /v1/settings`: the caller must be allowed to view the tenant's settings.
    pub async fn settings(&self, ctx: &RequestCtx) -> PortResult<SettingsDoc> {
        Ok(self.k_settings(ctx).await?)
    }

    pub(crate) async fn k_settings(&self, ctx: &RequestCtx) -> Result<SettingsDoc, KernelError> {
        let s = self.open(ctx, false).await?;
        let r = async {
            if !self.settings_allowed(&s, ctx, "view")? {
                return Err(KernelError::Forbidden);
            }
            self.settings_doc(&s, ctx).await
        }
        .await;
        self.finish(s, r).await
    }

    /// `PATCH /v1/settings`: one unit of work; `dry_run` runs it and rolls it back, answering the document the
    /// change would give or exactly the refusal it would get.
    pub async fn change_settings(
        &self,
        ctx: &RequestCtx,
        change: SettingsChange,
        dry_run: bool,
    ) -> PortResult<SettingsDoc> {
        Ok(self.k_change_settings(ctx, &change, dry_run).await?)
    }

    pub(crate) async fn k_change_settings(
        &self,
        ctx: &RequestCtx,
        change: &SettingsChange,
        dry_run: bool,
    ) -> Result<SettingsDoc, KernelError> {
        unit!(self, ctx, !dry_run, |s| {
            self.change_settings_in(s, ctx, change).await
        })
    }

    async fn change_settings_in(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        change: &SettingsChange,
    ) -> Result<SettingsDoc, KernelError> {
        // Access first: nothing about the tenant's values or version is told to a caller who may not edit.
        if !self.settings_allowed(s, ctx, "edit")? {
            return Err(KernelError::Forbidden);
        }
        // Every key of the document is tenant-scoped: it holds for every org unit, so only an admin whose one
        // membership manages them all changes it (a site's coordinator would otherwise set it for every site).
        self.require_tenant_wide(s, ctx).await?;
        if change.values.is_empty() {
            return Err(KernelError::Invalid(Reason::new(
                "record.nothing_to_change",
            )));
        }
        let typed = change.reason.as_deref().map(Why::typed).transpose()?;
        let mut refusals = vec![];
        let own = self.own_fields_of(s, ctx, &change.values).await?;
        for (k, v) in &change.values {
            match v {
                Some(v) => refusals.extend(self.tenant_value_refusal_with(k, v, &own)?),
                // Removing needs the key to be tenant-scoped too.
                None if !self.tenant_keys()?.iter().any(|d| &d.key == k) => {
                    refusals.push(Reason::new("config.not_tenant_scoped").with("key", k.as_str()));
                }
                None if self.tenant_keys()?.iter().any(|d| &d.key == k && d.secret) => {
                    refusals.push(Reason::new("settings.secret_key").with("key", k.as_str()));
                }
                None => {}
            }
        }
        if let Some(r) = Reason::gather(refusals) {
            return Err(KernelError::Invalid(r));
        }
        let (_, current) = self.settings_version(&s.tx, ctx.tenant, true).await?;
        if current != change.version {
            return Err(KernelError::Refused(
                refused("record.stale")
                    .with("entity", SETTINGS_ENTITY)
                    .with("expected", change.version)
                    .with("current", current),
            ));
        }
        // After the version: a form opened before a colleague's change is stale, not refused (rev8 #291).
        self.member_check(&s.tx, ctx.tenant, &change.values).await?;
        let why = match typed {
            Some(w) => w,
            None => {
                let mut keys = vec![];
                for (k, v) in &change.values {
                    let old = self.tenant_value(&s.tx, ctx.tenant, k).await?;
                    if old.map(|(_, o)| o) != *v {
                        keys.push(k.as_str());
                    }
                }
                Why::generated(&keys)
            }
        };
        let mut changed = false;
        for (k, v) in &change.values {
            changed |= self
                .put_tenant_value(s, ctx, k, v.clone(), &why, &change.confirmed)
                .await?;
        }
        if changed {
            self.bump_settings_version(&s.tx, ctx.tenant).await?;
        }
        self.settings_doc(s, ctx).await
    }
}
