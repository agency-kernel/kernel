//! `TenantTx`: the only way kernel code reaches tenant data.
//!
//! In this order (ADR 003 §2): open a transaction whose first statement is `tenant_ctx(tenant, write)`, which sets
//! the tenant and its stamp **transaction-locally**, takes the move lock for writes and sets `search_path` from the
//! live placement; then run builder queries, each carrying the bound `tenant_id = $1`; then commit. A `TenantTx` dropped before commit or rollback discards its connection, so a half-open transaction can
//! never go back to the pool.
use deadpool_postgres::{Object, Pool};
use kernel_api::{Reason, TenantId};
use tokio_postgres::Row;
use tokio_postgres::types::ToSql;

use tokio_postgres::error::SqlState;

use crate::catalog::Table;
use crate::db::Param;
use crate::query::Built;
use crate::{DbResult, KernelError};

/// Tenant context, set by the database (migration 0001, `tenant_ctx`). `app.tenant_at` is this transaction's start
/// time: `current_tenant()` only trusts `app.tenant_id` when the stamp matches, so a value surviving from an earlier
/// transaction counts as NULL. The schema comes from the live placement read after the move lock, never from the
/// application's cache. Schema-qualified: the app role's search_path (`"$user"` first) must never pick another
/// schema's `tenant_ctx`.
pub(crate) const SET_CONTEXT: &str = "SELECT public.tenant_ctx($1, $2)";
/// The same for the platform operator, who also opens a suspended tenant (ADR 029).
pub(crate) const SET_CONTEXT_OPERATOR: &str = "SELECT public.tenant_ctx_for($1, $2, true)";
const SAVEPOINT: &str = "SAVEPOINT kernel_shadow";
const ROLLBACK_TO_SAVEPOINT: &str = "ROLLBACK TO SAVEPOINT kernel_shadow";

pub(crate) struct TenantTx {
    conn: Option<Object>,
    tenant: TenantId,
    done: bool,
}

impl TenantTx {
    /// Opens the transaction and sets the context in one round trip (pipelined). A tenant being moved refuses
    /// writes at once (`tenant.moving`); reads go on at the live placement.
    pub(crate) async fn begin(
        pool: &Pool,
        tenant: TenantId,
        read_only: bool,
    ) -> Result<Self, KernelError> {
        Self::begin_with(SET_CONTEXT, pool, tenant, read_only).await
    }

    /// [`TenantTx::begin`] for the platform operator: a suspended tenant opens too. Called by `platform` only.
    pub(crate) async fn begin_as_operator(
        pool: &Pool,
        tenant: TenantId,
        read_only: bool,
    ) -> Result<Self, KernelError> {
        Self::begin_with(SET_CONTEXT_OPERATOR, pool, tenant, read_only).await
    }

    /// A write transaction for a tenant its own first statements put into the control plane: `lock`, then `add` with
    /// `args`. `None`: `add` added nothing. Called by `platform` only.
    pub(crate) async fn begin_new(
        pool: &Pool,
        tenant: TenantId,
        lock: &'static str,
        add: &'static str,
        args: &[&(dyn ToSql + Sync)],
    ) -> Result<Option<Self>, KernelError> {
        let conn = pool
            .get()
            .await
            .map_err(|e| KernelError::Db(format!("pool: {e}")))?;
        let tx = TenantTx {
            conn: Some(conn),
            tenant,
            done: false,
        };
        tx.conn().batch_execute("BEGIN").await.db()?;
        let r = async {
            tx.query_platform(lock, &[]).await?;
            if tx.query_platform(add, args).await?.is_empty() {
                return Ok(false);
            }
            tx.query_platform(SET_CONTEXT, &[&tenant.0, &true]).await?;
            Ok(true)
        }
        .await;
        match r {
            Ok(true) => Ok(Some(tx)),
            r => {
                let _ = tx.rollback().await;
                r.map(|_| None)
            }
        }
    }

    async fn begin_with(
        context: &'static str,
        pool: &Pool,
        tenant: TenantId,
        read_only: bool,
    ) -> Result<Self, KernelError> {
        let conn = pool
            .get()
            .await
            .map_err(|e| KernelError::Db(format!("pool: {e}")))?;
        let tx = TenantTx {
            conn: Some(conn),
            tenant,
            done: false,
        };
        let c = tx.conn();
        let ctx = c.prepare_cached(context).await.db()?;
        let write = !read_only;
        let begin = if read_only {
            // One snapshot for the whole read: a list's total, rows and grouped counts agree (exports).
            "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY"
        } else {
            "BEGIN"
        };
        let args: [&(dyn ToSql + Sync); 2] = [&tenant.0, &write];
        let (b, s) = tokio::join!(c.batch_execute(begin), c.query(&ctx, &args));
        b.db()?;
        s.map_err(|e| match e.code().map(|c| c.code()) {
            Some("AP503") => KernelError::Unavailable(Reason::new("tenant.moving")),
            Some("AP404") => KernelError::UnknownTenant,
            _ => KernelError::Db(e.to_string()),
        })?;
        Ok(tx)
    }

    fn conn(&self) -> &Object {
        self.conn.as_ref().expect("connection present until finish")
    }

    /// Runs a builder query. The builder always binds this transaction's tenant as `$1`; anything else is a bug.
    pub(crate) async fn query(&self, q: &Built) -> Result<Vec<Row>, KernelError> {
        self.bound(q)?;
        self.run(q).await.db()
    }

    /// Runs a builder write on table `t`: a unique violation of one of its partial unique indexes answers the
    /// index's own reason (`period.current_taken`), the rule's answer when two writers both passed the rule; any
    /// other error as [`TenantTx::query`].
    pub(crate) async fn write(&self, q: &Built, t: &Table) -> Result<Vec<Row>, KernelError> {
        self.bound(q)?;
        let r = self.run(q).await;
        if let Err(e) = &r
            && let Some(p) = e
                .as_db_error()
                .filter(|d| *d.code() == SqlState::UNIQUE_VIOLATION)
                .and_then(|d| d.constraint())
                .and_then(|n| t.indexes.iter().find(|i| i.name == n))
                .and_then(|i| i.partial.as_ref())
        {
            return Err(KernelError::Refused(Reason::new(p.refused)));
        }
        r.db()
    }

    fn bound(&self, q: &Built) -> Result<(), KernelError> {
        if q.params.first() != Some(&Param::Uuid(self.tenant.0)) {
            return Err(KernelError::Db(
                "query does not bind this transaction's tenant as $1".into(),
            ));
        }
        Ok(())
    }

    async fn run(&self, q: &Built) -> Result<Vec<Row>, tokio_postgres::Error> {
        let c = self.conn();
        let stmt = c.prepare_cached(&q.sql).await?;
        let refs: Vec<&(dyn ToSql + Sync)> =
            q.params.iter().map(|p| p as &(dyn ToSql + Sync)).collect();
        c.query(&stmt, &refs).await
    }

    /// Runs a fixed statement on a platform table (no tenant column: `accounts`) inside this transaction, so it
    /// commits or rolls back with the tenant's writes. Platform statements only, each a constant listed in the
    /// guardrails' static SQL; tenant tables always go through [`TenantTx::query`].
    pub(crate) async fn query_platform(
        &self,
        sql: &'static str,
        params: &[&(dyn ToSql + Sync)],
    ) -> Result<Vec<Row>, KernelError> {
        let c = self.conn();
        let stmt = c.prepare_cached(sql).await.db()?;
        c.query(&stmt, params).await.db()
    }

    /// A savepoint for one write of a batch: a refused write is rolled back to it and the batch goes on, so every
    /// write's refusals are answered (planning step 5). Its own name, so it nests inside a shadow run's savepoint
    /// (`kernel_shadow`); batches do not nest in each other.
    pub(crate) async fn batch_savepoint(&self) -> Result<(), KernelError> {
        self.conn()
            .batch_execute("SAVEPOINT batch_write")
            .await
            .db()
    }

    pub(crate) async fn release_batch_savepoint(&self) -> Result<(), KernelError> {
        self.conn()
            .batch_execute("RELEASE SAVEPOINT batch_write")
            .await
            .db()
    }

    pub(crate) async fn rollback_to_batch_savepoint(&self) -> Result<(), KernelError> {
        self.conn()
            .batch_execute("ROLLBACK TO SAVEPOINT batch_write")
            .await
            .db()
    }

    /// A preview's writes, undone together before its results are stored. Items keep their own savepoints inside it.
    pub(crate) async fn preview_savepoint(&self) -> Result<(), KernelError> {
        self.conn().batch_execute("SAVEPOINT preview").await.db()
    }

    pub(crate) async fn rollback_to_preview_savepoint(&self) -> Result<(), KernelError> {
        self.conn()
            .batch_execute("ROLLBACK TO SAVEPOINT preview")
            .await
            .db()
    }

    pub(crate) async fn commit(mut self) -> Result<(), KernelError> {
        self.conn().batch_execute("COMMIT").await.db()?;
        self.done = true;
        Ok(())
    }

    pub(crate) async fn rollback(mut self) -> Result<(), KernelError> {
        self.conn().batch_execute("ROLLBACK").await.db()?;
        self.done = true;
        Ok(())
    }

    /// Marks a point this transaction can roll back to (shadow runs: every check runs, nothing after it stays).
    /// One level only: the kernel never nests them.
    pub(crate) async fn savepoint(&self) -> Result<(), KernelError> {
        self.conn().batch_execute(SAVEPOINT).await.db()
    }

    /// Undoes everything since [`TenantTx::savepoint`]; the transaction (and its tenant context, set before) goes
    /// on.
    pub(crate) async fn rollback_to_savepoint(&self) -> Result<(), KernelError> {
        self.conn().batch_execute(ROLLBACK_TO_SAVEPOINT).await.db()
    }

    /// Raw client for guardrail tests (plans, leftovers). Never used by the kernel itself.
    #[cfg(test)]
    pub(crate) fn raw(&self) -> &tokio_postgres::Client {
        self.conn()
    }
}

impl Drop for TenantTx {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take()
            && !self.done
        {
            // Unfinished: detach from the pool and close. The server rolls the transaction back.
            drop(Object::take(conn));
        }
    }
}
