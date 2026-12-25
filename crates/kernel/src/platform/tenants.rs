//! The platform's tenants (ADR 029 item 2): the list with each one's metadata, and suspending or reopening one. Metadata
//! only: nothing here reads a tenant's records.
//!
//! - **The database suspends.** `tenant_ctx` reads `tenants.suspended_at` in every tenant transaction, so the next
//!   request, timer or send is refused whatever a server has cached. The answer is an unknown tenant's
//!   ([`KernelError::UnknownTenant`]), so a caller cannot tell the two apart.
//! - **One door past it**: [`Kernel::begin_as_operator`], for the operator's own log reader and for reopening.
//! - **The change and its audit row are one**, in the tenant's own database.
use kernel_api::messaging::Environment;
use kernel_api::{PortResult, TenantId, Utc};
use tokio_postgres::Row;
use uuid::Uuid;

use super::audit::Why;
use super::tx::PlatformTx;
use super::{Operator, access};
use crate::db::Param;
use crate::db::tx::TenantTx;
use crate::error::refused;
use crate::placement::Location;
use crate::query::Built;
use crate::{DbResult, Kernel, KernelError};

/// Emitted by `kernel::schema` after the operators table; the same text as the migration.
pub(crate) const TENANTS_SQL: &str = r#"-- Suspended tenants (ADR 029 item 2): no sign-in, read, write or send; all data is kept. The live row decides, inside
-- every tenant transaction, whatever a server has cached. It answers like an unknown tenant. The app role may set this one column and no other of `tenants`.
ALTER TABLE tenants ADD COLUMN IF NOT EXISTS suspended_at timestamptz;
GRANT UPDATE (suspended_at) ON tenants TO kernel_app;

-- The tenant context (0001) with one more question: is a suspended tenant let through? Only the platform operator's
-- own reads and the reopening ask for that.
CREATE OR REPLACE FUNCTION tenant_ctx_for(t uuid, write boolean, suspended_too boolean) RETURNS text
LANGUAGE plpgsql VOLATILE SECURITY INVOKER AS $$
DECLARE p record;
BEGIN
  PERFORM pg_catalog.set_config('app.tenant_id', t::text, true),
          pg_catalog.set_config('app.tenant_at', extract(epoch FROM pg_catalog.now())::text, true);
  IF write AND NOT pg_catalog.pg_try_advisory_xact_lock_shared(pg_catalog.hashtextextended(t::text, 0)) THEN
    RAISE EXCEPTION 'tenant % is being moved, retry', t USING ERRCODE = 'AP503';
  END IF;
  SELECT placement, schema_name, suspended_at INTO p FROM public.tenants WHERE id = t;
  IF NOT FOUND OR (p.suspended_at IS NOT NULL AND suspended_too IS NOT TRUE) THEN
    RAISE EXCEPTION 'unknown tenant' USING ERRCODE = 'AP404';
  END IF;
  IF write AND p.placement = 'moving' THEN
    RAISE EXCEPTION 'tenant % is being moved, retry', t USING ERRCODE = 'AP503';
  END IF;
  PERFORM pg_catalog.set_config('search_path', coalesce(pg_catalog.quote_ident(p.schema_name), 'public'), true);
  RETURN p.placement;
END $$;
REVOKE ALL ON FUNCTION tenant_ctx_for(uuid, boolean, boolean) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION tenant_ctx_for(uuid, boolean, boolean) TO kernel_app;

CREATE OR REPLACE FUNCTION tenant_ctx(t uuid, write boolean) RETURNS text
LANGUAGE plpgsql VOLATILE SECURITY INVOKER AS $$
BEGIN
  RETURN public.tenant_ctx_for(t, write, false);
END $$;
"#;

const LIST_TENANTS: &str =
    "SELECT id, name, environment, placement, suspended_at FROM public.tenants ORDER BY name, id";
/// Sets the state only when it changes, so the audit log gets one row per change.
const SET_SUSPENDED: &str = "UPDATE public.tenants SET suspended_at = CASE WHEN $2 THEN now() END \
     WHERE id = $1 AND (suspended_at IS NOT NULL) <> $2 RETURNING id";

pub(super) fn static_sql() -> [&'static str; 2] {
    [LIST_TENANTS, SET_SUSPENDED]
}

/// What the platform knows about a tenant: metadata, never a record of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenantItem {
    pub id: Uuid,
    pub name: String,
    /// `production`, `staging` or `test`.
    pub environment: String,
    /// Where its rows live (ADR 003): `shared`, `own_schema`, `own_database` or `moving`.
    pub placement: String,
    /// Since when nobody gets in.
    pub suspended_at: Option<chrono::DateTime<Utc>>,
}

fn item(r: &Row) -> Result<TenantItem, KernelError> {
    let environment: String = r.try_get(2).db()?;
    if Environment::parse(&environment).is_none() {
        return Err(KernelError::Db(format!(
            "unknown environment {environment}"
        )));
    }
    Ok(TenantItem {
        id: r.try_get(0).db()?,
        name: r.try_get(1).db()?,
        environment,
        placement: r.try_get(3).db()?,
        suspended_at: r.try_get(4).db()?,
    })
}

fn state(suspended: bool) -> serde_json::Value {
    serde_json::json!({ "suspended": suspended })
}

impl Kernel {
    /// A tenant transaction that also opens a suspended tenant. For this module only (`tests::platform_tenants`
    /// checks the callers): the operator policies were asked, and the caller reads the audit log or reopens.
    pub(super) async fn begin_as_operator(
        &self,
        tenant: TenantId,
        write: bool,
    ) -> Result<TenantTx, KernelError> {
        let (pool, _) = self.router.route(tenant).await?;
        TenantTx::begin_as_operator(pool, tenant, !write).await
    }

    /// Every tenant of the platform, by name.
    pub async fn tenants(&self, by: &Operator) -> PortResult<Vec<TenantItem>> {
        by.require(access::VIEW, access::TENANTS)?;
        Ok(self.tenant_items().await?)
    }

    pub(super) async fn tenant_items(&self) -> Result<Vec<TenantItem>, KernelError> {
        let tx = PlatformTx::read(self.router.shared()).await?;
        let rows = tx.query(LIST_TENANTS, &[]).await?;
        tx.commit().await?;
        rows.iter().map(item).collect()
    }

    /// Suspends (`true`) or reopens a tenant, with the operator's reason. Asking for the state it already has changes
    /// nothing and writes no audit row.
    pub async fn set_tenant_suspended(
        &self,
        by: &Operator,
        tenant: TenantId,
        suspend: bool,
        reason: &str,
    ) -> PortResult<TenantItem> {
        by.require(access::SET_STATUS, access::TENANTS)?;
        let why = Why::typed(reason)?;
        self.router.refresh().await?;
        let unknown = || KernelError::Refused(refused("platform.unknown_tenant"));
        let (_, place) = match self.router.route(tenant).await {
            Err(KernelError::UnknownTenant) => return Err(unknown().into()),
            r => r?,
        };
        let set = Built {
            sql: SET_SUSPENDED.to_string(),
            params: vec![Param::Uuid(tenant.0), Param::Bool(suspend)],
        };
        let tx = self.begin_as_operator(tenant, true).await?;
        if !tx.query(&set).await?.is_empty() {
            let (from, to) = (state(!suspend), state(suspend));
            tx.query(&super::audit::operator_row(
                by,
                tenant,
                "tenant.set_status",
                "tenant",
                from,
                to,
                &why,
            ))
            .await?;
        }
        tx.commit().await?;
        // An own-database tenant has its row there, which decides, and one here, which the list and the workers read.
        // Set even when the first was already so: asking again repairs a run that stopped between the two.
        if matches!(place.location, Location::Database { .. }) {
            let tx = TenantTx::begin_as_operator(self.router.shared(), tenant, false).await?;
            tx.query(&set).await?;
            tx.commit().await?;
        }
        self.router.refresh().await?;
        Ok(self.tenant_item(tenant).await?)
    }

    pub(super) async fn tenant_item(&self, tenant: TenantId) -> Result<TenantItem, KernelError> {
        let l = self.tenant_items().await?;
        l.into_iter()
            .find(|x| x.id == tenant.0)
            .ok_or_else(|| KernelError::Refused(refused("platform.unknown_tenant")))
    }
}
