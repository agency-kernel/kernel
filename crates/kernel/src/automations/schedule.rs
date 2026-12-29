//! A schedule's firings at the tenant's timing (ADR 008 amendment of 22 Dec, point 3): planned at the timing in force,
//! checked again on their first page, and at most one per flow and local date.
//!
//! - **Planned** with the time and days the tenant chose, when the version allows them ([`super::tuning`]).
//! - **Stale:** a firing whose local time or day is no longer the timing in force is skipped (`automation.stale`)
//!   and its replacement planned ([`Kernel::plan_schedule_replacement`]), at a timing change and again on the first
//!   page, whatever the order.
//! - **The day:** the first page takes the day (a unique row for tenant, flow and local date, `automation_days`) in
//!   its own transaction, after the stale check. A second firing of the same day finds the row
//!   (`automation.already_fired_today`); a firing that fails before its commit leaves the day free for its retry.
//!   Only the first page does either: later pages and the run jobs belong to the firing that took the day.
use chrono::{DateTime, NaiveDateTime, NaiveTime, Utc};
use chrono_tz::Tz;
use kernel_api::{Record, TenantId, Value};
use manifest::{AutomationDecl, Trigger, Weekday};

use super::{EventKind, JobEvent, JobKind, NewJob, time, tuning};
use crate::db::Param;
use crate::db::tx::TenantTx;
use crate::query::{self, Binder};
use crate::{Kernel, KernelError};

/// The table of days taken (kernel catalog).
pub(crate) const DAYS: &str = "automation_days";
/// `$2` flow, `$3` local date: whether a firing of the flow ran (or is running) that day.
pub(crate) const DAY_TAKEN: &str =
    "SELECT id FROM automation_days WHERE tenant_id = $1 AND flow = $2 AND day = $3";
/// A firing skipped because one of the same flow already ran that local date.
pub(crate) const ALREADY_FIRED: &str = "automation.already_fired_today";
/// The local date and time format of a firing's key (`sc/<flow>/<date>T<time>`).
const LOCAL: &str = "%Y-%m-%dT%H:%M";

/// The time and days a schedule of version `spec` fires at for the tenant, with its stored timing.
pub(crate) fn timing_of(
    spec: &AutomationDecl,
    timing: &serde_json::Value,
) -> Option<(NaiveTime, Vec<Weekday>)> {
    let Trigger::Schedule { at, days, .. } = &spec.trigger else {
        return None;
    };
    let (at, days, _) = tuning::schedule_for(spec, at, days, timing);
    Some((NaiveTime::parse_from_str(&at, "%H:%M").ok()?, days))
}

/// The key of the firing of `spec` at local `wall`: by local date and time, never the instant, so a tenant that changes
/// its zone after today's firing gets no second one today (lesson C50).
pub(crate) fn firing_key(spec: &AutomationDecl, wall: NaiveDateTime) -> String {
    format!("sc/{}/{}", spec.id, wall.format(LOCAL))
}

/// The local date and time a firing was planned for, read from its key.
pub(crate) fn firing_wall(key: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(key.rsplit('/').next()?, LOCAL).ok()
}

/// The first-page job of the firing of `spec` at `when` (local `wall`).
pub(crate) fn firing_job<'a>(
    spec: &'a AutomationDecl,
    table: &'a str,
    when: DateTime<Utc>,
    wall: NaiveDateTime,
) -> NewJob<'a> {
    let base = firing_key(spec, wall);
    NewJob {
        kind: JobKind::Fanout,
        spec,
        key: base.clone(),
        table,
        record: None,
        event: JobEvent {
            at: Some(when.to_rfc3339()),
            base: Some(base),
            ..JobEvent::of(EventKind::Schedule)
        },
        depth: 0,
        next_at: when,
        planned_at: when,
        dead: None,
    }
}

/// Whether a firing planned for local `wall` is still at the timing in force (`at`, `days`).
pub(crate) fn in_force(wall: NaiveDateTime, at: NaiveTime, days: &[Weekday]) -> bool {
    wall.time() == at && time::day_allowed(wall.date(), days)
}

impl Kernel {
    /// Whether a firing of `flow` ran, or is running, on local `day` (its row is visible or its insert waits).
    pub(crate) async fn day_taken(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        flow: &str,
        day: chrono::NaiveDate,
    ) -> Result<bool, KernelError> {
        let mut b = Binder::new(tenant);
        b.bind(Param::Text(flow.into()));
        b.bind(Param::Date(day));
        Ok(!tx.query(&b.finish(DAY_TAKEN.to_string())).await?.is_empty())
    }

    /// Takes the local `day` for a firing of `flow`, in the firing's transaction: `false` when another firing has it.
    /// A concurrent insert of the same day waits for the other transaction, then finds the row.
    pub(crate) async fn take_day(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        flow: &str,
        day: chrono::NaiveDate,
    ) -> Result<bool, KernelError> {
        let row = Record::from([
            ("flow".to_string(), Value::Text(flow.into())),
            ("day".to_string(), Value::Date(day)),
        ]);
        let (built, _) = query::insert(self.internal(DAYS)?, tenant, &row)?;
        Ok(!tx
            .query(&query::ignoring_duplicates(built))
            .await?
            .is_empty())
    }

    /// Plans the firing that replaces a stale one of `spec` planned for local `stale`, at the timing in force: today,
    /// late, only when the stale firing was itself planned for today, no firing took today, today is a day of the
    /// timing and its new time has passed; otherwise the next firing to come. So a day the flow was never due on,
    /// or one whose firing was skipped as off, gets no firing.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn plan_schedule_replacement(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        spec: &AutomationDecl,
        table: &str,
        stale: NaiveDateTime,
        timing: &serde_json::Value,
        tz: Tz,
        now: DateTime<Utc>,
    ) -> Result<bool, KernelError> {
        let Some((at, days)) = timing_of(spec, timing) else {
            return Ok(false);
        };
        let today = now.with_timezone(&tz).date_naive();
        let late = if stale.date() == today && time::day_allowed(today, &days) {
            match time::resolve_local(today.and_time(at), tz) {
                Some(i) if i <= now && !self.day_taken(tx, tenant, &spec.id, today).await? => {
                    Some(i)
                }
                _ => None,
            }
        } else {
            None
        };
        let Some(when) = late.or_else(|| time::next_firing(now, tz, at, &days)) else {
            return Ok(false);
        };
        // The local date of the firing and the time in force: in a DST gap the instant moves forward, the key
        // keeps the declared wall time, so the firing is still in force when it runs.
        let wall = when.with_timezone(&tz).date_naive().and_time(at);
        let job = firing_job(spec, table, when, wall);
        let key = job.key.clone();
        if self.insert_job(tx, tenant, job).await? {
            return Ok(true);
        }
        // The firing of this time was replaced as stale earlier (the timing changed and is back): it runs again.
        self.revive_or_live(tx, tenant, key, when).await
    }
}
