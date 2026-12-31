//! The days a site is closed (k-holidays-close-days): those of its setting `calendar.closed_days` and its holidays, the
//! periods of kind `holiday` of its own unit or of one above it, for every zone or for the site's own. A holiday that
//! recurs closes the same dates each year from its first on; an archived one closes nothing.
//!
//! The holidays, the unit's line and the site's zone are read as the declared principal `calendar`: whoever plans a
//! session (a tutor reads no unit and no site profile) meets the same closed days, and learns the day refused only.
use std::collections::BTreeSet;

use chrono::{Datelike, Months, NaiveDate, TimeDelta};
use kernel_api::{
    ConfigKey, Dir, ListFilter, ListQuery, Op, PortResult, Record, RecordId, Records, RequestCtx,
    Settings, TenantId, Uuid, Value, read, settings,
};

use crate::periods::{ARCHIVED, ENTITY, LIST_MAX};

/// The declared principal the module reads the calendar as.
pub const PRINCIPAL: &str = "calendar";
/// The context of [`PRINCIPAL`] in a tenant.
pub type Reader = fn(TenantId) -> RequestCtx;
const CLOSED_DAYS: ConfigKey = ConfigKey("calendar.closed_days");
const UNITS: &str = "org_units";
pub(crate) const PROFILES: &str = "site_profiles";
const HOLIDAY: &str = "holiday";

/// The local days from `from` to `to` (both included) on which `site` is closed; the setting's days whatever the range.
pub(crate) async fn closed_days<R: Records, S: Settings>(
    records: &R,
    settings: &S,
    reader: Reader,
    ctx: &RequestCtx,
    site: Uuid,
    (from, to): (NaiveDate, NaiveDate),
) -> PortResult<BTreeSet<NaiveDate>> {
    let mut days = settings::dates_at(settings, ctx, CLOSED_DAYS, site).await?;
    let me = reader(ctx.tenant);
    let mut holidays = in_range(records, settings, &me, from, to).await?;
    if holidays.is_empty() {
        return Ok(days);
    }
    let units = line(records, &me, site).await?;
    let q = ListQuery::default()
        .filter("org_unit_id", Op::Eq, Value::Uuid(site))
        .limit(1);
    let zone = match records.list(&me, PROFILES, q).await?.first() {
        Some(p) => zone_of(p)?,
        None => None,
    };
    for h in holidays.drain(..) {
        let theirs = zone_of(&h)?;
        if units.contains(&read::uuid(&h, "org_unit_id")?) && (theirs.is_none() || theirs == zone) {
            let span = (read::date(&h, "starts_on")?, read::date(&h, "ends_on")?);
            let recurring = h.get("recurring") == Some(&Value::Bool(true));
            days.extend(days_of(span, recurring, (from, to)));
        }
    }
    Ok(days)
}

/// The holidays of the tenant that are not archived and may touch the range, whatever their unit and zone.
async fn in_range<R: Records, S: Settings>(
    records: &R,
    settings: &S,
    me: &RequestCtx,
    from: NaiveDate,
    to: NaiveDate,
) -> PortResult<Vec<Record>> {
    let size = settings::int(settings, me, LIST_MAX).await?;
    let size = u32::try_from(size).unwrap_or(u32::MAX).max(1);
    let mut q = ListQuery::default()
        .filter("kind", Op::Eq, Value::Text(HOLIDAY.into()))
        .filter("starts_on", Op::Le, Value::Date(to))
        .typed(ListFilter::NotIn(
            "status".into(),
            vec![Value::Text(ARCHIVED.into())],
        ))
        .typed(ListFilter::Any(vec![
            ListFilter::Eq("recurring".into(), Value::Bool(true)),
            ListFilter::Range("ends_on".into(), Some(Value::Date(from)), None),
        ]))
        .order("id", Dir::Asc)
        .limit(size);
    let mut out = vec![];
    // Page after page: a holiday left out would plan sessions on it.
    for page in 0.. {
        q.offset = Some(page * size);
        let rows = records.list(me, ENTITY, q.clone()).await?;
        let last = rows.len() < size as usize;
        out.extend(rows);
        if last {
            break;
        }
    }
    Ok(out)
}

/// The units from `unit` up to its root.
async fn line<R: Records>(records: &R, me: &RequestCtx, unit: Uuid) -> PortResult<BTreeSet<Uuid>> {
    let mut line = BTreeSet::new();
    let mut next = Some(unit);
    while let Some(at) = next.filter(|at| line.insert(*at)) {
        let u = records.get(me, UNITS, RecordId(at)).await?;
        next = read::opt_uuid(&u, "parent_id")?;
    }
    Ok(line)
}

/// A zone as it is compared: "a " and "A" are one zone, and an empty one is none.
fn zone_of(r: &Record) -> PortResult<Option<String>> {
    let z = read::opt_text(r, "zone")?.map(|z| z.trim().to_lowercase());
    Ok(z.filter(|z| !z.is_empty()))
}

/// The days of a holiday within the range. A recurring one is moved whole, year by year, so that one over New Year stays
/// in one piece; from 29 February it starts on the 28th in a short year.
fn days_of(
    (first, last): (NaiveDate, NaiveDate),
    recurring: bool,
    (from, to): (NaiveDate, NaiveDate),
) -> BTreeSet<NaiveDate> {
    let years = if recurring {
        (to.year() - first.year()).max(0).unsigned_abs()
    } else {
        0
    };
    let mut out = BTreeSet::new();
    for n in 0..=years {
        let by = Months::new(12 * n);
        let (Some(a), Some(b)) = (first.checked_add_months(by), last.checked_add_months(by)) else {
            break;
        };
        let (mut day, end) = (a.max(from), b.min(to));
        while day <= end {
            out.insert(day);
            day += TimeDelta::days(1);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn all(span: (&str, &str), recurring: bool, range: (&str, &str)) -> Vec<String> {
        days_of((d(span.0), d(span.1)), recurring, (d(range.0), d(range.1)))
            .iter()
            .map(|x| x.to_string())
            .collect()
    }

    /// A holiday comes back each year from its first on, whole over New Year, its last day included; one that does not
    /// recur closes its own dates only.
    #[test]
    fn a_holiday_closes_its_days_each_year() {
        let year = ("2026-09-01", "2027-06-30");
        let winter = ("2024-12-30", "2025-01-02");
        assert_eq!(
            all(winter, true, year),
            ["2026-12-30", "2026-12-31", "2027-01-01", "2027-01-02"],
            "a recurring holiday over New Year is cut"
        );
        assert!(
            all(winter, false, year).is_empty(),
            "a holiday that does not recur comes back"
        );
        assert!(all(("2028-05-01", "2028-05-01"), true, year).is_empty());
        assert_eq!(
            all(("2024-02-29", "2024-02-29"), true, year),
            ["2027-02-28"]
        );
        assert_eq!(
            all(("2026-08-20", "2026-09-02"), false, year),
            ["2026-09-01", "2026-09-02"]
        );
    }
}
