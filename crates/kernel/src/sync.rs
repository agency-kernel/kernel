//! One round for everything that keeps an outside service in step with an agency's people: the CRM (ADR 041), the training
//! platform (ADR 044). Such a sync has a leased table with one row per person there or to be there. It says how its rows
//! become due ([`Link::plan_in`]) and what one row's turn is ([`Link::turn`]); what must never differ between two of
//! them is here: a bounded batch, a row worked on by one worker only, a try again later, the stop between two rows and
//! the rows given back at the end.
use std::sync::Arc;

use chrono::{DateTime, Utc};
use kernel_api::{
    Cause, ConfigKey, PortError, PortResult, Reason, Record, RequestCtx, TenantId, Value, settings,
};
use uuid::Uuid;

use crate::db::Param;
use crate::db::tx::TenantTx;
use crate::lease::{ClaimSpec, LeasedTable, Release, Stop, backoff};
use crate::query::Binder;
use crate::{Kernel, KernelError};

const BATCH: ConfigKey = ConfigKey("automations.batch");
const LEASE: ConfigKey = ConfigKey("automations.lease_seconds");
const MAX_ATTEMPTS: ConfigKey = ConfigKey("automations.max_attempts");
const RETRY_BASE: ConfigKey = ConfigKey("automations.retry_base_seconds");
const RETRY_MAX: ConfigKey = ConfigKey("automations.retry_max_seconds");

/// A claimed row, as the round needs it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Row {
    /// Its id, and the person's key at the service.
    pub key: Uuid,
    pub attempts: i64,
}

impl Row {
    pub(crate) fn of(r: &Record) -> Result<Self, KernelError> {
        let (Some(Value::Uuid(key)), Some(Value::Int(attempts))) = (r.get("id"), r.get("attempts"))
        else {
            return Err(KernelError::Db("sync row".into()));
        };
        Ok(Self {
            key: *key,
            attempts: *attempts,
        })
    }
}

/// What a round of the service did for a tenant: the part of [`Link`] the worker sees.
pub trait Reports {
    type Report: Default + Send;
}

/// What one service adds to the round.
pub(crate) trait Link: Reports + Send + Sync + Sized {
    const QUEUE: &'static LeasedTable;
    /// The reason of a row given up for now.
    const GAVE_UP: &'static str;
    type Held: Send + Sync;

    /// Whether the pack has this sync at all.
    fn declared(k: &Kernel) -> bool;

    /// Makes due what is due, adding the people not known yet.
    fn plan_in(
        k: &Kernel,
        tx: &TenantTx,
        tenant: TenantId,
        now: DateTime<Utc>,
        batch: i64,
    ) -> impl Future<Output = Result<(), KernelError>> + Send;

    fn held(row: Row, record: &Record) -> Result<Self::Held, KernelError>;

    /// One row's turn, its lease just made longer. It ends the row itself, with [`Round::write`]; an error gives it
    /// back for a later try.
    fn turn(
        round: &Round<Self>,
        ctx: &RequestCtx,
        held: &Self::Held,
        now: DateTime<Utc>,
        report: &mut Self::Report,
    ) -> impl Future<Output = PortResult<()>> + Send;

    /// `n` more are tried again later.
    fn failed(report: &mut Self::Report, n: usize);
}

/// The worker's side of one sync.
pub struct Round<L> {
    pub(crate) kernel: Arc<Kernel>,
    pub(crate) link: L,
    owner: Uuid,
    stop: Stop,
}

impl<L> Round<L> {
    pub(crate) fn of(kernel: Arc<Kernel>, link: L) -> Self {
        Self {
            kernel,
            link,
            owner: Uuid::new_v4(),
            stop: Stop::default(),
        }
    }

    /// Stops between two people when `stop` is requested.
    pub fn with_stop(mut self, stop: Stop) -> Self {
        self.stop = stop;
        self
    }

    /// Writes `sql` with `$2` the row's id, `$3` the lease's owner and `more` from `$4`. `false`: another worker has the
    /// row now.
    pub(crate) async fn write(
        &self,
        tenant: TenantId,
        sql: &str,
        row: Row,
        more: Vec<Param>,
    ) -> Result<bool, KernelError> {
        let mut b = Binder::new(tenant);
        b.bind(Param::Uuid(row.key));
        b.bind(Param::Uuid(self.owner));
        for p in more {
            b.bind(p);
        }
        self.kernel.lease_write(tenant, b.finish(sql.into())).await
    }
}

// The services are the kernel's own: nobody outside adds one.
#[allow(private_bounds)]
impl<L: Link> Round<L> {
    /// One bounded round for one tenant.
    pub async fn run_once(&self, tenant: TenantId) -> PortResult<L::Report> {
        let k = &*self.kernel;
        let mut rep = L::Report::default();
        if self.stop.requested() || !L::declared(k) {
            return Ok(rep);
        }
        let ctx = RequestCtx::system(tenant, Cause::Timer);
        let now = k.due_now(tenant).await?;
        let batch = settings::int(k, &ctx, BATCH).await?;
        let tx = k.begin(tenant, true).await?;
        let planned = L::plan_in(k, &tx, tenant, now, batch).await;
        Kernel::end(tx, planned).await?;
        let lease_secs = settings::int(k, &ctx, LEASE).await?;
        let gave_up = Reason::new(L::GAVE_UP);
        let spec = ClaimSpec {
            owner: self.owner,
            lease_secs,
            batch,
            now,
            max_attempts: settings::int(k, &ctx, MAX_ATTEMPTS).await?,
            exhausted: &gave_up,
        };
        let claim = k.lease_claim(L::QUEUE, tenant, &spec).await?;
        L::failed(&mut rep, claim.dead);
        for record in &claim.rows {
            if self.stop.requested() {
                k.lease_release_owned(L::QUEUE, tenant, self.owner, None)
                    .await?;
                break;
            }
            let row = Row::of(record)?;
            let held = L::held(row, record)?;
            // A row another worker took is theirs to finish.
            if !k
                .lease_touch(L::QUEUE, tenant, row.key, self.owner, lease_secs)
                .await?
            {
                continue;
            }
            let Err(e) = L::turn(self, &ctx, &held, now, &mut rep).await else {
                continue;
            };
            L::failed(&mut rep, 1);
            let base = settings::int(k, &ctx, RETRY_BASE).await?;
            let max = settings::int(k, &ctx, RETRY_MAX).await?;
            let reason = match &e {
                PortError::Refused(r) | PortError::Invalid(r) | PortError::Unavailable(r) => {
                    Some(r)
                }
                _ => None,
            };
            let later = Release {
                state: L::QUEUE.ready,
                next_at: now + backoff(base, max, row.attempts),
                reason,
                give_back: false,
            };
            k.lease_release(L::QUEUE, tenant, row.key, self.owner, later)
                .await?;
        }
        Ok(rep)
    }

    /// One bounded round for every tenant; a failing one does not stop the others.
    pub async fn run_all(&self) -> Vec<(TenantId, PortResult<L::Report>)> {
        let tenants = match self.kernel.tenant_ids().await {
            Ok(t) => t,
            Err(e) => return vec![(TenantId(Uuid::nil()), Err(e.into()))],
        };
        let mut out = vec![];
        for t in tenants {
            if self.stop.requested() {
                break;
            }
            out.push((t, self.run_once(t).await));
        }
        out
    }

    /// Gives back every row this worker still holds (see `Automations::release_held`).
    pub async fn release_held(&self) -> Vec<(TenantId, PortResult<usize>)> {
        let tenants = match self.kernel.tenant_ids().await {
            Ok(t) => t,
            Err(e) => return vec![(TenantId(Uuid::nil()), Err(e.into()))],
        };
        let mut out = vec![];
        for t in tenants {
            let r = self
                .kernel
                .lease_release_owned(L::QUEUE, t, self.owner, None);
            out.push((t, r.await.map_err(Into::into)));
        }
        out
    }
}
