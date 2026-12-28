//! Copies of what people typed that the kernel keeps for a repeat, and lets go of when no repeat can need them (ADR 048
//! decision 3): the result behind a command's replay key once its window is over, and the values of a bulk job's items
//! once the job has ended, whichever way. The job keeps its ids, its results and a digest, so its status still reads
//! and a repeat of its key is told apart from another request. A worker calls this for every tenant, once an hour.
use chrono::TimeDelta;
use kernel_api::{Cause, ConfigKey, PortResult, Record, RequestCtx, TenantId, Value};
use uuid::Uuid;

use crate::access::Residual;
use crate::automations::Settled;
use crate::db::Param;
use crate::query::{self, Built};
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError, automations, bulk, replay};

const BATCH: ConfigKey = ConfigKey("automations.batch");

/// `$2` the start of the window.
const EXPIRED: &str =
    "DELETE FROM command_replays WHERE tenant_id = $1 AND created_at <= $2 RETURNING id";
/// `$2` the final states, `$3` how many: the jobs that ended and still hold their values. One scan for all of them.
const ENDED: &str = "SELECT id FROM jobs WHERE tenant_id = $1 AND kind = 'bulk' \
     AND state = ANY($2) AND spec->'digest' IS NULL ORDER BY id LIMIT $3";
/// `$2` one of them, unless another worker has it or was faster.
const ONE: &str = "SELECT spec FROM jobs WHERE tenant_id = $1 AND id = $2 AND spec->'digest' IS NULL \
     FOR UPDATE SKIP LOCKED";

pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![EXPIRED, ENDED, ONE]
}

fn bad(e: tokio_postgres::Error) -> KernelError {
    KernelError::Db(format!("finished job: {e}"))
}

impl Kernel {
    async fn k_expired_replays(&self, tenant: TenantId) -> Result<usize, KernelError> {
        let sys = RequestCtx::system(tenant, Cause::Timer);
        unit!(self, &sys, true, |s| {
            async move {
                let window = self.setting_in(&s.tx, tenant, replay::WINDOW).await?;
                let window = window.as_i64().ok_or_else(|| {
                    KernelError::Config(format!("{} is not a number", replay::WINDOW.0))
                })?;
                let before = self.clock.now(tenant) - TimeDelta::minutes(window);
                let gone = Built {
                    sql: EXPIRED.to_string(),
                    params: vec![Param::Uuid(tenant.0), Param::Time(before)],
                };
                Ok(s.tx.query(&gone).await?.len())
            }
            .await
        })
    }

    async fn k_ended_bulk(&self, tenant: TenantId) -> Result<Vec<Uuid>, KernelError> {
        let sys = RequestCtx::system(tenant, Cause::Timer);
        let ended = [Settled::Done, Settled::Skipped, Settled::Dead];
        let ended = ended.map(|s| s.as_str().to_string()).to_vec();
        unit!(self, &sys, true, |s| {
            let ended = ended.clone();
            async move {
                // Bounded: the first round finds every file of the past, and the outbox waits behind it.
                let most = self.setting_in(&s.tx, tenant, BATCH).await?;
                let most = most
                    .as_i64()
                    .ok_or_else(|| KernelError::Config(format!("{} is not a number", BATCH.0)))?;
                let all = Built {
                    sql: ENDED.to_string(),
                    params: vec![
                        Param::Uuid(tenant.0),
                        Param::TextArray(ended),
                        Param::Int8(most),
                    ],
                };
                let rows = s.tx.query(&all).await?;
                rows.iter().map(|r| r.try_get("id").map_err(bad)).collect()
            }
            .await
        })
    }

    /// Empties the items of one of them, in a transaction of its own: a file can be large.
    pub(crate) async fn k_empty_bulk(
        &self,
        tenant: TenantId,
        id: Uuid,
    ) -> Result<usize, KernelError> {
        let sys = RequestCtx::system(tenant, Cause::Timer);
        unit!(self, &sys, true, |s| {
            async move {
                let one = Built {
                    sql: ONE.to_string(),
                    params: vec![Param::Uuid(tenant.0), Param::Uuid(id)],
                };
                let rows = s.tx.query(&one).await?;
                let Some(row) = rows.first() else {
                    return Ok(0);
                };
                let spec = bulk::without_values(id, row.try_get("spec").map_err(bad)?)?;
                let set = Record::from([("spec".to_string(), Value::Json(spec))]);
                let jobs = self.internal(automations::JOBS)?;
                let set = query::update(jobs, tenant, id, &set, &Residual::Always)?;
                s.tx.query(&set).await?;
                Ok(1)
            }
            .await
        })
    }

    /// Lets go of a tenant's copies that no repeat can need; how many rows held some. A job that cannot be read does not
    /// keep the others from being emptied: its error comes at the end.
    pub async fn purge_copies(&self, tenant: TenantId) -> PortResult<usize> {
        let mut n = self.k_expired_replays(tenant).await?;
        let mut failed = None;
        for id in self.k_ended_bulk(tenant).await? {
            match self.k_empty_bulk(tenant, id).await {
                Ok(emptied) => n += emptied,
                Err(e) => failed = failed.or(Some(e)),
            }
        }
        match failed {
            Some(e) => Err(e.into()),
            None => Ok(n),
        }
    }
}
