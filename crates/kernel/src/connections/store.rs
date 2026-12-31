//! The connection store (ADR 037 decisions 1 to 3): one `tenant_connections` row per tenant and kind, under the
//! tenant's row-level security. The settings door writes it (`PUT /v1/settings/connections/{kind}`); adapters read
//! it and report through the port. Every rule of the state is here: a change a test must prove gives a new version
//! in `testing`; naming a provider, or changing where its credential goes, deletes that provider's secrets in the
//! same transaction.
use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use kernel_api::connections::{Connections, host};
use kernel_api::{ListQuery, Op, PortResult, Reason, Record, RequestCtx, TenantId, Value};
use serde::Serialize;
use uuid::Uuid;

use super::{Connection, ConnectionState, Outcome, ProviderDecl, SettingType, SettingValue};
use crate::access::Residual;
use crate::db::tx::TenantTx;
use crate::platform::audit::{Change, Why};
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError, Session, db, query};

pub(super) const TABLE: &str = "tenant_connections";
const PUT: &str = "connections.put";
const REPORT: &str = "connections.outcome";
/// The longest failure code kept.
const CODE_MAX: usize = 64;

/// A failure code an adapter may report: `connection.<word>`, short, letters, digits and `_` only. Provider text
/// (it may echo a credential) never fits it (ADR 037 decision 2).
fn code_only(c: &str) -> bool {
    c.len() <= CODE_MAX
        && c.strip_prefix("connection.").is_some_and(|w| {
            !w.is_empty()
                && w.chars()
                    .all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '_')
        })
}

/// What a tenant admin writes for one kind: the provider, its settings (never a secret) and `off`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionPut {
    pub provider: String,
    pub settings: BTreeMap<String, SettingValue>,
    /// `Some(true)` stops sending, `Some(false)` lifts it (back in `testing`); `None` keeps it as it is.
    pub off: Option<bool>,
}

/// A setting of `provider` that is a confirmation, and its words by language.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Confirm {
    pub provider: String,
    pub setting: String,
    pub texts: BTreeMap<String, String>,
}

/// What the settings readers see of one declared kind: its connection, if any, and the providers they may choose.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConnectionView {
    pub kind: String,
    /// The i18n key of the kind's name (the edge resolves it).
    pub label: String,
    pub recipients: bool,
    pub providers: Vec<String>,
    /// What each of those asks: its settings and keys.
    pub offers: Vec<super::Offer>,
    /// What an admin must confirm before one of those providers is used.
    pub confirm: Vec<Confirm>,
    /// For each of those that writes messages from templates of its own: the messages it has none for yet.
    pub templates: Vec<super::TemplatesLeft>,
    pub provider: Option<String>,
    pub state: Option<&'static str>,
    pub version: Option<i64>,
    pub settings: BTreeMap<String, serde_json::Value>,
    pub last_failure: Option<String>,
    pub changed_by: Option<Uuid>,
    pub changed_at: Option<DateTime<Utc>>,
}

/// One stored row.
#[derive(Debug, Clone)]
pub(super) struct Row {
    pub(super) id: Uuid,
    pub(super) provider: String,
    /// As it is used: off while its provider's confirmation is missing.
    pub(super) state: ConnectionState,
    /// Somebody switched it off.
    switched_off: bool,
    settings: BTreeMap<String, SettingValue>,
    pub(super) version: i64,
    proven: bool,
    pub(super) last_failure: Option<String>,
    changed_by: Uuid,
    changed_at: DateTime<Utc>,
}

fn to_json(v: &SettingValue) -> serde_json::Value {
    match v {
        SettingValue::Text(s) => serde_json::Value::String(s.clone()),
        SettingValue::Int(i) => serde_json::Value::from(*i),
        SettingValue::Bool(b) => serde_json::Value::Bool(*b),
    }
}

fn from_json(v: &serde_json::Value) -> Option<SettingValue> {
    Some(match v {
        serde_json::Value::String(s) => SettingValue::Text(s.clone()),
        serde_json::Value::Bool(b) => SettingValue::Bool(*b),
        serde_json::Value::Number(n) => SettingValue::Int(n.as_i64()?),
        _ => return None,
    })
}

fn settings_json(s: &BTreeMap<String, SettingValue>) -> serde_json::Value {
    serde_json::Value::Object(s.iter().map(|(k, v)| (k.clone(), to_json(v))).collect())
}

impl Row {
    pub(super) fn connection(&self, kind: &str) -> Connection {
        Connection {
            kind: kind.to_string(),
            provider: self.provider.clone(),
            state: self.state,
            version: self.version,
            settings: self.settings.clone(),
        }
    }
}

impl Kernel {
    pub(super) fn kinds(&self) -> Result<&[manifest::ConnectionKind], KernelError> {
        Ok(&self
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("no manifest: settings are off".into()))?
            .connection_kinds)
    }

    pub(super) fn provider(&self, id: &str) -> Option<&ProviderDecl> {
        self.providers.iter().find(|p| p.id == id)
    }

    /// Does `provider` ask for a yes that `settings`, a stored connection's, does not hold? Such a connection is `off`
    /// for every reader, whatever its row says: a provider may gain a confirmation after agencies connected it.
    pub(crate) fn unconfirmed(&self, provider: &str, settings: &serde_json::Value) -> bool {
        self.provider(provider).is_some_and(|p| {
            p.settings
                .iter()
                .filter(|d| d.ty == SettingType::Confirmed)
                .any(|d| settings.get(d.name) != Some(&serde_json::Value::Bool(true)))
        })
    }

    async fn connection_rows(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        kind: Option<&str>,
    ) -> Result<Vec<(String, Row)>, KernelError> {
        let t = self.internal(TABLE)?;
        let mut q = ListQuery::default().limit(self.limits.list.max);
        if let Some(k) = kind {
            q = q.filter("kind", Op::Eq, Value::Text(k.to_string()));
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
        let bad = || KernelError::Db("tenant connection row".into());
        let mut out = vec![];
        for row in &rows {
            let r = db::decode(t, row)?;
            let text = |k: &str| match r.get(k) {
                Some(Value::Text(s)) => Ok(s.clone()),
                _ => Err(bad()),
            };
            let settings = match r.get("settings") {
                Some(Value::Json(serde_json::Value::Object(m))) => m
                    .iter()
                    .map(|(k, v)| from_json(v).map(|v| (k.clone(), v)).ok_or_else(bad))
                    .collect::<Result<_, _>>()?,
                _ => return Err(bad()),
            };
            let provider = text("provider")?;
            let stored = ConnectionState::parse(&text("state")?).ok_or_else(bad)?;
            let unconfirmed = self.unconfirmed(&provider, &settings_json(&settings));
            let row = match (
                r.get("id"),
                r.get("version"),
                r.get("proven"),
                r.get("changed_by"),
                r.get("changed_at"),
            ) {
                (
                    Some(Value::Uuid(id)),
                    Some(Value::Int(version)),
                    Some(Value::Bool(proven)),
                    Some(Value::Uuid(by)),
                    Some(Value::Time(at)),
                ) => Row {
                    id: *id,
                    switched_off: stored == ConnectionState::Off,
                    state: if unconfirmed {
                        ConnectionState::Off
                    } else {
                        stored
                    },
                    provider,
                    settings,
                    version: *version,
                    proven: *proven,
                    last_failure: text("last_failure").ok(),
                    changed_by: *by,
                    changed_at: *at,
                },
                _ => return Err(bad()),
            };
            out.push((text("kind")?, row));
        }
        Ok(out)
    }

    pub(super) async fn connection_row(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        kind: &str,
    ) -> Result<Option<Row>, KernelError> {
        Ok(self
            .connection_rows(tx, tenant, Some(kind))
            .await?
            .into_iter()
            .next()
            .map(|(_, r)| r))
    }

    pub(super) fn view(&self, k: &manifest::ConnectionKind, row: Option<&Row>) -> ConnectionView {
        ConnectionView {
            kind: k.id.clone(),
            label: k.label.clone(),
            recipients: k.recipients,
            providers: self
                .providers
                .iter()
                .filter(|p| p.kind == k.id)
                .map(|p| p.id.to_string())
                .collect(),
            offers: self
                .providers
                .iter()
                .filter(|p| p.kind == k.id)
                .map(|p| self.offer(p))
                .collect(),
            confirm: self
                .providers
                .iter()
                .filter(|p| p.kind == k.id)
                .flat_map(|p| p.settings.iter().map(move |d| (p, d)))
                .filter(|(_, d)| d.ty == SettingType::Confirmed)
                .map(|(p, d)| Confirm {
                    provider: p.id.to_string(),
                    setting: d.name.to_string(),
                    texts: self
                        .config
                        .as_ref()
                        .and_then(|c| c.confirm_texts.get(d.name).cloned())
                        .unwrap_or_default(),
                })
                .collect(),
            templates: vec![],
            provider: row.map(|r| r.provider.clone()),
            state: row.map(|r| r.state.as_str()),
            version: row.map(|r| r.version),
            settings: row
                .map(|r| {
                    r.settings
                        .iter()
                        .map(|(k, v)| (k.clone(), to_json(v)))
                        .collect()
                })
                .unwrap_or_default(),
            last_failure: row.and_then(|r| r.last_failure.clone()),
            changed_by: row.map(|r| r.changed_by),
            changed_at: row.map(|r| r.changed_at),
        }
    }

    /// Every declared kind with its connection (`GET /v1/settings/connections`): the settings readers.
    pub async fn connection_views(&self, ctx: &RequestCtx) -> PortResult<Vec<ConnectionView>> {
        let s = self.open(ctx, false).await?;
        let r = async {
            if !self.settings_allowed(&s, ctx, "view")? {
                return Err(KernelError::Forbidden);
            }
            let rows: BTreeMap<String, Row> = self
                .connection_rows(&s.tx, ctx.tenant, None)
                .await?
                .into_iter()
                .collect();
            let mut out = vec![];
            for k in self.kinds()? {
                out.push(self.view_in(&s.tx, ctx.tenant, k, rows.get(&k.id)).await?);
            }
            Ok(out)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Every refusal of `put` for a provider of `kind`, in check order: the provider, then each setting (unknown, a
    /// secret key, the wrong type, a private host, then a required one missing). `off`: it leaves the connection off,
    /// which never waits for a yes.
    fn put_refusals(
        &self,
        kind: &str,
        put: &ConnectionPut,
        off: bool,
    ) -> Result<Vec<Reason>, KernelError> {
        let Some(p) = self.provider(&put.provider).filter(|p| p.kind == kind) else {
            return Ok(vec![
                Reason::new("connection.unknown_provider")
                    .with("kind", kind)
                    .with("provider", put.provider.as_str()),
            ]);
        };
        let registry = &self
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("no manifest: settings are off".into()))?
            .registry;
        let mut out = vec![];
        for (name, v) in &put.settings {
            let r = |code: &str| Reason::new(code).with("setting", name.as_str());
            if registry.iter().any(|d| &d.key == name && d.secret) {
                out.push(Reason::new("settings.secret_key").with("key", name.as_str()));
                continue;
            }
            let Some(d) = p.settings.iter().find(|d| d.name == name) else {
                out.push(r("connection.unknown_setting"));
                continue;
            };
            match (d.ty, v) {
                (SettingType::Host, SettingValue::Text(h)) if host::refused(h) => {
                    out.push(r("connection.private_host"));
                }
                (SettingType::Text | SettingType::Host, SettingValue::Text(_))
                | (SettingType::Int, SettingValue::Int(_))
                | (SettingType::Bool | SettingType::Confirmed, SettingValue::Bool(_)) => {}
                _ => out.push(r("connection.bad_setting")),
            }
        }
        for d in p.settings {
            let yes = put.settings.get(d.name) == Some(&SettingValue::Bool(true));
            if !off && d.ty == SettingType::Confirmed && !yes {
                out.push(Reason::new("connection.not_confirmed").with("setting", d.name));
            }
        }
        let asked = |d: &&super::SettingDecl| d.required && d.ty != SettingType::Confirmed;
        for d in p.settings.iter().filter(asked) {
            if !put.settings.contains_key(d.name) {
                out.push(Reason::new("connection.missing_setting").with("setting", d.name));
            }
        }
        Ok(out)
    }

    /// Creates or changes the tenant's connection for `kind` (`PUT /v1/settings/connections/{kind}`): the settings
    /// editors, a tenant-wide admin acting for themself.
    pub async fn put_connection(
        &self,
        ctx: &RequestCtx,
        kind: &str,
        put: ConnectionPut,
    ) -> PortResult<ConnectionView> {
        self.change_connection(ctx, kind, put, None).await
    }

    /// [`Kernel::put_connection`] with the person's words for the audit log (ADR 029 item 4).
    pub async fn change_connection(
        &self,
        ctx: &RequestCtx,
        kind: &str,
        put: ConnectionPut,
        reason: Option<&str>,
    ) -> PortResult<ConnectionView> {
        Ok(unit!(self, ctx, true, |s| {
            self.put_connection_in(s, ctx, kind, &put, reason).await
        })?)
    }

    async fn put_connection_in(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        kind: &str,
        put: &ConnectionPut,
        reason: Option<&str>,
    ) -> Result<ConnectionView, KernelError> {
        super::lock(&s.tx, ctx.tenant).await?;
        if !self.settings_allowed(s, ctx, "edit")? {
            return Err(KernelError::Forbidden);
        }
        self.require_tenant_wide(s, ctx).await?;
        let Some(k) = self.kinds()?.iter().find(|k| k.id == kind).cloned() else {
            return Err(KernelError::Invalid(
                Reason::new("connection.unknown_kind").with("kind", kind),
            ));
        };
        let object = format!("connections.{kind}");
        let why = Why::given(reason, &object)?;
        let old = self.connection_row(&s.tx, ctx.tenant, kind).await?;
        let was_off = old
            .as_ref()
            .is_some_and(|o| o.state == ConnectionState::Off);
        let off = put.off.unwrap_or(was_off);
        if let Some(r) = Reason::gather(self.put_refusals(kind, put, off)?) {
            return Err(KernelError::Invalid(r));
        }
        let p = *self.provider(&put.provider).ok_or(KernelError::NotFound)?;
        let t = self.internal(TABLE)?;
        // A credential follows its address (decision 3): naming a provider (a new connection or a move) deletes
        // what was stored for it, and on a move what was stored for the old one; a changed `routes_credential`
        // setting deletes the provider's secrets.
        let changed = |pred: fn(&super::SettingDecl) -> bool, o: &Row| {
            p.settings
                .iter()
                .filter(|d| pred(d))
                .any(|d| o.settings.get(d.name) != put.settings.get(d.name))
        };
        let (moved, routes, retest) = match &old {
            None => (true, false, false),
            Some(o) if o.provider != p.id => (true, false, false),
            Some(o) => (
                false,
                changed(|d| d.routes_credential, o),
                changed(|d| d.retest, o),
            ),
        };
        if moved || routes {
            self.drop_secrets_in(s, ctx, p.secrets, &why).await?;
        }
        if let Some(o) = old.as_ref().filter(|o| o.provider != p.id)
            && let Some(was) = self.provider(&o.provider)
        {
            self.drop_secrets_in(s, ctx, was.secrets, &why).await?;
        }
        let lifted = was_off && !off;
        let bump = moved || routes || retest || lifted;
        let (state, proven) = match &old {
            _ if off => (ConnectionState::Off, false),
            Some(o) if !bump => (o.state, o.proven),
            Some(o) if !moved && !lifted => (ConnectionState::Testing, o.proven),
            _ => (ConnectionState::Testing, false),
        };
        let version = match &old {
            None => 1,
            Some(o) if bump => o.version + 1,
            Some(o) => o.version,
        };
        // Held messages never outlive what proved the connection (ADR 037 decision 1): off, or another provider,
        // settles them in this transaction, under the tenant's connections lock. One that was off already may have
        // some: a connection reads as off without a PUT when its provider gains a confirmation.
        if old.is_some() && (off || was_off || moved) {
            let settled = if moved { "moved" } else { "off" };
            crate::messaging::held::settle_held(&s.tx, ctx.tenant, kind, settled).await?;
        }
        let at = self.clock.now(ctx.tenant);
        let mut rec = Record::from([
            ("provider".to_string(), Value::Text(p.id.to_string())),
            ("state".to_string(), Value::Text(state.as_str().to_string())),
            (
                "settings".to_string(),
                Value::Json(settings_json(&put.settings)),
            ),
            ("version".to_string(), Value::Int(version)),
            ("proven".to_string(), Value::Bool(proven)),
            ("changed_by".to_string(), Value::Uuid(ctx.actor.0)),
            ("changed_at".to_string(), Value::Time(at)),
        ]);
        if bump {
            rec.insert("last_failure".to_string(), Value::Null);
        }
        let id = match &old {
            Some(o) => {
                s.tx.query(&query::update(
                    t,
                    ctx.tenant,
                    o.id,
                    &rec,
                    &Residual::Always,
                )?)
                .await?;
                o.id
            }
            None => {
                rec.insert("kind".to_string(), Value::Text(kind.to_string()));
                let (b, id) = query::insert(t, ctx.tenant, &rec)?;
                s.tx.query(&b).await?;
                id
            }
        };
        let mut inputs = Record::from([
            ("kind".to_string(), Value::Text(kind.to_string())),
            ("provider".to_string(), Value::Text(p.id.to_string())),
            ("version".to_string(), Value::Int(version)),
            (
                "settings".to_string(),
                Value::Json(settings_json(&put.settings)),
            ),
        ]);
        // A yes is worth the words it was said to, which a later version of the pack may change.
        let words = self.config.as_ref().map(|c| &c.confirm_texts);
        let said: serde_json::Map<String, serde_json::Value> = p
            .settings
            .iter()
            .filter(|d| put.settings.get(d.name) == Some(&SettingValue::Bool(true)))
            .filter_map(|d| Some((d.name.to_string(), serde_json::json!(words?.get(d.name)?))))
            .collect();
        if !said.is_empty() {
            inputs.insert(
                "confirmed".to_string(),
                Value::Json(serde_json::Value::Object(said)),
            );
        }
        let from = old.as_ref().map(|o| o.state.as_str().to_string());
        self.trail(
            &s.tx,
            ctx,
            t,
            id,
            PUT,
            from,
            Some(state.as_str().to_string()),
            Some(&inputs),
        )
        .await?;
        // The names of the changed settings and not their values: operators read this log too (ADR 037 decision 3).
        let none = BTreeMap::new();
        let was = old.as_ref().map_or(&none, |o| &o.settings);
        let mut changed: Vec<&String> = was.keys().chain(put.settings.keys()).collect();
        changed.retain(|k| was.get(*k) != put.settings.get(*k));
        changed.sort_unstable();
        changed.dedup();
        let chosen =
            |provider: &str, off: bool| serde_json::json!({ "provider": provider, "off": off });
        let before = old.as_ref().map(|o| chosen(&o.provider, o.switched_off));
        let mut after = chosen(p.id, state == ConnectionState::Off);
        if before.as_ref() != Some(&after) || !changed.is_empty() {
            after["settings"] = serde_json::json!(changed);
            let change = Change {
                action: PUT,
                object: &object,
                from: before,
                to: Some(after),
                why: &why,
            };
            self.audit(s, ctx, change).await?;
        }
        let row = self.connection_row(&s.tx, ctx.tenant, kind).await?;
        self.view_in(&s.tx, ctx.tenant, &k, row.as_ref()).await
    }

    /// A secret `name` was set, replaced or deleted (ADR 037 decision 1): the connection whose provider reads it returns
    /// to `testing` with a new version (an `off` one stays off, with a new version), so none is `on` with a key nobody
    /// tested or with none, and a late answer about the old key is stale. In the secret's own transaction. (A
    /// connection's own write that drops its secrets moves its version itself; no two providers share a secret.)
    pub(crate) async fn connection_secret_changed(
        &self,
        tx: &TenantTx,
        ctx: &RequestCtx,
        name: &str,
    ) -> Result<(), KernelError> {
        let t = self.internal(TABLE)?;
        for (kind, o) in self.connection_rows(tx, ctx.tenant, None).await? {
            let reads = self
                .provider(&o.provider)
                .is_some_and(|p| p.secrets.contains(&name));
            if !reads {
                continue;
            }
            let state = match o.state {
                ConnectionState::Off => ConnectionState::Off,
                _ => ConnectionState::Testing,
            };
            let rec = Record::from([
                ("state".to_string(), Value::Text(state.as_str().to_string())),
                ("version".to_string(), Value::Int(o.version + 1)),
                ("last_failure".to_string(), Value::Null),
            ]);
            tx.query(&query::update(
                t,
                ctx.tenant,
                o.id,
                &rec,
                &Residual::Always,
            )?)
            .await?;
            let inputs = Record::from([
                ("kind".to_string(), Value::Text(kind)),
                ("secret".to_string(), Value::Text(name.to_string())),
                ("version".to_string(), Value::Int(o.version + 1)),
            ]);
            self.trail(
                tx,
                ctx,
                t,
                o.id,
                PUT,
                Some(o.state.as_str().to_string()),
                Some(state.as_str().to_string()),
                Some(&inputs),
            )
            .await?;
        }
        Ok(())
    }

    /// The tenant's connection for `kind`, for an adapter (the port). `None`: not connected.
    pub async fn connection(&self, ctx: &RequestCtx, kind: &str) -> PortResult<Option<Connection>> {
        let s = self.open(ctx, false).await?;
        let r = async {
            Ok(self
                .connection_row(&s.tx, ctx.tenant, kind)
                .await?
                .map(|r| r.connection(kind)))
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Every connection of the tenant, `off` included, for an adapter (the port).
    pub async fn connections(&self, ctx: &RequestCtx) -> PortResult<Vec<Connection>> {
        let s = self.open(ctx, false).await?;
        let r = async {
            Ok(self
                .connection_rows(&s.tx, ctx.tenant, None)
                .await?
                .into_iter()
                .map(|(k, r)| r.connection(&k))
                .collect())
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// What an adapter saw on `version` (the port). A report on another version than the current one changes
    /// nothing. A failure in `on` makes it `failing`; a failure in `testing` stays `testing`, with its reason; a
    /// success in `failing` brings it back to `on`. Only a successful test moves `testing` to `on`.
    pub async fn report_connection(
        &self,
        ctx: &RequestCtx,
        kind: &str,
        version: i64,
        outcome: Outcome,
    ) -> PortResult<()> {
        Ok(unit!(self, ctx, true, |s| {
            self.report_in(&s.tx, ctx, kind, version, &outcome, false)
                .await
        })?)
    }

    /// The outcome of a test of version `version` of the tenant's `kind` connection (ADR 037 decision 1): like a
    /// report, and a success also moves `testing` to `on`, which proves the connection and sends what was held
    /// for it. Called by the test route once a provider's tester has run.
    pub async fn connection_tested(
        &self,
        ctx: &RequestCtx,
        kind: &str,
        version: i64,
        outcome: Outcome,
    ) -> PortResult<()> {
        Ok(unit!(self, ctx, true, |s| {
            self.report_in(&s.tx, ctx, kind, version, &outcome, true)
                .await
        })?)
    }

    pub(super) async fn report_in(
        &self,
        tx: &TenantTx,
        ctx: &RequestCtx,
        kind: &str,
        version: i64,
        outcome: &Outcome,
        test: bool,
    ) -> Result<(), KernelError> {
        super::lock(tx, ctx.tenant).await?;
        let Some(o) = self.connection_row(tx, ctx.tenant, kind).await? else {
            return Err(KernelError::NotFound);
        };
        if o.version != version {
            return Ok(());
        }
        let (state, failure) = match (o.state, outcome) {
            (ConnectionState::On, Outcome::Failed(r)) => (ConnectionState::Failing, Some(r)),
            (ConnectionState::Testing | ConnectionState::Failing, Outcome::Failed(r)) => {
                (o.state, Some(r))
            }
            (ConnectionState::Failing, Outcome::Succeeded) => (ConnectionState::On, None),
            // Only a test moves `testing` to `on`: a send to a test recipient proves nothing about the others.
            (ConnectionState::Testing, Outcome::Succeeded) if test => (ConnectionState::On, None),
            _ => return Ok(()),
        };
        if let Some(r) = failure
            && !code_only(&r.code)
        {
            return Err(KernelError::Invalid(
                Reason::new("connection.undeclared_reason").with("code", r.code.as_str()),
            ));
        }
        let t = self.internal(TABLE)?;
        let mut rec = Record::from([
            ("state".to_string(), Value::Text(state.as_str().to_string())),
            (
                "last_failure".to_string(),
                failure.map_or(Value::Null, |r| Value::Text(r.code.clone())),
            ),
        ]);
        if state == ConnectionState::On {
            // Proven: `on` since it was created, moved to this provider or lifted from `off` (ADR 037).
            rec.insert("proven".to_string(), Value::Bool(true));
        }
        if o.state == ConnectionState::Testing && state == ConnectionState::On {
            // A successful test of the current version sends what was held for it.
            let now = self.clock.now(ctx.tenant);
            crate::messaging::held::release_held(tx, ctx.tenant, kind, now).await?;
        }
        tx.query(&query::update(
            t,
            ctx.tenant,
            o.id,
            &rec,
            &Residual::Always,
        )?)
        .await?;
        if state != o.state {
            let inputs = Record::from([
                ("kind".to_string(), Value::Text(kind.to_string())),
                ("version".to_string(), Value::Int(version)),
            ]);
            self.trail(
                tx,
                ctx,
                t,
                o.id,
                REPORT,
                Some(o.state.as_str().to_string()),
                Some(state.as_str().to_string()),
                Some(&inputs),
            )
            .await?;
        }
        Ok(())
    }
}

/// What the outbox reads of a channel's connection (ADR 037 decision 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Gate {
    pub(crate) state: ConnectionState,
    pub(crate) version: i64,
    pub(crate) proven: bool,
    /// Who carries the channel's messages; `None` when no adapter of this deployment declares it any more.
    pub(crate) provider: Option<&'static str>,
}

impl Gate {
    /// `on` and `failing` send to everyone: the connection has proven itself.
    pub(crate) fn open(&self) -> bool {
        matches!(self.state, ConnectionState::On | ConnectionState::Failing)
    }
}

impl Kernel {
    /// The connection that gates messaging `channel`, in the caller's transaction: `None` when the channel is not
    /// a declared kind that sends to people, or the tenant names no provider for it (then the outbox works as
    /// before: the deployment's adapter, capture by default).
    pub(crate) async fn connection_gate(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        channel: &str,
    ) -> Result<Option<Gate>, KernelError> {
        let gated = self.config.as_ref().is_some_and(|c| {
            c.connection_kinds
                .iter()
                .any(|k| k.id == channel && k.recipients)
        });
        if !gated {
            return Ok(None);
        }
        Ok(self
            .connection_row(tx, tenant, channel)
            .await?
            .map(|o| Gate {
                state: o.state,
                version: o.version,
                proven: o.proven,
                provider: self.provider(&o.provider).map(|p| p.id),
            }))
    }
}

/// The port adapters read and report through (they depend on `kernel-api` only).
impl Connections for Kernel {
    async fn connection(&self, ctx: &RequestCtx, kind: &str) -> PortResult<Option<Connection>> {
        Kernel::connection(self, ctx, kind).await
    }

    async fn connections(&self, ctx: &RequestCtx) -> PortResult<Vec<Connection>> {
        Kernel::connections(self, ctx).await
    }

    async fn report(
        &self,
        ctx: &RequestCtx,
        kind: &str,
        version: i64,
        outcome: Outcome,
    ) -> PortResult<()> {
        self.report_connection(ctx, kind, version, outcome).await
    }
}
