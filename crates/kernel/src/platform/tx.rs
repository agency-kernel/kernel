//! `PlatformTx`: the second mode of the kernel's one door (ADR 003 revised, ADR 029 item 2). It runs on the shared
//! database, where platform tables live, and sets **no tenant**: `current_tenant()` is NULL, so every forced-RLS tenant
//! table answers no rows inside it. It takes only the fixed statements of [`super::static_sql`]; tenant tables are
//! reached through [`crate::db::tx::TenantTx`] and nothing else.
use deadpool_postgres::{Object, Pool};
use tokio_postgres::Row;
use tokio_postgres::types::ToSql;

use crate::{DbResult, KernelError};

/// Opens the transaction. No tenant context is set, here or later.
const BEGIN_READ: &str = "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY";

const BEGIN_WRITE: &str = "BEGIN";

pub(crate) struct PlatformTx {
    conn: Option<Object>,
}

impl PlatformTx {
    /// A read-only platform transaction (one snapshot).
    pub(crate) async fn read(pool: &Pool) -> Result<Self, KernelError> {
        Self::begin(pool, BEGIN_READ).await
    }

    /// A platform transaction that writes platform tables. No tenant is set here either.
    pub(crate) async fn write(pool: &Pool) -> Result<Self, KernelError> {
        Self::begin(pool, BEGIN_WRITE).await
    }

    async fn begin(pool: &Pool, begin: &'static str) -> Result<Self, KernelError> {
        let conn = pool
            .get()
            .await
            .map_err(|e| KernelError::Db(format!("pool: {e}")))?;
        let tx = Self { conn: Some(conn) };
        tx.conn().batch_execute(begin).await.db()?;
        Ok(tx)
    }

    fn conn(&self) -> &Object {
        self.conn.as_ref().expect("connection present until finish")
    }

    pub(crate) async fn query(
        &self,
        sql: &'static str,
        params: &[&(dyn ToSql + Sync)],
    ) -> Result<Vec<Row>, KernelError> {
        let c = self.conn();
        let stmt = c.prepare_cached(sql).await.db()?;
        c.query(&stmt, params).await.db()
    }

    /// Ends the transaction and gives the connection back to the pool.
    pub(crate) async fn commit(mut self) -> Result<(), KernelError> {
        self.conn().batch_execute("COMMIT").await.db()?;
        self.conn = None;
        Ok(())
    }
}

impl Drop for PlatformTx {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            // Unfinished: detach from the pool and close. The server rolls the transaction back.
            drop(Object::take(conn));
        }
    }
}
