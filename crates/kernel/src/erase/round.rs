//! The worker's part of an erase (ADR 048 points 7 and 8): it starts the requests that are due and empties what the
//! agency keeps of the people whose erase has started, until a whole pass finds nothing.
//!
//! - Where a pass stands is not stored: a second one changes nothing, so a worker that crashes, or is asked to stop,
//!   leaves nothing half done, and another one begins again.
//! - The row of the request is held during each step, so two workers never empty the same person at once.
//! - A request that has to wait (refused, a message on its way, a removal elsewhere, an error) is given a time, so it
//!   neither keeps the others back nor is asked at every round.
use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::{Cause, PortResult, RequestCtx, TenantId};
use uuid::Uuid;

use super::{At, Person, Stepped, rows};
use crate::db::Param;
use crate::error::DbResult;
use crate::lease::Stop;
use crate::query::Built;
use crate::session::{CONTENDED_RETRIES, Session, unit};
use crate::{Kernel, KernelError};

/// What a worker holds, or another writer, is over soon.
const SOON: TimeDelta = TimeDelta::minutes(1);
/// A refusal, a removal elsewhere and an error take someone's time. And no write lives this long: one let in before the
/// start, by a writer that does not ask [`super::gone`], is there to be found by the look that ends the erase.
const LATER: TimeDelta = TimeDelta::hours(1);
/// One pass that empties and one that finds nothing left; the rest is for another round.
const PASSES: usize = 2;
/// How many people one round looks at, so the messages of an agency that erases many do not wait for all of them.
const PEOPLE: i64 = 10;

const DUE: &str = "SELECT id, person_id, started_at FROM erasures WHERE tenant_id = $1 AND ended_at IS NULL \
     AND held_at IS NULL AND due_at <= $2 AND coalesce(next_at, due_at) <= $2 \
     ORDER BY coalesce(next_at, due_at), id LIMIT $3";
const NEXT: &str = "UPDATE erasures SET next_at = $3 WHERE tenant_id = $1 AND id = $2 AND ended_at IS NULL RETURNING id";
/// The request, for the time of one step: none when another worker has it, or it is over.
const TAKE: &str = "SELECT id FROM erasures WHERE tenant_id = $1 AND id = $2 AND started_at IS NOT NULL AND ended_at IS NULL \
     FOR UPDATE SKIP LOCKED";
const COUNT: &str = "UPDATE erasures SET emptied = coalesce(emptied, 0) + $3 WHERE tenant_id = $1 AND id = $2 RETURNING id";
/// The CRM and the training platform have let every one of these records go.
const OVER: &str = "UPDATE erasures SET ended_at = $3, next_at = NULL WHERE tenant_id = $1 AND id = $2 \
     AND started_at IS NOT NULL AND ended_at IS NULL \
     AND NOT EXISTS (SELECT 1 FROM crm_people c WHERE c.tenant_id = $1 AND c.person_id = ANY($4)) \
     AND NOT EXISTS (SELECT 1 FROM training_people p WHERE p.tenant_id = $1 AND p.person_id = ANY($4)) RETURNING id";

pub(super) const SQL: [&str; 5] = [DUE, NEXT, TAKE, COUNT, OVER];

/// How a visit to one request left it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Left {
    /// It is over, someone else has it, or a worker goes on with it at its next round.
    Alone,
    /// To be looked at again after this long.
    For(TimeDelta),
}

impl Kernel {
    /// One round for every agency; a failing one does not stop the others. How many requests ended.
    pub async fn erase_all(&self, stop: &Stop) -> Vec<(TenantId, PortResult<usize>)> {
        let tenants = match self.tenant_ids().await {
            Ok(t) => t,
            Err(e) => return vec![(TenantId(Uuid::nil()), Err(e.into()))],
        };
        let mut out = vec![];
        for t in tenants {
            if stop.requested() {
                break;
            }
            out.push((t, self.erase_round(t, stop).await.map_err(Into::into)));
        }
        out
    }

    pub(crate) async fn erase_round(
        &self,
        tenant: TenantId,
        stop: &Stop,
    ) -> Result<usize, KernelError> {
        let ctx = RequestCtx::system(tenant, Cause::Timer);
        let due = unit!(self, &ctx, true, |s| self.erases_due(s, tenant).await)?;
        let (mut ended, mut failed) = (0, None);
        for (id, person, started) in due {
            if stop.requested() {
                break;
            }
            let left = match self.erase_visit(&ctx, id, person, started, stop).await {
                Ok((over, left)) => {
                    ended += usize::from(over);
                    left
                }
                Err(KernelError::Contended(_)) => Left::For(SOON),
                // It did not start: the request says why, and staff read it there.
                Err(KernelError::Refused(_) | KernelError::Invalid(_)) => Left::For(LATER),
                Err(e) => {
                    failed = Some(e);
                    Left::For(LATER)
                }
            };
            if let Left::For(wait) = left {
                let at = Param::Time(self.clock.now(tenant) + wait);
                unit!(self, &ctx, true, |s| on(
                    s,
                    NEXT,
                    tenant,
                    id,
                    vec![at.clone()]
                )
                .await)?;
            }
        }
        failed.map_or(Ok(ended), Err)
    }

    /// The requests to look at now, the longest waiting first: id, person, and when the work started.
    pub(crate) async fn erases_due(
        &self,
        s: &Session,
        tenant: TenantId,
    ) -> Result<Vec<(Uuid, Uuid, Option<DateTime<Utc>>)>, KernelError> {
        let params = vec![
            Param::Uuid(tenant.0),
            Param::Time(self.clock.now(tenant)),
            Param::Int8(PEOPLE),
        ];
        let sql = DUE.to_string();
        let found = s.tx.query(&Built { sql, params }).await?;
        let each = found
            .iter()
            .map(|r| Ok((r.try_get(0).db()?, r.try_get(1).db()?, r.try_get(2).db()?)));
        each.collect()
    }

    /// Starts one request, or goes on with it. Whether it is over, and when to look again. `Refused` and `Invalid` are
    /// of the start only.
    pub(crate) async fn erase_visit(
        &self,
        ctx: &RequestCtx,
        id: Uuid,
        person: Uuid,
        started: Option<DateTime<Utc>>,
        stop: &Stop,
    ) -> Result<(bool, Left), KernelError> {
        let mut person = person;
        if started.is_none() {
            match self.erase_start(ctx, person).await? {
                Some(e) => person = e.whom.person,
                // Called off or held meanwhile.
                None => return Ok((false, Left::Alone)),
            }
        }
        let settled = started.is_some_and(|at| at + LATER <= self.clock.now(ctx.tenant));
        let work = self.erase_work(ctx, id, person, settled, stop).await;
        // Nobody reads why a started erase is refused by a table: that is an error of ours, and is told as one.
        work.map_err(|e| match e {
            KernelError::Refused(r) | KernelError::Invalid(r) => {
                KernelError::Db(format!("erase {id}: {}", r.code))
            }
            e => e,
        })
    }

    async fn erase_work(
        &self,
        ctx: &RequestCtx,
        id: Uuid,
        person: Uuid,
        settled: bool,
        stop: &Stop,
    ) -> Result<(bool, Left), KernelError> {
        let ids = unit!(self, ctx, true, |s| self
            .everyone_they_are(s, ctx.tenant, person)
            .await)?;
        let who = Person { ids, login: None };
        for _ in 0..PASSES {
            let mut changed = 0;
            let mut at = Some(At::default());
            while let Some(here) = at {
                if stop.requested() {
                    return Ok((false, Left::Alone));
                }
                let step = unit!(self, ctx, true, |s| self
                    .erase_step_of(s, ctx, id, &who, here)
                    .await)?;
                let Some(step) = step else {
                    return Ok((false, Left::Alone));
                };
                if step.busy {
                    return Ok((false, Left::For(SOON)));
                }
                changed += step.changed;
                at = step.next;
            }
            if changed == 0 {
                if !settled {
                    return Ok((false, Left::For(LATER)));
                }
                let now = self.clock.now(ctx.tenant);
                let over = unit!(self, ctx, true, |s| self
                    .erase_end(s, ctx, id, &who, now)
                    .await)?;
                return Ok((over, if over { Left::Alone } else { Left::For(LATER) }));
            }
        }
        Ok((false, Left::Alone))
    }

    /// One step under the lock of the request; `None`: it is not ours to do.
    async fn erase_step_of(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        id: Uuid,
        who: &Person,
        at: At,
    ) -> Result<Option<Stepped>, KernelError> {
        if on(s, TAKE, ctx.tenant, id, vec![]).await? == 0 {
            return Ok(None);
        }
        let step = self.erase_step(s, ctx, who, at).await?;
        if step.changed > 0 {
            let n = i64::try_from(step.changed).unwrap_or(i64::MAX);
            on(s, COUNT, ctx.tenant, id, vec![Param::Int8(n)]).await?;
        }
        Ok(Some(step))
    }

    /// Ends the request, with an entry in the trail; `false`: another system still has the person.
    async fn erase_end(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        id: Uuid,
        who: &Person,
        now: DateTime<Utc>,
    ) -> Result<bool, KernelError> {
        let rest = vec![Param::Time(now), Param::UuidArray(who.ids.clone())];
        if on(s, OVER, ctx.tenant, id, rest).await? == 0 {
            return Ok(false);
        }
        let t = self.internal("erasures")?;
        self.trail(&s.tx, ctx, t, id, super::close::ERASE, None, None, None)
            .await?;
        Ok(true)
    }
}

/// Runs `sql` on the request `id`: how many rows it gave back.
async fn on(
    s: &Session,
    sql: &str,
    tenant: TenantId,
    id: Uuid,
    rest: Vec<Param>,
) -> Result<usize, KernelError> {
    let mut params = vec![Param::Uuid(tenant.0), Param::Uuid(id)];
    params.extend(rest);
    rows(s, sql, params).await
}
