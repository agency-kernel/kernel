//! Leased work queues: the generic core under the messaging outbox and the durable job table of automations
//! (ADR 008, `crate::automations`). A queue is a kernel tenant table with the columns `id`, `state`, `attempts`, `next_at`,
//! `lease_owner`, `lease_until`, `reason`, seen through one [`LeasedTable`]: a *ready* state that is claimed and
//! a *leased* state that a worker holds. One table can carry several queues (the outbox has `pending → sending`
//! and `unknown → checking`). Workers:
//!
//! - **claim** due rows (ready with `next_at <= now`, or leased rows whose lease expired) with `FOR UPDATE SKIP
//!   LOCKED`, moving them to the leased state with their own lease and `attempts + 1`. A row claimed more than
//!   `max_attempts` times (a poison row that kills its worker every time) is dead-lettered at claim instead;
//! - **touch** a held row right before each effect outside the database (and as a heartbeat in long jobs): the
//!   lease is extended only if it is still ours and not expired, so a worker whose lease ran out never sends;
//! - **release** it to the ready state later (retry with [`backoff`], or a deferral that gives the attempt back),
//!   or to any other state with a reason code (dead letter, refusal, result unknown);
//! - **complete** it with their own statement, which must keep the `lease_owner = $3 AND state = <leased>` guard
//!   ([`Kernel::lease_write`] reports `false` when the lease was no longer ours).
//!
//! Lease times are the database's (`now()`), never an application clock, so dispatchers with skewed clocks agree
//! on who holds a row. `next_at` is business time (the tenant's clock), so tests and time travel move due dates.
//!
//! Effects outside the database happen between touch and complete, so a worker that dies there leaves a row whose
//! effect may have happened. It runs again, with an idempotency key derived from the row id so the receiver keeps one,
//! except in the outbox, whose receivers often keep both: it asks first (docs/messaging.md).
use std::sync::OnceLock;

use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::{Reason, Record, TenantId, Value};
use uuid::Uuid;

use crate::catalog::kernel_tables;
use crate::db::tx::TenantTx;
use crate::db::{self, Param};
use crate::query::{Binder, Built};
use crate::{Kernel, KernelError};

/// One queue on a leased table. Statements are built once from the catalog.
pub(crate) struct LeasedTable {
    pub table: &'static str,
    /// State of a row waiting to be claimed (the outbox's `pending`).
    pub ready: &'static str,
    /// State of a held row (the outbox's `sending`).
    pub leased: &'static str,
    /// Column due rows are taken in (with `id`): `next_at` by default. A queue whose due-at-once rows carry the
    /// epoch orders by when each row was planned instead, so a burst of them cannot starve rows due earlier.
    pub order: &'static str,
    /// The reason code of a row that is claimed even past the attempts' cap: what its last attempt did must still be
    /// found out.
    pub spared: Option<&'static str>,
    claim: OnceLock<String>,
    release: OnceLock<String>,
    touch: OnceLock<String>,
    release_owned: OnceLock<String>,
}

impl LeasedTable {
    pub(crate) const fn new(
        table: &'static str,
        ready: &'static str,
        leased: &'static str,
    ) -> Self {
        Self {
            table,
            ready,
            leased,
            order: "next_at",
            spared: None,
            claim: OnceLock::new(),
            release: OnceLock::new(),
            touch: OnceLock::new(),
            release_owned: OnceLock::new(),
        }
    }

    /// The same queue, taking due rows in the order of `column` (then `id`).
    pub(crate) const fn ordered_by(mut self, column: &'static str) -> Self {
        self.order = column;
        self
    }

    /// The same queue, whose rows with the reason `code` are never dead-lettered at claim.
    pub(crate) const fn sparing(mut self, code: &'static str) -> Self {
        self.spared = Some(code);
        self
    }

    /// `$2` owner, `$3` lease seconds, `$4` business now (due rows), `$5` batch size; returns the whole row
    /// (catalog column order).
    pub(crate) fn claim_sql(&'static self) -> &'static str {
        self.claim.get_or_init(|| {
            let cols = kernel_tables()
                .into_iter()
                .find(|t| t.name == self.table)
                .map(|t| {
                    t.columns
                        .iter()
                        .map(|c| format!("{}.{}", t.name, c.name))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            // The pick is a materialised CTE: as an `IN (SELECT ... LIMIT)` subquery, Postgres may run it once
            // per partition of a partitioned table and claim more than the batch.
            format!(
                "WITH picked AS MATERIALIZED (SELECT id FROM {t} WHERE tenant_id = $1 \
                 AND ((state = '{r}' AND next_at <= $4) OR (state = '{l}' AND lease_until < now())) \
                 ORDER BY {o}, id LIMIT $5 FOR UPDATE SKIP LOCKED) \
                 UPDATE {t} SET state = '{l}', lease_owner = $2, \
                 lease_until = now() + $3::int8 * interval '1 second', attempts = {t}.attempts + 1 \
                 FROM picked WHERE {t}.tenant_id = $1 AND {t}.id = picked.id RETURNING {cols}",
                t = self.table,
                r = self.ready,
                l = self.leased,
                o = self.order,
            )
        })
    }

    /// `$2` id, `$3` owner, `$4` state, `$5` next at, `$6` reason, `$7` attempts given back.
    pub(crate) fn release_sql(&'static self) -> &'static str {
        self.release.get_or_init(|| {
            format!(
                "UPDATE {t} SET state = $4, next_at = $5, reason = $6, attempts = attempts - $7, \
                 lease_owner = NULL, lease_until = NULL \
                 WHERE tenant_id = $1 AND id = $2 AND lease_owner = $3 AND state = '{l}' RETURNING id",
                t = self.table,
                l = self.leased,
            )
        })
    }

    /// `$2` id, `$3` owner, `$4` lease seconds. Nothing returned: the lease is gone (expired or taken).
    pub(crate) fn touch_sql(&'static self) -> &'static str {
        self.touch.get_or_init(|| {
            format!(
                "UPDATE {t} SET lease_until = now() + $4::int8 * interval '1 second' \
                 WHERE tenant_id = $1 AND id = $2 AND lease_owner = $3 AND state = '{l}' \
                 AND lease_until > now() RETURNING id",
                t = self.table,
                l = self.leased,
            )
        })
    }

    /// `$2` owner. Every row this owner still holds goes back to the ready state, as it was before the claim: the
    /// attempt is given back and `next_at` and `reason` are kept (a worker stopping, not the row failing). A row
    /// whose lease another worker has taken since is not touched (owner guard).
    pub(crate) fn release_owned_sql(&'static self) -> &'static str {
        self.release_owned.get_or_init(|| {
            format!(
                "UPDATE {t} SET state = '{r}', attempts = greatest(attempts - 1, 0), \
                 lease_owner = NULL, lease_until = NULL \
                 WHERE tenant_id = $1 AND lease_owner = $2 AND state = '{l}' AND id <> $3 RETURNING id",
                t = self.table,
                r = self.ready,
                l = self.leased,
            )
        })
    }

    pub(crate) fn static_sql(&'static self) -> [&'static str; 4] {
        [
            self.claim_sql(),
            self.release_sql(),
            self.touch_sql(),
            self.release_owned_sql(),
        ]
    }
}

/// A worker's stop request (SIGTERM, ADR 027): once requested, runners claim nothing more, start no claimed row
/// and give the rows they still hold back (`Kernel::lease_release_owned`). Cloned handles share one flag.
#[derive(Debug, Clone, Default)]
pub struct Stop(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Stop {
    pub fn request(&self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    pub fn requested(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// Where a released row goes.
pub(crate) struct Release<'a> {
    pub state: &'a str,
    pub next_at: DateTime<Utc>,
    pub reason: Option<&'a Reason>,
    /// A deferral, not a failure: the claim's attempt does not count.
    pub give_back: bool,
}

/// What a claim returns: rows now held, and how many were dead-lettered for too many claims.
pub(crate) struct Claim {
    pub rows: Vec<Record>,
    pub dead: usize,
}

/// Delay before retry `attempt` (1 = first retry): `base * 2^(attempt-1)`, at most `max`.
pub(crate) fn backoff(base_secs: i64, max_secs: i64, attempt: i64) -> TimeDelta {
    let base = base_secs.max(1);
    let exp = (attempt - 1).clamp(0, 30) as u32;
    let secs = base.saturating_mul(1_i64 << exp).min(max_secs.max(base));
    TimeDelta::seconds(secs)
}

pub(crate) fn reason_json(r: &Reason) -> serde_json::Value {
    serde_json::json!({ "code": r.code, "params": r.params })
}

fn release_query(
    q: &'static LeasedTable,
    tenant: TenantId,
    id: Uuid,
    owner: Uuid,
    r: &Release<'_>,
) -> Built {
    let mut b = Binder::new(tenant);
    b.bind(Param::Uuid(id));
    b.bind(Param::Uuid(owner));
    b.bind(Param::Text(r.state.into()));
    b.bind(Param::Time(r.next_at));
    b.bind(
        r.reason
            .map_or(Param::Null, |x| Param::Json(reason_json(x))),
    );
    b.bind(Param::Int8(r.give_back as i64));
    b.finish(q.release_sql().to_string())
}

/// Claim settings.
pub(crate) struct ClaimSpec<'a> {
    pub owner: Uuid,
    pub lease_secs: i64,
    pub batch: i64,
    /// Business time: rows with `next_at` up to it are due.
    pub now: DateTime<Utc>,
    pub max_attempts: i64,
    /// Reason of a row dead-lettered at claim (claimed more than `max_attempts` times).
    pub exhausted: &'a Reason,
}

impl Kernel {
    /// Claims up to `batch` due rows of `q`, in one committed transaction. Rows past `max_attempts` are released
    /// to `dead` (attempt given back, so `attempts` stays at the cap) and not returned.
    pub(crate) async fn lease_claim(
        &self,
        q: &'static LeasedTable,
        tenant: TenantId,
        spec: &ClaimSpec<'_>,
    ) -> Result<Claim, KernelError> {
        let t = self.internal(q.table)?;
        let mut b = Binder::new(tenant);
        b.bind(Param::Uuid(spec.owner));
        b.bind(Param::Int8(spec.lease_secs.max(1)));
        b.bind(Param::Time(spec.now));
        b.bind(Param::Int8(
            spec.batch.clamp(1, i64::from(self.limits.list.max)),
        ));
        let rows = self
            .lease_rows(tenant, b.finish(q.claim_sql().to_string()))
            .await?;
        let mut out = Claim {
            rows: vec![],
            dead: 0,
        };
        for row in &rows {
            let r = db::decode(t, row)?;
            let attempts = match r.get("attempts") {
                Some(Value::Int(a)) => *a,
                _ => 0,
            };
            let spared = q.spared.is_some_and(
                |code| matches!(r.get("reason"), Some(Value::Json(j)) if j["code"] == code),
            );
            if attempts > spec.max_attempts.max(1) && !spared {
                let id = match r.get("id") {
                    Some(Value::Uuid(u)) => *u,
                    _ => return Err(KernelError::Db("claimed row without id".into())),
                };
                let rel = Release {
                    state: "dead",
                    next_at: spec.now,
                    reason: Some(spec.exhausted),
                    give_back: true,
                };
                if self.lease_release(q, tenant, id, spec.owner, rel).await? {
                    out.dead += 1;
                }
                continue;
            }
            out.rows.push(r);
        }
        Ok(out)
    }

    /// Gives back every row of `q` that `owner` holds for `tenant` (see [`LeasedTable::release_owned_sql`]), but
    /// `except` (a row that may be half-handled, such as a message cut off mid-send). Returns how many.
    pub(crate) async fn lease_release_owned(
        &self,
        q: &'static LeasedTable,
        tenant: TenantId,
        owner: Uuid,
        except: Option<Uuid>,
    ) -> Result<usize, KernelError> {
        let mut b = Binder::new(tenant);
        b.bind(Param::Uuid(owner));
        // No row has the nil id.
        b.bind(Param::Uuid(except.unwrap_or_else(Uuid::nil)));
        Ok(self
            .lease_rows(tenant, b.finish(q.release_owned_sql().to_string()))
            .await?
            .len())
    }

    /// Releases a held row. `false`: the lease was no longer ours (another worker took the row).
    pub(crate) async fn lease_release(
        &self,
        q: &'static LeasedTable,
        tenant: TenantId,
        id: Uuid,
        owner: Uuid,
        r: Release<'_>,
    ) -> Result<bool, KernelError> {
        self.lease_write(tenant, release_query(q, tenant, id, owner, &r))
            .await
    }

    /// [`Kernel::lease_release`] inside a caller's transaction, so the release commits (or not) with the
    /// caller's other statements: a deferral under the caller's lock, or a job's completion with its effects.
    pub(crate) async fn lease_release_in(
        tx: &TenantTx,
        q: &'static LeasedTable,
        tenant: TenantId,
        id: Uuid,
        owner: Uuid,
        r: Release<'_>,
    ) -> Result<bool, KernelError> {
        Ok(!tx
            .query(&release_query(q, tenant, id, owner, &r))
            .await?
            .is_empty())
    }

    /// Extends a held lease if it is still ours and not expired. `false`: stop, the row is not ours any more.
    pub(crate) async fn lease_touch(
        &self,
        q: &'static LeasedTable,
        tenant: TenantId,
        id: Uuid,
        owner: Uuid,
        lease_secs: i64,
    ) -> Result<bool, KernelError> {
        let tx = self.begin(tenant, true).await?;
        let r = Self::lease_touch_in(&tx, q, tenant, id, owner, lease_secs).await;
        Self::end(tx, r).await
    }

    /// [`Kernel::lease_touch`] inside a caller's transaction (it keeps the row locked until commit).
    pub(crate) async fn lease_touch_in(
        tx: &TenantTx,
        q: &'static LeasedTable,
        tenant: TenantId,
        id: Uuid,
        owner: Uuid,
        lease_secs: i64,
    ) -> Result<bool, KernelError> {
        let mut b = Binder::new(tenant);
        b.bind(Param::Uuid(id));
        b.bind(Param::Uuid(owner));
        b.bind(Param::Int8(lease_secs.max(1)));
        Ok(!tx
            .query(&b.finish(q.touch_sql().to_string()))
            .await?
            .is_empty())
    }

    /// Runs a guarded completion statement of a queue (`... AND lease_owner = $3 AND state = <leased> RETURNING
    /// id`). `false`: the lease was no longer ours.
    pub(crate) async fn lease_write(
        &self,
        tenant: TenantId,
        q: Built,
    ) -> Result<bool, KernelError> {
        Ok(!self.lease_rows(tenant, q).await?.is_empty())
    }

    async fn lease_rows(
        &self,
        tenant: TenantId,
        q: Built,
    ) -> Result<Vec<tokio_postgres::Row>, KernelError> {
        let tx = self.begin(tenant, true).await?;
        let r = tx.query(&q).await;
        Self::end(tx, r).await
    }

    /// Commits on success, rolls back on error.
    pub(crate) async fn end<T>(tx: TenantTx, r: Result<T, KernelError>) -> Result<T, KernelError> {
        match r {
            Ok(v) => {
                tx.commit().await?;
                Ok(v)
            }
            Err(e) => {
                let _ = tx.rollback().await;
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_and_is_capped() {
        assert_eq!(backoff(30, 3600, 1), TimeDelta::seconds(30));
        assert_eq!(backoff(30, 3600, 2), TimeDelta::seconds(60));
        assert_eq!(backoff(30, 3600, 4), TimeDelta::seconds(240));
        assert_eq!(backoff(30, 3600, 40), TimeDelta::seconds(3600));
    }

    #[test]
    fn statements_are_per_queue_guarded_and_on_database_time() {
        static Q: LeasedTable = LeasedTable::new("deliveries", "pending", "sending");
        assert!(Q.claim_sql().contains("FOR UPDATE SKIP LOCKED"));
        assert!(
            Q.claim_sql()
                .contains("RETURNING deliveries.tenant_id, deliveries.id, deliveries.flow")
        );
        assert!(Q.claim_sql().starts_with("WITH picked AS MATERIALIZED"));
        assert!(
            Q.claim_sql()
                .contains("state = 'pending' AND next_at <= $4")
        );
        assert!(Q.claim_sql().contains("lease_until < now()"));
        assert!(
            Q.release_sql()
                .contains("lease_owner = $3 AND state = 'sending'")
        );
        assert!(
            Q.touch_sql()
                .contains("lease_owner = $3 AND state = 'sending' AND lease_until > now()")
        );
    }
}
