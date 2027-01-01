//! The `scheduling.closed_day` command check (ADR 047, k-move-closed-day): a session the command would put on another
//! local day of its site is refused when that day is closed (the setting `calendar.closed_days` and the holidays of
//! the site's units, [`crate::holidays`]), unless the session allows a closed day (`closed_day_allowed`: a session of
//! a series carries its series' `closed_day_policy` from when it was planned, and no route changes that policy since).
//! The same rule as a one-off's create and a series
//! edit, now on every path that runs the command. It reads as the declared principal `calendar` only, and its refusal
//! names the day, nothing else. A session moved at a school that is not open is refused first ([`crate::open`]).
use kernel_api::{
    CheckCall, CommandCheck, ConfigKey, NaiveDate, PortError, PortResult, Reason, Record, Records,
    RequestCtx, Settings, Value, read, settings,
};

use crate::{holidays, recurrence};

/// The check's declared name (`provides.checks` of the scheduling module).
pub const CLOSED_DAY: &str = "scheduling.closed_day";
const TENANT_ZONE: ConfigKey = ConfigKey("tenant.time_zone");

/// The scheduling module's command checks.
#[derive(Debug, Clone, Copy)]
pub struct OccurrenceChecks {
    calendar: holidays::Reader,
}

impl OccurrenceChecks {
    /// `calendar`: the context of the declared principal [`holidays::PRINCIPAL`] in a tenant.
    pub fn new(calendar: holidays::Reader) -> Self {
        Self { calendar }
    }
}

impl CommandCheck for OccurrenceChecks {
    fn handles(&self, name: &str) -> bool {
        name == CLOSED_DAY
    }

    async fn check<U: Records + Settings>(
        &self,
        unit: &U,
        ctx: &RequestCtx,
        call: &CheckCall<'_>,
    ) -> PortResult<()> {
        let after = call.after;
        let site = read::uuid(after, "site_id")?;
        // Another time or a later end is a new plan, on the same day too: none at a school that is not open.
        let longer = read::time(after, "ends_at")? > read::time(call.before, "ends_at")?;
        if longer || after.get("starts_at") != call.before.get("starts_at") {
            let kind = read::text(after, "kind")?;
            crate::open::check(unit, unit, self.calendar, ctx, (site, &kind)).await?;
        }
        if after.get("closed_day_allowed") == Some(&Value::Bool(true)) {
            return Ok(());
        }
        let tz = recurrence::zone(&settings::text_at(unit, ctx, TENANT_ZONE, site).await?)?;
        let day = |r: &Record| -> PortResult<NaiveDate> {
            Ok(recurrence::local(read::time(r, "starts_at")?, tz).date())
        };
        let to = day(after)?;
        // the same day: nothing new is planned on it (a holiday entered later cancels nothing)
        if day(call.before)? == to {
            return Ok(());
        }
        let closed = holidays::closed_days(unit, unit, self.calendar, ctx, site, (to, to)).await?;
        if closed.contains(&to) {
            return Err(PortError::Refused(
                Reason::new("occurrence.closed_day").with("day", to.to_string()),
            ));
        }
        Ok(())
    }
}
