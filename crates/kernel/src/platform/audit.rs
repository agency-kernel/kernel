//! The audit log (ADR 029 item 4): one append-only table for every operator action and every tenant-admin config change.
//! A row is written in the change's own transaction, so a change without its row does not exist.
//!
//! Two scopes, held by the database. A tenant's rows are under the exact tenant policy, like every tenant table: a
//! tenant's admin reads them through their session, an operator through a tenant transaction that names the tenant.
//! The platform's own rows (no tenant) answer only where no tenant is set, which is a platform transaction.
//! The table sits in `public` of each database, so its statements name the schema.
use kernel_api::{PortResult, Reason, RequestCtx, TenantId, Utc};
use tokio_postgres::Row;
use uuid::Uuid;

use super::tx::PlatformTx;
use super::{Operator, access};
use crate::db::Param;
use crate::db::tx::TenantTx;
use crate::error::refused;
use crate::query::Built;
use crate::session::Session;
use crate::{DbResult, Kernel, KernelError};

/// Emitted by `kernel::schema` after the operators. `kernel_protect` gives the forced RLS and the tenant policy; its
/// write grants are taken back, so the app role only appends and reads.
pub(crate) const AUDIT_SQL: &str = r#"-- The audit log (ADR 029): every operator action and every tenant-admin config change, append-only. A row without a
-- tenant is the platform's own. The value of a secret key is never here, only a marker.
CREATE TABLE IF NOT EXISTS audit_log (
  id uuid PRIMARY KEY,
  tenant_id uuid,
  at timestamptz NOT NULL DEFAULT now(),
  by_operator boolean NOT NULL,
  actor_id uuid NOT NULL,
  actor_email text,
  action text NOT NULL CHECK (action <> ''),
  object text NOT NULL CHECK (object <> ''),
  from_value jsonb,
  to_value jsonb,
  reason text NOT NULL CHECK (btrim(reason) <> ''),
  reason_generated boolean NOT NULL,
  CONSTRAINT audit_log_operator CHECK (NOT by_operator OR (actor_email IS NOT NULL AND NOT reason_generated)),
  CONSTRAINT audit_log_tenant CHECK (by_operator OR (tenant_id IS NOT NULL AND actor_email IS NULL))
);
CREATE INDEX IF NOT EXISTS audit_log_newest ON audit_log (tenant_id, at DESC, id DESC);
SELECT kernel_protect('audit_log');
REVOKE ALL ON audit_log FROM kernel_app;
GRANT SELECT, INSERT ON audit_log TO kernel_app;
DROP POLICY IF EXISTS platform_rows ON audit_log;
CREATE POLICY platform_rows ON audit_log USING (tenant_id IS NULL AND current_tenant() IS NULL)
  WITH CHECK (tenant_id IS NULL AND current_tenant() IS NULL);
"#;

// The time of the row and not of its transaction, which may have begun before the change it waited for.
const APPEND: &str = "INSERT INTO public.audit_log \
     (tenant_id, id, at, by_operator, actor_id, action, object, from_value, to_value, reason, reason_generated) \
     VALUES ($1, $2, clock_timestamp(), false, $3, $4, $5, $6, $7, $8, $9)";
const APPEND_OPERATOR: &str = "INSERT INTO public.audit_log \
     (tenant_id, id, by_operator, actor_id, actor_email, action, object, from_value, to_value, reason, reason_generated) \
     VALUES ($1, $2, true, $3, $4, $5, $6, $7, $8, $9, $10)";
const OF_TENANT: &str = "SELECT id, tenant_id, at, by_operator, actor_id, actor_email, action, object, from_value, \
     to_value, reason, reason_generated FROM public.audit_log WHERE tenant_id = $1 \
     AND ($2::timestamptz IS NULL OR (at, id) < ($2::timestamptz, $3::uuid)) ORDER BY at DESC, id DESC LIMIT $4";
const OF_PLATFORM: &str = "SELECT id, tenant_id, at, by_operator, actor_id, actor_email, action, object, from_value, \
     to_value, reason, reason_generated FROM public.audit_log WHERE tenant_id IS NULL \
     AND ($1::timestamptz IS NULL OR (at, id) < ($1::timestamptz, $2::uuid)) ORDER BY at DESC, id DESC LIMIT $3";

pub(super) fn static_sql() -> [&'static str; 4] {
    [APPEND, APPEND_OPERATOR, OF_TENANT, OF_PLATFORM]
}

/// What a tenant's admin changed.
pub(crate) struct Change<'a> {
    pub action: &'a str,
    pub object: &'a str,
    pub from: Option<serde_json::Value>,
    pub to: Option<serde_json::Value>,
    pub why: &'a Why,
}

/// A config value as the audit log and the trail may hold it: of a secret key, only that there is one.
/// Settings refuse a secret key, but a value stored before its key was declared secret can still be removed.
pub(crate) fn shown(secret: bool, v: Option<serde_json::Value>) -> Option<serde_json::Value> {
    v.map(|v| {
        if secret {
            serde_json::json!({ "secret": true })
        } else {
            v
        }
    })
}

/// What a row holds in place of words the log may not keep (ADR 048): the word an erase leaves. The migration
/// `audit_assist_words` gave the older rows the same one.
pub(crate) const FORGOTTEN: &str = "forgotten";

/// Why a change was made. Never empty: typed by the person, or, when the request carries none, written by the server
/// and marked so (ADR 029 item 4, revised).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Why {
    text: String,
    generated: bool,
}

impl Why {
    /// The person's own words (`field.missing` when blank).
    pub(crate) fn typed(reason: &str) -> Result<Self, KernelError> {
        if reason.trim().is_empty() {
            return Err(KernelError::Invalid(
                Reason::new("field.missing").with("field", "reason"),
            ));
        }
        Ok(Self {
            text: reason.to_string(),
            generated: false,
        })
    }

    /// The person's words when they gave some, else one that names what changed.
    pub(crate) fn given(reason: Option<&str>, changed: &str) -> Result<Self, KernelError> {
        reason.map_or_else(|| Ok(Self::generated(&[changed])), Self::typed)
    }

    /// The person's words were asked for and are kept elsewhere: the log says one fixed word. Marked as the rows the
    /// migration changed are: a reason was given.
    pub(crate) fn withheld(reason: &str) -> Result<Self, KernelError> {
        Self::typed(reason)?;
        Self::typed(FORGOTTEN)
    }

    /// Names the changed keys, for a change sent without a reason.
    pub(crate) fn generated(keys: &[&str]) -> Self {
        Self {
            text: format!("Changed: {}", keys.join(", ")),
            generated: true,
        }
    }
}

/// The row of an operator's change to `tenant`, for the transaction that makes it. The database refuses a generated
/// reason here.
pub(super) fn operator_row(
    by: &Operator,
    tenant: TenantId,
    action: &str,
    object: &str,
    from: serde_json::Value,
    to: serde_json::Value,
    why: &Why,
) -> Built {
    Built {
        sql: APPEND_OPERATOR.to_string(),
        params: vec![
            Param::Uuid(tenant.0),
            Param::Uuid(Uuid::now_v7()),
            Param::Uuid(by.id()),
            Param::Text(by.email().to_string()),
            Param::Text(action.to_string()),
            Param::Text(object.to_string()),
            Param::Json(from),
            Param::Json(to),
            Param::Text(why.text.clone()),
            Param::Bool(why.generated),
        ],
    }
}

/// The row of an operator's change to the platform itself, in the platform transaction that makes it.
pub(super) async fn append_platform(
    tx: &PlatformTx,
    by: &Operator,
    action: &str,
    object: &str,
    from: Option<serde_json::Value>,
    to: Option<serde_json::Value>,
    why: &Why,
) -> Result<(), KernelError> {
    let none: Option<Uuid> = None;
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 10] = [
        &none,
        &Uuid::now_v7(),
        &by.id(),
        &by.email(),
        &action,
        &object,
        &from,
        &to,
        &why.text,
        &why.generated,
    ];
    tx.query(APPEND_OPERATOR, &args).await?;
    Ok(())
}

/// One row of the log.
#[derive(Debug, Clone, PartialEq)]
pub struct AuditEntry {
    pub id: Uuid,
    /// `None`: the platform's own.
    pub tenant: Option<Uuid>,
    pub at: chrono::DateTime<Utc>,
    pub by_operator: bool,
    pub actor: Uuid,
    /// An operator's address; a tenant's own people are named by id only.
    pub actor_email: Option<String>,
    pub action: String,
    pub object: String,
    pub from: Option<serde_json::Value>,
    pub to: Option<serde_json::Value>,
    pub reason: String,
    /// The server wrote the reason: the request carried none.
    pub reason_generated: bool,
}

/// Where a page starts: the last row of the one before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditCursor {
    pub at: chrono::DateTime<Utc>,
    pub id: Uuid,
}

/// Newest first, at most `limit` rows (the platform's list limit bounds it).
#[derive(Debug, Clone, Copy, Default)]
pub struct AuditPage {
    pub before: Option<AuditCursor>,
    pub limit: Option<i64>,
}

/// Whose rows an operator reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditScope {
    All,
    Platform,
    Tenant(TenantId),
}

fn entry(r: &Row) -> Result<AuditEntry, KernelError> {
    Ok(AuditEntry {
        id: r.try_get(0).db()?,
        tenant: r.try_get(1).db()?,
        at: r.try_get(2).db()?,
        by_operator: r.try_get(3).db()?,
        actor: r.try_get(4).db()?,
        actor_email: r.try_get(5).db()?,
        action: r.try_get(6).db()?,
        object: r.try_get(7).db()?,
        from: r.try_get(8).db()?,
        to: r.try_get(9).db()?,
        reason: r.try_get(10).db()?,
        reason_generated: r.try_get(11).db()?,
    })
}

async fn of_tenant(
    tx: &TenantTx,
    tenant: TenantId,
    page: AuditPage,
    limit: i64,
) -> Result<Vec<AuditEntry>, KernelError> {
    let (at, id) = page.before.map_or((Param::Null, Param::Null), |c| {
        (Param::Time(c.at), Param::Uuid(c.id))
    });
    let q = Built {
        sql: OF_TENANT.to_string(),
        params: vec![Param::Uuid(tenant.0), at, id, Param::Int8(limit)],
    };
    tx.query(&q).await?.iter().map(entry).collect()
}

impl Kernel {
    /// Appends the row of a tenant admin's change, in the change's transaction.
    pub(crate) async fn audit(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        c: Change<'_>,
    ) -> Result<(), KernelError> {
        let json = |v: Option<serde_json::Value>| v.map_or(Param::Null, Param::Json);
        let q = Built {
            sql: APPEND.to_string(),
            params: vec![
                Param::Uuid(ctx.tenant.0),
                Param::Uuid(Uuid::now_v7()),
                Param::Uuid(ctx.actor.0),
                Param::Text(c.action.to_string()),
                Param::Text(c.object.to_string()),
                json(c.from),
                json(c.to),
                Param::Text(c.why.text.clone()),
                Param::Bool(c.why.generated),
            ],
        };
        s.tx.query(&q).await?;
        Ok(())
    }

    fn audit_limit(&self, page: AuditPage) -> i64 {
        let max = i64::from(self.limits.list.max).max(1);
        page.limit
            .unwrap_or(i64::from(self.limits.list.default))
            .clamp(1, max)
    }

    /// The caller's own tenant's log, for its tenant-wide admins.
    pub async fn tenant_audit(
        &self,
        ctx: &RequestCtx,
        page: AuditPage,
    ) -> PortResult<Vec<AuditEntry>> {
        let s = self.open(ctx, false).await?;
        let r = async {
            if !self.settings_allowed(&s, ctx, "view")? {
                return Err(KernelError::Forbidden);
            }
            self.require_tenant_wide(&s, ctx).await?;
            of_tenant(&s.tx, ctx.tenant, page, self.audit_limit(page)).await
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// The log as an operator reads it. Each tenant is read in a transaction that names it, where it is placed.
    pub async fn platform_audit(
        &self,
        by: &Operator,
        scope: AuditScope,
        page: AuditPage,
    ) -> PortResult<Vec<AuditEntry>> {
        by.require(access::VIEW, access::AUDIT)?;
        let limit = self.audit_limit(page);
        self.router.refresh().await?;
        let known = self.router.every()?;
        let tenants = match scope {
            AuditScope::All => known,
            AuditScope::Platform => vec![],
            AuditScope::Tenant(t) if known.contains(&t) => vec![t],
            AuditScope::Tenant(_) => {
                return Err(KernelError::Refused(refused("platform.unknown_tenant")).into());
            }
        };
        let mut out = vec![];
        for t in tenants {
            // A suspended tenant's log stays readable to the operator.
            let tx = self.begin_as_operator(t, false).await?;
            out.extend(of_tenant(&tx, t, page, limit).await?);
            tx.commit().await?;
        }
        if !matches!(scope, AuditScope::Tenant(_)) {
            let tx = PlatformTx::read(self.router.shared()).await?;
            let (at, id) = (page.before.map(|c| c.at), page.before.map(|c| c.id));
            let rows = tx.query(OF_PLATFORM, &[&at, &id, &limit]).await?;
            tx.commit().await?;
            for r in &rows {
                out.push(entry(r)?);
            }
        }
        out.sort_by_key(|e| std::cmp::Reverse((e.at, e.id)));
        out.truncate(usize::try_from(limit).unwrap_or(0));
        Ok(out)
    }
}
