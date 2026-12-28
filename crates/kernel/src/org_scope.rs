//! The org-unit level of declared config (ADR 011, ADR 024 scope `org_unit`): values set at a unit of the tenant's
//! org tree, read for a unit along its own branch of the org closure.
//!
//! Walls (tier 1): every read and write runs in the caller's tenant transaction (RLS and the bound `$1` tenant
//! predicate); a read follows the closure *up* from the unit asked for (its ancestors and itself), never down or
//! across, so a sibling's or a child's value never answers; a value is written only for a unit the tenant's
//! closure holds, by an admin, for a key that declares the `org_unit` scope, within the key's type and bounds; a
//! `ceiling` key's unit value is held to the platform value like a tenant value.
use kernel_api::{
    ConfigKey, ListQuery, Op, PortResult, Reason, Record, RequestCtx, TenantId, Value,
    targets::Targets,
};
use manifest::{Inherit, KeyDecl, KeyType, Scope};
use uuid::Uuid;

use crate::access::Residual;
use crate::db::tx::TenantTx;
use crate::db::{self, Param};
use crate::error::refused;
use crate::platform::audit::{Change, Why, shown};
use crate::query::{self, Built};
use crate::{Kernel, KernelError};

pub(crate) const TABLE: &str = "org_unit_config_values";

/// Values of one key set on the branch of `$2` (the unit and its ancestors), nearest first: a unit with more
/// ancestors is deeper. `$3` is the key.
pub(crate) const BRANCH_VALUES: &str = "SELECT v.tenant_id, v.id, v.org_unit_id, v.key, v.value \
     FROM org_unit_config_values v, org_closure c \
     WHERE v.tenant_id = $1 AND c.tenant_id = $1 AND c.descendant = $2 AND c.ancestor = v.org_unit_id AND v.key = $3 \
     ORDER BY (SELECT count(*) FROM org_closure d WHERE d.tenant_id = $1 AND d.descendant = v.org_unit_id) DESC, v.org_unit_id";

/// Is `$2` a unit of this tenant's tree (its own closure row)?
pub(crate) const UNIT_EXISTS: &str =
    "SELECT 1 FROM org_closure WHERE tenant_id = $1 AND ancestor = $2 AND descendant = $2";

/// Fixed statements of this module (lint test).
pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![BRANCH_VALUES, UNIT_EXISTS]
}

pub(crate) fn fixed(tenant: TenantId, sql: &str, rest: Vec<Param>) -> Built {
    let mut params = vec![Param::Uuid(tenant.0)];
    params.extend(rest);
    Built {
        sql: sql.to_string(),
        params,
    }
}

/// `below` (the tenant level's effective value) combined with every unit value of a `union` key: each date or
/// text once, sorted.
fn union(
    d: &KeyDecl,
    below: serde_json::Value,
    units: Vec<serde_json::Value>,
) -> serde_json::Value {
    let mut all = std::collections::BTreeSet::new();
    for v in std::iter::once(below).chain(units) {
        if let serde_json::Value::Array(a) = v {
            all.extend(a.into_iter().filter_map(|x| x.as_str().map(String::from)));
        }
    }
    debug_assert!(matches!(d.ty, KeyType::DateList | KeyType::TextList));
    serde_json::Value::Array(all.into_iter().map(serde_json::Value::String).collect())
}

impl Kernel {
    /// Unit values of `key` on the branch of `unit`, nearest first.
    async fn branch_values(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        key: &str,
        unit: Uuid,
    ) -> Result<Vec<serde_json::Value>, KernelError> {
        let t = self.internal(TABLE)?;
        let rows = tx
            .query(&fixed(
                tenant,
                BRANCH_VALUES,
                vec![Param::Uuid(unit), Param::Text(key.to_string())],
            ))
            .await?;
        rows.iter()
            .map(|row| match db::decode(t, row)?.remove("value") {
                Some(Value::Json(v)) => Ok(v),
                _ => Err(KernelError::Db("org unit config value".into())),
            })
            .collect()
    }

    /// `Settings::setting_at`: the unit level over the tenant level and below.
    pub(crate) async fn k_setting_at(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        unit: Uuid,
    ) -> Result<serde_json::Value, KernelError> {
        let (_, d) = self.decl(key.0)?;
        let below = self.k_setting(ctx, key).await?;
        if !d.scopes.contains(&Scope::OrgUnit) {
            return Ok(below);
        }
        let tx = self.begin(ctx.tenant, false).await?;
        let found = self.branch_values(&tx, ctx.tenant, key.0, unit).await;
        let _ = tx.commit().await;
        self.at_unit(key, below, found?)
    }

    /// [`Kernel::k_setting_at`] in a transaction already open for `ctx`'s tenant.
    pub(crate) async fn setting_at_in(
        &self,
        tx: &TenantTx,
        ctx: &RequestCtx,
        key: ConfigKey,
        unit: Uuid,
    ) -> Result<serde_json::Value, KernelError> {
        let (_, d) = self.decl(key.0)?;
        let none = Targets::default();
        let below = self.setting_for_in(tx, ctx, key, &none).await?;
        if !d.scopes.contains(&Scope::OrgUnit) {
            return Ok(below);
        }
        let found = self.branch_values(tx, ctx.tenant, key.0, unit).await?;
        self.at_unit(key, below, found)
    }

    /// `below`, the value of the tenant level, with those `found` on a unit's branch over it, nearest first.
    fn at_unit(
        &self,
        key: ConfigKey,
        below: serde_json::Value,
        found: Vec<serde_json::Value>,
    ) -> Result<serde_json::Value, KernelError> {
        let (_, d) = self.decl(key.0)?;
        // A safety key: the strictest of the unit's, every unit above it's and the level below (itself the strictest
        // of the tenant's values, the pack's and the platform's), whatever the nearest (rev5 #219).
        if let Some(s) = d.safety {
            return self.strictest(key.0, s, &found, below);
        }
        Ok(match d.inherit {
            Inherit::Nearest => match found.into_iter().next() {
                Some(v) => d.capped(v, &self.ceiling_of(key.0)?),
                None => below,
            },
            Inherit::Union => union(d, below, found),
        })
    }

    /// Sets the value of a declared key at one org unit of the caller's tenant (admin roles only; the key must
    /// allow the `org_unit` scope). A unit the tenant's tree does not hold is `config.unknown_org_unit` (404),
    /// whether or not another tenant has it.
    pub async fn set_org_unit_setting(
        &self,
        ctx: &RequestCtx,
        key: &str,
        unit: Uuid,
        value: serde_json::Value,
    ) -> PortResult<()> {
        Ok(self.k_set_org_unit_setting(ctx, key, unit, value).await?)
    }

    pub(crate) async fn k_set_org_unit_setting(
        &self,
        ctx: &RequestCtx,
        key: &str,
        unit: Uuid,
        value: serde_json::Value,
    ) -> Result<(), KernelError> {
        let (_, d) = self.decl(key)?;
        if !d.scopes.contains(&Scope::OrgUnit) {
            return Err(KernelError::Refused(
                refused("config.scope_not_allowed")
                    .with("key", key)
                    .with("scope", Scope::OrgUnit.as_str()),
            ));
        }
        if !d.accepts(&value) {
            return Err(KernelError::Invalid(
                Reason::new("config.bad_value").with("key", key),
            ));
        }
        if let Some(r) = self.weaker_than_platform(d, &value)? {
            return Err(KernelError::Invalid(r));
        }
        let s = self.open(ctx, true).await?;
        let r = async {
            self.require_admin(&s)?;
            let known =
                s.tx.query(&fixed(ctx.tenant, UNIT_EXISTS, vec![Param::Uuid(unit)]))
                    .await?;
            if known.is_empty() {
                return Err(KernelError::Invalid(
                    Reason::new("config.unknown_org_unit").with("unit", unit.to_string()),
                ));
            }
            let t = self.internal(TABLE)?;
            let q = ListQuery::default()
                .filter("key", Op::Eq, Value::Text(key.to_string()))
                .filter("org_unit_id", Op::Eq, Value::Uuid(unit))
                .limit(1);
            let rows =
                s.tx.query(&query::select_list(
                    t,
                    ctx.tenant,
                    &q,
                    &Residual::Always,
                    self.limits.list,
                )?)
                .await?;
            let set = Record::from([("value".to_string(), Value::Json(value.clone()))]);
            let old = rows.first().map(|row| db::decode(t, row)).transpose()?;
            let from = old.as_ref().and_then(|r| match r.get("value") {
                Some(Value::Json(v)) => Some(v.clone()),
                _ => None,
            });
            match &old {
                Some(r) => {
                    let Some(Value::Uuid(id)) = r.get("id") else {
                        return Err(KernelError::Db("org unit config value".into()));
                    };
                    s.tx.query(&query::update(t, ctx.tenant, *id, &set, &Residual::Always)?)
                        .await?;
                }
                None => {
                    let mut rec = set;
                    rec.insert("id".into(), Value::Uuid(Uuid::now_v7()));
                    rec.insert("key".into(), Value::Text(key.to_string()));
                    rec.insert("org_unit_id".into(), Value::Uuid(unit));
                    s.tx.query(&query::insert(t, ctx.tenant, &rec)?.0).await?;
                }
            }
            self.audit(
                &s,
                ctx,
                Change {
                    action: "settings.set_for_unit",
                    object: &format!("{key} {unit}"),
                    from: shown(d.secret, from),
                    to: shown(d.secret, Some(value)),
                    why: &Why::generated(&[key]),
                },
            )
            .await
        }
        .await;
        self.finish(s, r).await
    }
}
