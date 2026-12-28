//! Settings explained (ADR 029 item 7, console "settings" page): for every key the tenant may set, where its
//! effective value comes from. Each level's value (platform, pack, the pack's targeted values, tenant), the
//! ceiling a `ceiling` key's pack and tenant values are held to, the effective range or allowed values, and how
//! many org units of the tenant override it.
//!
//! Same access as `GET /v1/settings` (the Cedar `view` decision on the tenant's `Settings`) and the same keys (those
//! whose scopes hold `tenant`). A secret key never carries a value at any level: every value field is `null` and its
//! targeted values are dropped, only its shape (type, bounds, options, levels set) is answered. Reads run in the
//! caller's tenant transaction through the tenant-bound query builder, so RLS holds underneath.
use std::collections::BTreeMap;

use kernel_api::{Dir, ListQuery, PortResult, RecordId, RequestCtx, Value};
use manifest::{KeyDecl, Scope};
use serde_json::{Value as J, json};

use crate::access::Residual;
use crate::settings::SettingSource;
use crate::targets::{ReadIn, Trace};
use crate::{Kernel, KernelError, Session, db, org_scope, query};

/// The kernel table of tenant config values.
const VALUES: &str = "config_values";

/// One key, explained.
#[derive(Debug, Clone, PartialEq)]
pub struct ExplainItem {
    pub key: String,
    /// The key's declared type (`int`, `time_zone`, ...).
    pub ty: &'static str,
    /// The i18n key of its label.
    pub label: String,
    /// Declared secret: every value below is `null`.
    pub secret: bool,
    /// A new value of this list is confirmed by name when it is set (ADR 041).
    pub confirm: bool,
    /// Each value is `option=name`, with an option of `options`.
    pub pairs: bool,
    /// The effective tenant-level value (what `GET /v1/settings` answers) and the level it comes from.
    pub value: J,
    pub source: SettingSource,
    /// The declared default.
    pub default: J,
    /// The platform value, when the platform sets one.
    pub platform: Option<J>,
    /// The pack's value without a condition, when it sets one.
    pub pack: Option<J>,
    /// The pack's values under a condition: `{ "when": { <dimension>: <value or roles> }, "value": ... }`.
    pub targeted: Vec<J>,
    /// The tenant's own value, when it sets one (as stored: a `ceiling` key's is held to the ceiling in `value`).
    pub tenant: Option<J>,
    /// For a `ceiling` key: the platform value (or default) no pack or tenant value may exceed.
    pub ceiling: Option<J>,
    /// Effective bounds of a tenant value (the maximum lowered to the ceiling).
    pub min: Option<i64>,
    pub max: Option<i64>,
    /// The allowed values of a closed text key.
    pub options: Vec<String>,
    /// How many org units of the tenant set their own value (0 for a key without the `org_unit` scope).
    pub org_unit_overrides: i64,
    /// The agency's groups that set the key: `{ group, label, when, value }` (ADR 011, 26 Dec). A read in a
    /// context takes the value of the group that holds there.
    pub groups: Vec<J>,
    /// A safety key's stricter direction (`lower` or `higher`): its `value` is the strictest level, and `source`
    /// says which; in a context, every group that holds is one more value of which the strictest is read.
    pub safety: Option<&'static str>,
    /// Two groups that can both apply and give the key different values in today's tree (a unit moved since the
    /// publish): a read where both hold fails closed, and the next publish is refused until one changes.
    pub ambiguous: Vec<String>,
    /// The key's groups that name a unit the tree no longer has: they hold nowhere.
    pub units_gone: Vec<String>,
    /// For the explain answer of one record only: the key's read for that record, `{value, level, group, applied}`
    /// (`level: group, group: <id>` when a group gave it; for a safety key every value that applied, the taken one
    /// marked), or `{refused: {code, params}}` when the read fails closed. None on the tenant-wide answer and for a
    /// secret key.
    pub in_record: Option<J>,
    pub can_edit: bool,
}

/// Every tenant-settable key in registry order, and the version of the tenant's values.
#[derive(Debug, Clone, PartialEq)]
pub struct ExplainDoc {
    pub items: Vec<ExplainItem>,
    pub version: i64,
}

/// A targeted value as the answer shows it.
fn targeted_json(t: &manifest::TargetedValue) -> J {
    let mut when = serde_json::Map::new();
    for (d, v) in t.applies_when.conditions() {
        let k = d.as_str().to_string();
        if d == kernel_api::targets::Dimension::Audience {
            if let J::Array(a) = when.entry(k).or_insert_with(|| json!([])) {
                a.push(json!(v));
            }
        } else {
            when.insert(k, json!(v));
        }
    }
    json!({ "when": when, "value": t.value })
}

fn trace_json(t: &Trace) -> J {
    let applied: Vec<J> = t
        .applied
        .iter()
        .map(|a| json!({ "level": a.level, "group": a.group, "value": a.value }))
        .collect();
    json!({ "value": t.value, "level": t.level, "group": t.group, "applied": applied })
}

impl Kernel {
    /// `GET /v1/settings/explain`: the caller must be allowed to view the tenant's settings.
    pub async fn settings_explain(&self, ctx: &RequestCtx) -> PortResult<ExplainDoc> {
        Ok(self.k_settings_explain(ctx).await?)
    }

    /// `GET /v1/settings/explain?entity=&id=`: the answer above, and per key the read for that record, which the
    /// caller must be able to read (else not found). The targets are the record's and the principal's, as for
    /// [`kernel_api::Settings::setting_for_record`], never the request's (ADR 011).
    pub async fn settings_explain_for_record(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
    ) -> PortResult<ExplainDoc> {
        // One read session for the whole answer: the report (groups, `ambiguous`, `units_gone`), the record and every
        // key's read see one state, never a publish or a unit move between two of them.
        let s = self.open(ctx, false).await?;
        let r = async {
            if !self.settings_allowed(&s, ctx, "view")? {
                return Err(KernelError::Forbidden);
            }
            let mut d = self.explain_doc(&s, ctx).await?;
            let rec = self.s_stored_row(&s, ctx, entity, id).await?;
            let rt = self.record_targets(entity, &rec)?;
            let on = ReadIn {
                tx: &s.tx,
                roles: &s.principal.roles,
            };
            for x in d.items.iter_mut().filter(|x| !x.secret) {
                let read = match self.record_targets_of_key(&x.key, &rt) {
                    Ok(t) => self.k_setting_traced(ctx, &x.key, &t, Some(on)).await,
                    Err(e) => Err(e),
                };
                x.in_record = Some(match read {
                    Ok(tr) => trace_json(&tr),
                    Err(KernelError::Invalid(r)) => {
                        json!({ "refused": { "code": r.code, "params": r.params } })
                    }
                    Err(e) => return Err(e),
                });
            }
            Ok(d)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    pub(crate) async fn k_settings_explain(
        &self,
        ctx: &RequestCtx,
    ) -> Result<ExplainDoc, KernelError> {
        let s = self.open(ctx, false).await?;
        let r = async {
            if !self.settings_allowed(&s, ctx, "view")? {
                return Err(KernelError::Forbidden);
            }
            self.explain_doc(&s, ctx).await
        }
        .await;
        self.finish(s, r).await
    }

    /// The tenant's stored values by key (only tenant-scoped keys are ever stored, one row each).
    async fn stored_tenant_values(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        keys: usize,
    ) -> Result<BTreeMap<String, J>, KernelError> {
        let t = self.internal(VALUES)?;
        if keys >= self.limits.list.max as usize {
            return Err(KernelError::Config(
                "more tenant keys than one list reads".into(),
            ));
        }
        let q = ListQuery::default()
            .order("key", Dir::Asc)
            .limit(self.limits.list.max);
        let mut out = BTreeMap::new();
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
                out.insert(k.clone(), v.clone());
            }
        }
        Ok(out)
    }

    /// Org units of the tenant with their own value, per key (one grouped count).
    async fn org_unit_override_counts(
        &self,
        s: &Session,
        ctx: &RequestCtx,
    ) -> Result<BTreeMap<String, i64>, KernelError> {
        let t = self.internal(org_scope::TABLE)?;
        let q = query::count_grouped_of(
            t,
            ctx.tenant,
            &ListQuery::default(),
            None,
            &Residual::Always,
            "key",
            &[],
            &[],
            None,
        )?;
        let mut out = BTreeMap::new();
        for row in s.tx.query(&q).await? {
            out.insert(
                row.get::<_, Option<String>>(0).unwrap_or_default(),
                row.get::<_, i64>(1),
            );
        }
        Ok(out)
    }

    async fn explain_doc(&self, s: &Session, ctx: &RequestCtx) -> Result<ExplainDoc, KernelError> {
        let cfg = self
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("no manifest: settings are off".into()))?;
        let keys: Vec<&KeyDecl> = cfg
            .registry
            .iter()
            .filter(|d| d.scopes.contains(&Scope::Tenant))
            .collect();
        let stored = self.stored_tenant_values(s, ctx, keys.len()).await?;
        let units = self.org_unit_override_counts(s, ctx).await?;
        let report = self.group_report(&s.tx, ctx.tenant).await?;
        // The same rule as the settings document: the Cedar `edit` decision and a tenant-wide admin.
        let can_edit = self.settings_allowed(s, ctx, "edit")?
            && match self.require_tenant_wide(s, ctx).await {
                Ok(()) => true,
                Err(KernelError::Refused(_)) => false,
                Err(e) => return Err(e),
            };
        let mut items = vec![];
        for d in keys {
            let tenant = stored.get(&d.key).cloned();
            // What a read returns, as the settings document shows it (rev5 #219).
            let (value, source, _) = self.tenant_wide_value(d, tenant.as_ref())?;
            let (min, max) = self.shown_bounds(d)?;
            let ceiling = d.ceiling.then(|| self.ceiling_of(&d.key)).transpose()?;
            let item = ExplainItem {
                key: d.key.clone(),
                ty: d.ty.as_str(),
                label: d.label.clone(),
                secret: d.secret,
                confirm: d.confirm,
                pairs: d.pairs,
                value,
                source,
                default: d.default.clone(),
                platform: cfg.platform.get(&d.key).cloned(),
                pack: cfg.pack.get(&d.key).cloned(),
                targeted: cfg
                    .targeted
                    .iter()
                    .filter(|t| t.key == d.key)
                    .map(targeted_json)
                    .collect(),
                tenant: stored.get(&d.key).cloned(),
                ceiling,
                min,
                max,
                options: d.allowed.clone(),
                org_unit_overrides: if d.scopes.contains(&Scope::OrgUnit) {
                    units.get(&d.key).copied().unwrap_or(0)
                } else {
                    0
                },
                can_edit,
                groups: report.values_of(&d.key),
                safety: d.safety.map(|x| match x {
                    manifest::Safety::Lower => "lower",
                    manifest::Safety::Higher => "higher",
                }),
                ambiguous: report.ambiguous.get(&d.key).cloned().unwrap_or_default(),
                units_gone: report.units_gone_of(&d.key),
                in_record: None,
            };
            items.push(if d.secret { hide_values(item) } else { item });
        }
        let (_, version) = self.settings_version(&s.tx, ctx.tenant, false).await?;
        Ok(ExplainDoc { items, version })
    }
}

/// A secret key's item without any value at any level (the source and the shape stay).
fn hide_values(mut x: ExplainItem) -> ExplainItem {
    x.value = J::Null;
    x.default = J::Null;
    x.platform = None;
    x.pack = None;
    x.tenant = None;
    x.ceiling = None;
    x.targeted.clear();
    x.groups.clear();
    x
}
