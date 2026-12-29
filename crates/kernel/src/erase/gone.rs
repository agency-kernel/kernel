//! What nobody may write once an erase has started (ADR 048 point 7): asked by the one insert and the one update of a
//! record ([`crate::integrity`]), so a form opened before, an import, a late job and a reactivation are all refused. The
//! erase itself writes through its own statements.
use kernel_api::{Record, TenantId, Value};
use uuid::Uuid;

use super::{Holder, Way};
use crate::catalog::Table;
use crate::db::Param;
use crate::error::DbResult;
use crate::query::Built;
use crate::session::Session;
use crate::{Kernel, KernelError};

/// The advisory lock of one id `x.id` in the tenant `$1`.
macro_rules! key {
    () => {
        "hashtextextended($1::uuid::text || '/kernel/erase/' || x.id::text, 0)"
    };
}
const LOCK_ALONE: &str = concat!(
    "SELECT pg_advisory_xact_lock(",
    key!(),
    ") FROM (SELECT DISTINCT id FROM unnest($2::uuid[]) AS u(id) ORDER BY id) x"
);
pub(super) const SQL: [&str; 1] = [LOCK_ALONE];

fn id_in(r: &Record, field: &str) -> Option<Uuid> {
    match r.get(field) {
        Some(Value::Uuid(id)) => Some(*id),
        _ => None,
    }
}

/// Whether a write that turned `before` into `rec` touched what this way takes away.
fn puts_back(t: &Table, w: &Way, before: &Record, rec: &Record) -> bool {
    let changed = |f: &str| before.get(f) != rec.get(f);
    let own = |h: &Holder| matches!(h, Holder::Field(f) if *f == t.id_column);
    // The record of the person, one that was closed with them and one that goes whole take no change at all.
    w.delete || w.to.is_some() || w.by.iter().any(own) || w.clear.iter().any(|(f, _)| changed(f))
}

impl Kernel {
    /// Refuses a write that names an erased person anew, or that puts something back on a record emptied for them.
    pub(crate) async fn check_not_erased(
        &self,
        s: &Session,
        tenant: TenantId,
        t: &Table,
        before: Option<&Record>,
        rec: &Record,
    ) -> Result<(), KernelError> {
        let new = |f: &&&'static str| before.is_none_or(|b| b.get(**f) != rec.get(**f));
        let named = t.names_people.iter().filter(new);
        let mut ids: Vec<Uuid> = named.filter_map(|f| id_in(rec, f)).collect();
        for w in &t.erase {
            if before.is_some_and(|b| !puts_back(t, w, b, rec)) {
                continue;
            }
            for h in &w.by {
                match h {
                    Holder::Field(f) => ids.extend(id_in(rec, f)),
                    Holder::Through { of, table, field } => {
                        let Some(parent) = id_in(rec, of) else {
                            continue;
                        };
                        let sql = format!(
                            "SELECT {field}::uuid FROM {table} WHERE tenant_id = $1 AND id = $2"
                        );
                        let params = vec![Param::Uuid(tenant.0), Param::Uuid(parent)];
                        for r in s.tx.query(&Built { sql, params }).await? {
                            ids.extend(r.try_get::<_, Option<Uuid>>(0).db()?);
                        }
                    }
                    // An account that comes back signs up as somebody new.
                    Holder::Login(..) => {}
                }
            }
        }
        self.none_erased(s, tenant, ids).await
    }

    /// Refuses when an erase of one of these has started: each is the id of a person or of one of their records. Until
    /// this transaction ends none can start either ([`lock_alone`]).
    pub(crate) async fn none_erased(
        &self,
        s: &Session,
        tenant: TenantId,
        ids: Vec<Uuid>,
    ) -> Result<(), KernelError> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut who = "SELECT unnest($2::uuid[]) AS id".to_string();
        for t in self.catalog.tables() {
            if let Some(ps) = &t.person_status {
                who.push_str(&format!(
                    " UNION SELECT p.{} FROM {} p WHERE p.tenant_id = $1 AND p.{} = ANY($2)",
                    ps.by, t.name, t.id_column
                ));
            }
        }
        let read = async |sql: String| {
            let params = vec![Param::Uuid(tenant.0), Param::UuidArray(ids.clone())];
            s.tx.query(&Built { sql, params }).await
        };
        // The lock first and the question after it, in a statement of its own: it then sees an erase it waited for.
        read(format!(
            "SELECT pg_advisory_xact_lock_shared({}) FROM (SELECT id FROM ({who}) w WHERE id IS NOT NULL ORDER BY id) x",
            key!()
        ))
        .await?;
        let started = read(format!(
            "SELECT 1 FROM erasures e WHERE e.tenant_id = $1 AND e.started_at IS NOT NULL AND e.person_id IN ({who}) LIMIT 1"
        ))
        .await?;
        if started.is_empty() {
            return Ok(());
        }
        Err(super::request::no("record.forgotten"))
    }
}

/// Waits for every write about these ids that is still open, and keeps new ones waiting until the erase has started.
pub(super) async fn lock_alone(
    s: &Session,
    tenant: TenantId,
    ids: &[Uuid],
) -> Result<(), KernelError> {
    let params = vec![Param::Uuid(tenant.0), Param::UuidArray(ids.to_vec())];
    let sql = LOCK_ALONE.to_string();
    s.tx.query(&Built { sql, params }).await.map(drop)
}
