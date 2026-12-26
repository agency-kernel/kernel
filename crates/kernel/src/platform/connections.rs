//! Every tenant's provider connections as the operators see them (ADR 037 decision 3, ADR 029): which provider serves
//! which kind, its state and the coded reason of its last failure. State only: a connection's settings, its secrets,
//! who changed it, what was sent and to whom are not part of the answer.
use std::collections::BTreeMap;

use kernel_api::connections::ConnectionState;
use kernel_api::{ListQuery, PortResult, TenantId, Utc, Value};

use super::tenants::TenantItem;
use super::{Operator, access};
use crate::access::Residual;
use crate::{Kernel, KernelError, db, query};

const TABLE: &str = "tenant_connections";

/// One connection's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionHealth {
    pub provider: String,
    pub state: ConnectionState,
    /// `connection.<word>`, declared by the adapters: never a provider's own text.
    pub last_failure: Option<String>,
    pub changed_at: chrono::DateTime<Utc>,
}

/// A tenant's connections by kind; `None` when its database did not answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenantHealth {
    pub tenant: TenantItem,
    /// Or why its database gave no answer: for the server's log, not for the page.
    pub connections: Result<BTreeMap<String, ConnectionHealth>, String>,
}

impl Kernel {
    /// Every tenant with the state of its connections, by the tenant's name, suspended ones too.
    pub async fn provider_health(&self, by: &Operator) -> PortResult<Vec<TenantHealth>> {
        by.require(access::VIEW, access::HEALTH)?;
        // One tenant's database being down is what this list is read for: it never hides the others.
        let all = self.across_tenants(|t| self.connection_health(t)).await?;
        let health = |(tenant, r): (_, Result<_, KernelError>)| TenantHealth {
            tenant,
            connections: r.map_err(|e| e.to_string()),
        };
        Ok(all.into_iter().map(health).collect())
    }

    async fn connection_health(
        &self,
        tenant: TenantId,
    ) -> Result<BTreeMap<String, ConnectionHealth>, KernelError> {
        let t = self.internal(TABLE)?;
        let q = ListQuery::default().limit(self.limits.list.max);
        let built = query::select_list(t, tenant, &q, &Residual::Always, self.limits.list)?;
        let tx = self.begin_as_operator(tenant, false).await?;
        let rows = tx.query(&built).await?;
        tx.commit().await?;
        let bad = || KernelError::Db("tenant connection row".into());
        let mut out = BTreeMap::new();
        for row in &rows {
            let r = db::decode(t, row)?;
            let text = |k: &str| match r.get(k) {
                Some(Value::Text(s)) => Some(s.clone()),
                _ => None,
            };
            let Some(Value::Time(changed_at)) = r.get("changed_at") else {
                return Err(bad());
            };
            let provider = text("provider").ok_or_else(bad)?;
            let Some(Value::Json(settings)) = r.get("settings") else {
                return Err(bad());
            };
            let state = text("state")
                .and_then(|s| ConnectionState::parse(&s))
                .ok_or_else(bad)?;
            let health = ConnectionHealth {
                // As its own tenant sees it: `off` while a yes is missing.
                state: if self.unconfirmed(&provider, settings) {
                    ConnectionState::Off
                } else {
                    state
                },
                provider,
                last_failure: text("last_failure"),
                changed_at: *changed_at,
            };
            out.insert(text("kind").ok_or_else(bad)?, health);
        }
        Ok(out)
    }
}
