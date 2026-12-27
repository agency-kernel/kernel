//! The tenant secret store (ADR 034 decisions 1 and 3 to 6): the kernel table `tenant_secrets` under the tenant's
//! row-level security, one row per declared secret key, written and read only in the tenant's own session.
use chrono::{DateTime, Utc};
use kernel_api::{ListQuery, Op, PortResult, Reason, Record, RequestCtx, TenantId, Value};
use manifest::Scope;
use serde::Serialize;
use uuid::Uuid;

use super::{Keyring, SecretValue};
use crate::access::Residual;
use crate::db::tx::TenantTx;
use crate::platform::audit::{Change, Why, shown};
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError, Session, db, query};
use kernel_api::secrets::{OpenedSecrets, Secrets};

const TABLE: &str = "tenant_secrets";
const SET: &str = "secrets.set";
const UNSET: &str = "secrets.unset";

/// What a tenant admin sees of one declared secret: whether it is set, its version, who set it and when. Never
/// the value, its length, a part of it or a hash of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SecretState {
    pub name: String,
    /// The i18n key of its label (the edge resolves it).
    pub label: String,
    pub set: bool,
    pub version: Option<i64>,
    pub set_by: Option<Uuid>,
    pub set_at: Option<DateTime<Utc>>,
}

/// One stored row, sealed.
struct Row {
    id: Uuid,
    version: i64,
    sealed: String,
    key_id: String,
    set_by: Uuid,
    set_at: DateTime<Utc>,
}

/// The marker a change row holds in place of a value (ADR 029 item 4).
fn marker(present: bool) -> serde_json::Value {
    if present {
        serde_json::json!({ "secret": true })
    } else {
        serde_json::Value::Null
    }
}

impl Kernel {
    fn keyring(&self) -> Result<&Keyring, KernelError> {
        self.secrets
            .as_deref()
            .ok_or_else(|| KernelError::Refused(Reason::new("secrets.not_configured")))
    }

    /// The declared secret keys a tenant sets, in registry order.
    fn secret_names(&self) -> Result<Vec<(&str, &str)>, KernelError> {
        let cfg = self
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("no manifest: settings are off".into()))?;
        Ok(cfg
            .registry
            .iter()
            .filter(|d| d.secret && d.scopes.contains(&Scope::Tenant))
            .map(|d| (d.key.as_str(), d.label.as_str()))
            .collect())
    }

    /// The refusal for a name that is not a tenant secret key: undeclared, not secret, or not of tenant scope.
    fn secret_name_refusal(&self, name: &str) -> Result<Option<Reason>, KernelError> {
        let cfg = self
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("no manifest: settings are off".into()))?;
        Ok(match cfg.registry.iter().find(|d| d.key == name) {
            None => Some(Reason::new("secrets.unknown_name").with("name", name)),
            Some(d) if !d.secret => Some(Reason::new("secrets.not_secret").with("name", name)),
            Some(d) if !d.scopes.contains(&Scope::Tenant) => {
                Some(Reason::new("config.not_tenant_scoped").with("key", name))
            }
            Some(_) => None,
        })
    }

    async fn secret_row(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        name: &str,
    ) -> Result<Option<Row>, KernelError> {
        let t = self.internal(TABLE)?;
        let q = ListQuery::default()
            .filter("name", Op::Eq, Value::Text(name.to_string()))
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
        let bad = || KernelError::Db("tenant secret row".into());
        match (
            r.get("id"),
            r.get("version"),
            r.get("sealed"),
            r.get("key_id"),
            r.get("set_by"),
            r.get("set_at"),
        ) {
            (
                Some(Value::Uuid(id)),
                Some(Value::Int(version)),
                Some(Value::Text(sealed)),
                Some(Value::Text(key_id)),
                Some(Value::Uuid(set_by)),
                Some(Value::Time(set_at)),
            ) => Ok(Some(Row {
                id: *id,
                version: *version,
                sealed: sealed.clone(),
                key_id: key_id.clone(),
                set_by: *set_by,
                set_at: *set_at,
            })),
            _ => Err(bad()),
        }
    }

    fn state(name: &str, label: &str, row: Option<&Row>) -> SecretState {
        SecretState {
            name: name.to_string(),
            label: label.to_string(),
            set: row.is_some(),
            version: row.map(|r| r.version),
            set_by: row.map(|r| r.set_by),
            set_at: row.map(|r| r.set_at),
        }
    }

    /// The tenant's declared secrets and whether each is set (`GET /v1/settings/secrets`): the settings readers.
    pub async fn secrets(&self, ctx: &RequestCtx) -> PortResult<Vec<SecretState>> {
        let s = self.open(ctx, false).await?;
        let r = async {
            if !self.settings_allowed(&s, ctx, "view")? {
                return Err(KernelError::Forbidden);
            }
            let mut out = vec![];
            for (name, label) in self.secret_names()? {
                let row = self.secret_row(&s.tx, ctx.tenant, name).await?;
                out.push(Self::state(name, label, row.as_ref()));
            }
            Ok(out)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Access, then the name, for a write: the settings editors, a tenant-wide admin acting for themself.
    async fn secret_write_allowed(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        name: &str,
    ) -> Result<(), KernelError> {
        if !self.settings_allowed(s, ctx, "edit")? {
            return Err(KernelError::Forbidden);
        }
        self.require_tenant_wide(s, ctx).await?;
        if let Some(r) = self.secret_name_refusal(name)? {
            return Err(KernelError::Invalid(r));
        }
        Ok(())
    }

    /// Sets or replaces a tenant secret (`PUT /v1/settings/secrets/{name}`). A replace is a new version; the old
    /// value is not kept. The change row holds the secret marker, never the value.
    pub async fn set_secret(
        &self,
        ctx: &RequestCtx,
        name: &str,
        value: SecretValue,
    ) -> PortResult<SecretState> {
        self.change_secret(ctx, name, value, None).await
    }

    /// [`Kernel::set_secret`] with the person's words for the audit log (ADR 029 item 4).
    pub async fn change_secret(
        &self,
        ctx: &RequestCtx,
        name: &str,
        value: SecretValue,
        reason: Option<&str>,
    ) -> PortResult<SecretState> {
        Ok(unit!(self, ctx, true, |s| {
            self.set_secret_in(s, ctx, name, &value, reason).await
        })?)
    }

    async fn set_secret_in(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        name: &str,
        value: &SecretValue,
        reason: Option<&str>,
    ) -> Result<SecretState, KernelError> {
        // The connection a secret serves is written in the same order as its PUT (ADR 037, rev7 #70).
        crate::connections::lock(&s.tx, ctx.tenant).await?;
        self.secret_write_allowed(s, ctx, name).await?;
        if value.expose().is_empty() {
            return Err(KernelError::Invalid(
                Reason::new("field.missing").with("field", "value"),
            ));
        }
        let max = self.limits.secret_bytes;
        if value.expose().len() > max {
            return Err(KernelError::Invalid(
                Reason::new("secrets.too_long")
                    .with("name", name)
                    .with("max", max),
            ));
        }
        let why = Why::given(reason, name)?;
        let said = value.expose().trim();
        if reason.is_some_and(|r| !said.is_empty() && r.contains(said)) {
            return Err(KernelError::Invalid(
                Reason::new("secrets.value_in_reason").with("name", name),
            ));
        }
        let keys = self.keyring()?;
        let t = self.internal(TABLE)?;
        let old = self.secret_row(&s.tx, ctx.tenant, name).await?;
        let version = old.as_ref().map_or(1, |r| r.version + 1);
        let (sealed, key_id) = keys.seal(ctx.tenant, name, version, value)?;
        let at = self.clock.now(ctx.tenant);
        let mut rec = Record::from([
            ("version".to_string(), Value::Int(version)),
            ("sealed".to_string(), Value::Text(sealed)),
            ("key_id".to_string(), Value::Text(key_id)),
            ("set_by".to_string(), Value::Uuid(ctx.actor.0)),
            ("set_at".to_string(), Value::Time(at)),
        ]);
        let id = match &old {
            Some(r) => {
                s.tx.query(&query::update(
                    t,
                    ctx.tenant,
                    r.id,
                    &rec,
                    &Residual::Always,
                )?)
                .await?;
                r.id
            }
            None => {
                rec.insert("name".to_string(), Value::Text(name.to_string()));
                let (b, id) = query::insert(t, ctx.tenant, &rec)?;
                s.tx.query(&b).await?;
                id
            }
        };
        let inputs = Record::from([
            ("key".to_string(), Value::Text(name.to_string())),
            ("version".to_string(), Value::Int(version)),
            ("from".to_string(), Value::Json(marker(old.is_some()))),
            ("to".to_string(), Value::Json(marker(true))),
        ]);
        self.trail(&s.tx, ctx, t, id, SET, None, None, Some(&inputs))
            .await?;
        self.audit_secret(s, ctx, SET, name, (old.is_some(), true), &why)
            .await?;
        self.connection_secret_changed(&s.tx, ctx, name).await?;
        let label = self.decl(name)?.1.label.clone();
        let row = self.secret_row(&s.tx, ctx.tenant, name).await?;
        Ok(Self::state(name, &label, row.as_ref()))
    }

    /// Deletes a tenant secret (`DELETE /v1/settings/secrets/{name}`): false when it was not set. The reason is the
    /// person's words for the audit log.
    pub async fn delete_secret(
        &self,
        ctx: &RequestCtx,
        name: &str,
        reason: Option<&str>,
    ) -> PortResult<bool> {
        Ok(unit!(self, ctx, true, |s| {
            self.delete_secret_in(s, ctx, name, reason).await
        })?)
    }

    async fn delete_secret_in(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        name: &str,
        reason: Option<&str>,
    ) -> Result<bool, KernelError> {
        // The connection a secret serves is written in the same order as its PUT (ADR 037, rev7 #70).
        crate::connections::lock(&s.tx, ctx.tenant).await?;
        self.secret_write_allowed(s, ctx, name).await?;
        let why = Why::given(reason, name)?;
        let t = self.internal(TABLE)?;
        let Some(old) = self.secret_row(&s.tx, ctx.tenant, name).await? else {
            return Ok(false);
        };
        s.tx.query(&query::delete_by_id(t, ctx.tenant, old.id)?)
            .await?;
        let inputs = Record::from([
            ("key".to_string(), Value::Text(name.to_string())),
            ("version".to_string(), Value::Int(old.version)),
            ("from".to_string(), Value::Json(marker(true))),
            ("to".to_string(), Value::Json(marker(false))),
        ]);
        self.trail(&s.tx, ctx, t, old.id, UNSET, None, None, Some(&inputs))
            .await?;
        self.audit_secret(s, ctx, UNSET, name, (true, false), &why)
            .await?;
        self.connection_secret_changed(&s.tx, ctx, name).await?;
        Ok(true)
    }

    /// The audit row of a secret's change (ADR 029 item 4): whether there was one and is one, never the value.
    async fn audit_secret(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        action: &str,
        name: &str,
        (was, is): (bool, bool),
        why: &Why,
    ) -> Result<(), KernelError> {
        let held = |set: bool| shown(true, set.then_some(serde_json::Value::Null));
        let change = Change {
            action,
            object: name,
            from: held(was),
            to: held(is),
            why,
        };
        self.audit(s, ctx, change).await
    }

    /// Deletes the tenant's secrets `names` in the caller's transaction, with their change rows: a credential follows
    /// its address (ADR 037 decision 3), so a connection's write that names a provider or changes where its
    /// credential goes drops what was stored for it. The caller has checked the settings door. The count deleted.
    pub(crate) async fn drop_secrets_in(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        names: &[&str],
        why: &Why,
    ) -> Result<usize, KernelError> {
        let tx = &s.tx;
        let t = self.internal(TABLE)?;
        let mut n = 0;
        for name in names {
            let Some(old) = self.secret_row(tx, ctx.tenant, name).await? else {
                continue;
            };
            tx.query(&query::delete_by_id(t, ctx.tenant, old.id)?)
                .await?;
            let inputs = Record::from([
                ("key".to_string(), Value::Text(name.to_string())),
                ("version".to_string(), Value::Int(old.version)),
                ("from".to_string(), Value::Json(marker(true))),
                ("to".to_string(), Value::Json(marker(false))),
            ]);
            self.trail(tx, ctx, t, old.id, UNSET, None, None, Some(&inputs))
                .await?;
            self.audit_secret(s, ctx, UNSET, name, (true, false), why)
                .await?;
            n += 1;
        }
        Ok(n)
    }

    /// The secrets `names`, opened in the caller's transaction for one test of the connection they serve (ADR 037
    /// decision 3), or a refusal naming each one that is not set. The caller has checked the settings door; the
    /// adapter's test is the only reader.
    pub(crate) async fn open_for_test(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        names: &[&str],
    ) -> Result<OpenedSecrets, KernelError> {
        let (mut opened, mut missing) = (vec![], vec![]);
        for name in names {
            let row = self.secret_row(tx, tenant, name).await?;
            match (self.secrets.as_deref(), row) {
                (Some(keys), Some(r)) => {
                    let v = keys.open(tenant, name, r.version, &r.key_id, &r.sealed)?;
                    opened.push((name.to_string(), v));
                }
                _ => missing.push(Reason::new("connection.missing_secret").with("key", *name)),
            }
        }
        match Reason::gather(missing) {
            Some(r) => Err(KernelError::Refused(r)),
            None => Ok(OpenedSecrets::new(opened)),
        }
    }

    /// The value of the tenant's secret `name`, for the adapter that sends with it, at the moment it sends (ADR 034
    /// decision 5). Opened in the tenant's own session (row-level security) and bound to the tenant, the name and
    /// the version (associated data): `None` when it is not set or no key is configured, an error when it does not
    /// open. No edge route calls this (fitness `secret_for_callers`).
    pub async fn secret_for(
        &self,
        ctx: &RequestCtx,
        name: &str,
    ) -> PortResult<Option<SecretValue>> {
        let s = self.open(ctx, false).await?;
        let r = async {
            if let Some(r) = self.secret_name_refusal(name)? {
                return Err(KernelError::Invalid(r));
            }
            let Some(keys) = self.secrets.as_deref() else {
                return Ok(None);
            };
            let Some(row) = self.secret_row(&s.tx, ctx.tenant, name).await? else {
                return Ok(None);
            };
            keys.open(ctx.tenant, name, row.version, &row.key_id, &row.sealed)
                .map(Some)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }
}

/// The port adapters read through (they depend on `kernel-api` only).
impl Secrets for Kernel {
    async fn secret_for(&self, ctx: &RequestCtx, name: &str) -> PortResult<Option<SecretValue>> {
        Kernel::secret_for(self, ctx, name).await
    }
}
