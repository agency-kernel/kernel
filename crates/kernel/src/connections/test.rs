//! What an admin does about a connection's health (ADR 037 decision 3): test it, and clear the failure it shows.
//! Both behind the settings door, for a tenant-wide admin acting for themself. The provider is asked outside any
//! transaction, by the test its adapter gives; the answer counts only for the version that was tested.
use std::collections::BTreeMap;

use kernel_api::messaging::Environment;
use kernel_api::secrets::OpenedSecrets;
use kernel_api::{ConfigKey, PortResult, Reason, Record, RequestCtx, TenantId, Value};
use uuid::Uuid;

use super::store::{Row, TABLE};
use super::{Connection, ConnectionState, ConnectionTester, ConnectionView, Outcome, Trial};
use crate::access::Residual;
use crate::db::tx::TenantTx;
use crate::languages::DEFAULT_LANGUAGE;
use crate::messaging::TEST_RECIPIENTS;
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError, Session, query};

const CLEAR: &str = "connections.clear_failure";

/// What a test found, and the connection it left.
#[derive(Debug, Clone, PartialEq)]
pub struct ConnectionTest {
    pub connection: ConnectionView,
    /// `None`: the provider accepted the account.
    pub failure: Option<String>,
}

impl Kernel {
    /// The kind and the tenant's connection for it, under the connections lock, once the caller may change it.
    async fn connection_to_change(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        kind: &str,
    ) -> Result<(manifest::ConnectionKind, Row), KernelError> {
        super::lock(&s.tx, ctx.tenant).await?;
        if !self.settings_allowed(s, ctx, "edit")? {
            return Err(KernelError::Forbidden);
        }
        self.require_tenant_wide(s, ctx).await?;
        let k = self.known_kind(kind)?;
        let row = self.connection_row(&s.tx, ctx.tenant, kind).await?;
        let row = row.ok_or_else(|| KernelError::Refused(Reason::new("connection.none_chosen")))?;
        Ok((k, row))
    }

    pub(super) fn known_kind(&self, kind: &str) -> Result<manifest::ConnectionKind, KernelError> {
        let k = self.kinds()?.iter().find(|k| k.id == kind).cloned();
        k.ok_or_else(|| {
            KernelError::Invalid(Reason::new("connection.unknown_kind").with("kind", kind))
        })
    }

    /// Asks the provider whether it accepts the tenant's account (`POST /v1/settings/connections/{kind}/test`). A
    /// success turns a `testing` or `failing` connection `on`; a failure is kept as its reason. One changed while the
    /// provider answered keeps nothing of it and is refused: `connection.changed`.
    pub async fn test_connection(
        &self,
        ctx: &RequestCtx,
        kind: &str,
    ) -> PortResult<ConnectionTest> {
        let live = self.environment(ctx.tenant).await? == Environment::Production;
        let (tester, connection, secrets, trial) = unit!(self, ctx, true, |s| {
            self.connection_to_test(s, ctx, kind, live).await
        })?;
        let outcome = tester.test(&connection, &secrets, trial.as_ref()).await;
        drop(secrets);
        let failure = match &outcome {
            Outcome::Succeeded => None,
            Outcome::Failed(r) => Some(r.code.clone()),
        };
        let connection = unit!(self, ctx, true, |s| {
            self.keep_test(s, ctx, &connection, &outcome).await
        })?;
        Ok(ConnectionTest {
            connection,
            failure,
        })
    }

    async fn connection_to_test(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        kind: &str,
        live: bool,
    ) -> Result<
        (
            &dyn ConnectionTester,
            Connection,
            OpenedSecrets,
            Option<Trial>,
        ),
        KernelError,
    > {
        let (_, row) = self.connection_to_change(s, ctx, kind).await?;
        if row.state == ConnectionState::Off {
            return Err(KernelError::Refused(Reason::new("connection.switched_off")));
        }
        let tester = self.testers.iter().find(|t| t.provider() == row.provider);
        let (Some(tester), Some(p)) = (tester, self.provider(&row.provider)) else {
            return Err(KernelError::Refused(Reason::new("connection.no_test")));
        };
        let secrets = self.open_for_test(&s.tx, ctx.tenant, p.secrets).await?;
        let trial = match tester.sends() {
            None => None,
            // The rule of every other message: a real one leaves for a production agency only.
            Some(_) if !live => {
                return Err(KernelError::Refused(Reason::new(
                    "messaging.live_outside_production",
                )));
            }
            Some(reads) => Some(self.trial_in(&s.tx, ctx.tenant, reads).await?),
        };
        Ok((tester.as_ref(), row.connection(kind), secrets, trial))
    }

    /// The test message of the tenant, for people it named itself: with none, nothing is asked of the provider.
    async fn trial_in(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        reads: &[ConfigKey],
    ) -> Result<Trial, KernelError> {
        let to = self.setting_in(tx, tenant, TEST_RECIPIENTS).await?;
        if to.as_array().is_none_or(Vec::is_empty) {
            return Err(KernelError::Refused(Reason::new(
                "connection.no_test_recipient",
            )));
        }
        let mut settings = BTreeMap::new();
        for key in reads {
            settings.insert(key.0, self.setting_in(tx, tenant, *key).await?);
        }
        let language = self.setting_in(tx, tenant, DEFAULT_LANGUAGE).await?;
        let language = language.as_str().unwrap_or_default();
        let say = |what: &str| {
            let of = self.config.as_ref().and_then(|c| c.trial_texts.get(what));
            let own = of.and_then(|t| t.get(language).or_else(|| t.values().next()));
            own.cloned().unwrap_or_default()
        };
        Ok(Trial {
            key: format!("connection-test/{}", Uuid::new_v4()),
            subject: say("subject"),
            text: say("text"),
            settings,
        })
    }

    async fn keep_test(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        tested: &Connection,
        outcome: &Outcome,
    ) -> Result<ConnectionView, KernelError> {
        let kind = &tested.kind;
        self.report_in(&s.tx, ctx, kind, tested.version, outcome, true)
            .await?;
        // Still under the lock the report took.
        let row = self.connection_row(&s.tx, ctx.tenant, kind).await?;
        let row = row.filter(|r| r.version == tested.version && r.state != ConnectionState::Off);
        let row = row.ok_or_else(|| KernelError::Refused(Reason::new("connection.changed")))?;
        self.view_in(&s.tx, ctx.tenant, &self.known_kind(kind)?, Some(&row))
            .await
    }

    /// Takes the failure an admin has read off the connection
    /// (`POST /v1/settings/connections/{kind}/clear-failure`). Its state stays: only the provider's answer brings a
    /// `failing` one back `on`. The change row keeps the code.
    pub async fn clear_connection_failure(
        &self,
        ctx: &RequestCtx,
        kind: &str,
    ) -> PortResult<ConnectionView> {
        Ok(unit!(self, ctx, true, |s| {
            self.clear_failure_in(s, ctx, kind).await
        })?)
    }

    async fn clear_failure_in(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        kind: &str,
    ) -> Result<ConnectionView, KernelError> {
        let (k, mut row) = self.connection_to_change(s, ctx, kind).await?;
        if let Some(code) = row.last_failure.take() {
            let t = self.internal(TABLE)?;
            let rec = Record::from([("last_failure".to_string(), Value::Null)]);
            let u = query::update(t, ctx.tenant, row.id, &rec, &Residual::Always)?;
            s.tx.query(&u).await?;
            let inputs = Record::from([
                ("kind".to_string(), Value::Text(kind.to_string())),
                ("version".to_string(), Value::Int(row.version)),
                ("failure".to_string(), Value::Text(code)),
            ]);
            let state = Some(row.state.as_str().to_string());
            self.trail(
                &s.tx,
                ctx,
                t,
                row.id,
                CLEAR,
                state.clone(),
                state,
                Some(&inputs),
            )
            .await?;
        }
        self.view_in(&s.tx, ctx.tenant, &k, Some(&row)).await
    }
}
