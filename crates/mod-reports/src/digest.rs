//! The daily site staff report: per site, what is overdue, due that day, handed in and waiting for validation,
//! returned to its author, and validated that day. Always computed for the reader, under their own view rule: a
//! coordinator counts only the sections of the sites they may see, and the daily notice (an automation) carries no
//! number, only the invitation to read it (a message never holds data its reader could not read at that moment).
//!
//! "That day" is the local day of the tenant's zone (23 or 25 hours across a DST change); "overdue" is as of now.
use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, Utc};
use kernel_api::{ListQuery, Op, PortResult, Record, RequestCtx, Uuid, Value, read, settings};

use crate::{CLEARANCE, DIGEST_READ_MAX, HANDOVER, Reporting, Slot, TIME_ZONE, f, limit, time};

/// The slot of the module that owns the sessions.
const VOID_ONE: &str = "void_one";

/// Counts for one site.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SiteCounts {
    /// Drafts whose deadline has passed.
    pub overdue: u32,
    /// Drafts due during the day.
    pub due_today: u32,
    /// Drafts sent back to their author (returned or reopened) and not handed in again.
    pub returned: u32,
    /// Handed in, waiting for validation.
    pub awaiting_validation: u32,
    /// Validated during the day.
    pub cleared_today: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Digest {
    pub day: NaiveDate,
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
    pub sites: BTreeMap<Uuid, SiteCounts>,
    /// A list read reached `report.digest_read_max`: the counts are a lower bound.
    pub truncated: bool,
}

/// The status values the digest counts, read from the section blueprint's lifecycle (its initial state, the
/// command bound to `handover` leads to and the one bound to `clearance` leads to), never from code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct States {
    pub field: String,
    pub draft: String,
    pub handed_in: String,
    pub validated: String,
    /// The session's states in which its report is frozen: nobody is waited for (called off, put away).
    pub frozen: Vec<String>,
}

impl<R: kernel_api::Records, S: kernel_api::Settings, C: kernel_api::Clock> Reporting<R, S, C> {
    /// The report of `day` (default: today in the tenant's zone) for `caller`.
    pub async fn digest(
        &self,
        caller: &RequestCtx,
        states: &States,
        day: Option<NaiveDate>,
    ) -> PortResult<Digest> {
        let tz = time::zone(&settings::text(&self.settings, caller, TIME_ZONE).await?)?;
        let now = self.clock.now(caller.tenant);
        let day = day.unwrap_or_else(|| time::local_date(now, tz));
        let (from, to) = time::day_bounds(day, tz);
        let max = limit(&self.settings, caller, DIGEST_READ_MAX).await?;
        let mut truncated = false;
        let mut read_state =
            async |state: &str, extra: &[(&str, Op, Value)]| -> PortResult<Vec<Record>> {
                let mut q = ListQuery::default()
                    .filter(&states.field, Op::Eq, Value::Text(state.into()))
                    .limit(max + 1);
                for (field, op, v) in extra {
                    q = q.filter(field, *op, v.clone());
                }
                let mut rows = self.records.list(caller, &self.tables.sections, q).await?;
                if rows.len() > max as usize {
                    rows.truncate(max as usize);
                    truncated = true;
                }
                Ok(rows)
            };
        let drafts = read_state(&states.draft, &[]).await?;
        let handed_in = read_state(&states.handed_in, &[]).await?;
        let validated = read_state(
            &states.validated,
            &[
                (f::VALIDATED, Op::Ge, Value::Time(from)),
                (f::VALIDATED, Op::Lt, Value::Time(to)),
            ],
        )
        .await?;
        let mut sites: BTreeMap<Uuid, SiteCounts> = BTreeMap::new();
        let frozen =
            |r: &Record| -> PortResult<bool> {
                Ok(read::opt_text(r, f::OCCURRENCE_STATUS)?
                    .is_some_and(|s| states.frozen.contains(&s)))
            };
        for r in &drafts {
            if frozen(r)? {
                continue;
            }
            let c = sites.entry(read::uuid(r, f::SITE)?).or_default();
            let due = read::time(r, f::DUE)?;
            if due < now {
                c.overdue += 1;
            }
            if from <= due && due < to {
                c.due_today += 1;
            }
            if read::opt_time(r, f::RETURNED)?.is_some() {
                c.returned += 1;
            }
        }
        for r in &handed_in {
            if frozen(r)? {
                continue;
            }
            sites
                .entry(read::uuid(r, f::SITE)?)
                .or_default()
                .awaiting_validation += 1;
        }
        for r in &validated {
            sites
                .entry(read::uuid(r, f::SITE)?)
                .or_default()
                .cleared_today += 1;
        }
        Ok(Digest {
            day,
            from,
            to,
            sites,
            truncated,
        })
    }
}

/// The table of the sessions, its lifecycle field and the state of one called off.
pub(crate) fn called_off(m: &manifest::Manifest) -> PortResult<(&str, &str, &str)> {
    let found = m.modules.iter().find_map(|md| md.binding(VOID_ONE));
    let found = found.and_then(|b| {
        let bp = m.blueprint(&b.entity)?;
        let off = bp.commands.get(&b.command)?.to.as_deref()?;
        Some((
            bp.table.as_str(),
            bp.lifecycle.as_ref()?.field.as_str(),
            off,
        ))
    });
    found.ok_or_else(|| crate::wiring(format!("no command is bound to {VOID_ONE}")))
}

/// The state the command another module binds to `void_one` leads to (called off), and the final ones it goes on to
/// (put away).
fn frozen(m: &manifest::Manifest) -> PortResult<Vec<String>> {
    let b = m.modules.iter().find_map(|md| md.binding(VOID_ONE));
    let found = b.and_then(|b| {
        let commands = &m.blueprint(&b.entity)?.commands;
        let off = commands.get(&b.command)?.to.clone()?;
        let last = |to: &String| !commands.values().any(|c| c.from.contains(to));
        let after = commands.values().filter(|c| c.from.contains(&off));
        let after = after.filter_map(|c| c.to.clone()).filter(last);
        Some(after.chain([off.clone()]).collect())
    });
    found.ok_or_else(|| crate::wiring(format!("no command is bound to {VOID_ONE}")))
}

impl States {
    /// The states of the section blueprint: its initial one, and where the commands bound to the slots `handover`
    /// and `clearance` lead.
    pub fn of(m: &manifest::Manifest) -> PortResult<Self> {
        let bp = crate::section_blueprint(m)?;
        let lc = bp
            .lifecycle
            .as_ref()
            .ok_or_else(|| crate::wiring(format!("{} has no lifecycle", bp.entity)))?;
        let to = |slot: Slot| -> PortResult<String> {
            let (b, command) = crate::bound(m, slot)?;
            b.commands
                .get(&command)
                .filter(|_| b.entity == bp.entity)
                .and_then(|c| c.to.clone())
                .ok_or_else(|| {
                    crate::wiring(format!(
                        "slot {}: no command {command} on {}",
                        slot.0, bp.entity
                    ))
                })
        };
        Ok(Self {
            field: lc.field.clone(),
            draft: lc.initial.clone(),
            handed_in: to(HANDOVER)?,
            validated: to(CLEARANCE)?,
            frozen: frozen(m)?,
        })
    }
}
