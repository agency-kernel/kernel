//! A remote pair with no session for a while goes inactive by itself (k-pair-lifecycle), and active again once one is
//! planned. Off unless the agency turns it on (`engagement.pause_quiet`), after `engagement.quiet_days` days with no
//! session of its two people held, under way or planned. A pair that has not started yet, or that someone changed or
//! resumed within those days, is left alone. No session is due between two school years, so nothing is paused then, nor
//! before the current one has run for as many days. A pair paused here is marked (`auto_paused`); staff who pause or resume it clear the mark, so nothing undoes their choice.
use std::sync::Arc;

use chrono::Duration;
use kernel_api::{
    Clock, ConfigKey, DateTime, Dir, ListQuery, NaiveDate, Op, PortError, PortResult, Record,
    RecordId, Records, RequestCtx, Settings, Utc, Uuid, Value, read, settings,
};
use manifest::Manifest;

use crate::checks::opt_date;
use crate::{BLUEPRINT, ENTITY, PAIR_FIELD, Slot, VOID_ONE, bound, periods, recurrence};

/// The declared principal that does it (`automations.yaml`; its rights: `policies.d/pair-quiet.cedar`).
pub const PRINCIPAL: &str = "pair_quiet";
const ON: ConfigKey = ConfigKey("engagement.pause_quiet");
const DAYS: ConfigKey = ConfigKey("engagement.quiet_days");
const ZONE: ConfigKey = ConfigKey("tenant.time_zone");
const PAGE: ConfigKey = ConfigKey("occurrence.participations_read_max");
const PEOPLE: [&str; 2] = ["provider_id", "beneficiary_id"];
/// The mode of the pairs it is about: a pair taught at a school is followed by its staff.
const REMOTE: &str = "remote";
/// The commands that pause a pair for want of sessions, and take it up again.
pub(crate) const QUIET: Slot = Slot("quiet");
pub(crate) const AWAKE: Slot = Slot("awake");

/// The pairs' table, the two commands and the states they lead to, and the states of a session that say it is to come
/// or called off: all the pack's.
struct Names {
    pairs: String,
    pause: String,
    resume: String,
    active: String,
    paused: String,
    planned: String,
    called_off: String,
}

pub struct QuietPairs<R, S> {
    pub records: R,
    pub settings: S,
    pub clock: Arc<dyn Clock>,
    pub manifest: &'static Manifest,
}

/// What one run did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Swept {
    pub paused: Vec<Uuid>,
    pub resumed: Vec<Uuid>,
    /// The pairs whose command failed, and why: each is tried again on the next run, and none stops the others.
    pub failed: Vec<(Uuid, String)>,
}

impl<R: Records, S: Settings> QuietPairs<R, S> {
    /// Resumes, then pauses, the pairs of one agency. `ctx` is [`PRINCIPAL`] there. Running it again changes nothing
    /// more; a pair someone changes meanwhile is left to the next run.
    pub async fn sweep(&self, ctx: &RequestCtx) -> PortResult<Swept> {
        let mut out = Swept::default();
        if self.settings.setting(ctx, ON).await?.as_bool() != Some(true) {
            return Ok(out);
        }
        let n = &self.names()?;
        let pairs = n.pairs.as_str();
        let now = self.clock.now(ctx.tenant);
        let remote = |status: &str| {
            ListQuery::default()
                .filter("delivery_mode", Op::Eq, Value::Text(REMOTE.into()))
                .filter("status", Op::Eq, Value::Text(status.into()))
        };

        let marked = remote(&n.paused).filter("auto_paused", Op::Eq, Value::Bool(true));
        for p in self.all(ctx, pairs, marked).await? {
            // Another active pair of the two may be why this one is quiet, and the session its.
            let twin = both(&p, ListQuery::default())?.filter(
                "status",
                Op::Eq,
                Value::Text(n.active.clone()),
            );
            if self.has_session(ctx, n, &p, now, true).await? && self.none(ctx, pairs, twin).await?
            {
                let done = self.run(ctx, pairs, &p, &n.resume).await;
                note(&p, done, &mut out.resumed, &mut out.failed)?;
            }
        }

        let zone = recurrence::zone(&settings::text(&self.settings, ctx, ZONE).await?)?;
        let day = |t| recurrence::local(t, zone).date();
        let Some(year) = self.year(ctx, day(now)).await? else {
            return Ok(out);
        };
        let since = now - Duration::days(settings::int(&self.settings, ctx, DAYS).await?);
        if year.is_some_and(|(_, last)| day(since) < last) {
            return Ok(out);
        }
        let quiet = remote(&n.active)
            .filter("starts_on", Op::Le, Value::Date(day(since)))
            .filter("updated_at", Op::Le, Value::Time(since));
        for p in self.all(ctx, pairs, quiet).await? {
            let over = opt_date(&p, "commitment_ends_on")?
                .is_some_and(|end| year.is_some_and(|(first, _)| end < first));
            if !over && !self.has_session(ctx, n, &p, since, false).await? {
                let done = self.run(ctx, pairs, &p, &n.pause).await;
                note(&p, done, &mut out.paused, &mut out.failed)?;
            }
        }
        Ok(out)
    }

    fn names(&self) -> PortResult<Names> {
        let m = self.manifest;
        let no = |what: &str| PortError::Internal(format!("{what} is not declared"));
        let sessions = m.blueprint(BLUEPRINT).ok_or_else(|| no(BLUEPRINT))?;
        let entity = sessions.field(PAIR_FIELD).and_then(|f| f.ref_to.as_deref());
        let pair = entity
            .and_then(|e| m.blueprint(e))
            .ok_or_else(|| no(PAIR_FIELD))?;
        let to = |b: &manifest::Blueprint, command: &str| {
            let to = b.commands.get(command).and_then(|c| c.to.clone());
            to.ok_or_else(|| no(command))
        };
        let (pause, resume) = (bound(m, QUIET)?.command, bound(m, AWAKE)?.command);
        let first = sessions.lifecycle.as_ref().map(|l| l.initial.clone());
        Ok(Names {
            pairs: pair.table.clone(),
            active: to(pair, &resume)?,
            paused: to(pair, &pause)?,
            pause,
            resume,
            planned: first.ok_or_else(|| no("lifecycle"))?,
            called_off: to(sessions, &bound(m, VOID_ONE)?.command)?,
        })
    }

    /// The first days of the school years `today` is in, the earliest and the latest (its schools may differ): `None`
    /// between two years, `Some(None)` for an agency that keeps none.
    async fn year(
        &self,
        ctx: &RequestCtx,
        today: NaiveDate,
    ) -> PortResult<Option<Option<(NaiveDate, NaiveDate)>>> {
        let q = ListQuery::default().filter("kind", Op::Eq, Value::Text("school_year".into()));
        let mut years = vec![];
        for y in self.all(ctx, periods::ENTITY, q).await? {
            if read::text(&y, "status")? != periods::ARCHIVED {
                years.push((read::date(&y, "starts_on")?, read::date(&y, "ends_on")?));
            }
        }
        if years.is_empty() {
            return Ok(Some(None));
        }
        let held = years.iter().filter(|(a, z)| *a <= today && today <= *z);
        let starts: Vec<NaiveDate> = held.map(|(a, _)| *a).collect();
        let ends = starts.iter().min().zip(starts.iter().max());
        Ok(ends.map(|(first, last)| Some((*first, *last))))
    }

    /// Every record of `q`, page after page until one is empty (the platform may cut a page shorter
    /// than asked): read whole before the first change, which would shift the next page.
    async fn all(&self, ctx: &RequestCtx, table: &str, q: ListQuery) -> PortResult<Vec<Record>> {
        let page = settings::int(&self.settings, ctx, PAGE).await?;
        let page = u32::try_from(page).unwrap_or(u32::MAX).max(1);
        let mut q = q.order("id", Dir::Asc).limit(page);
        let mut out = vec![];
        loop {
            let rows = self.records.list(ctx, table, q.clone()).await?;
            if rows.is_empty() {
                return Ok(out);
            }
            out.extend(rows);
            q.offset = Some(u32::try_from(out.len()).unwrap_or(u32::MAX));
        }
    }

    async fn none(&self, ctx: &RequestCtx, table: &str, q: ListQuery) -> PortResult<bool> {
        Ok(self.records.list(ctx, table, q.limit(1)).await?.is_empty())
    }

    /// Runs `command` on the pair as it was read; `false` when it changed since.
    async fn run(
        &self,
        ctx: &RequestCtx,
        pairs: &str,
        p: &Record,
        command: &str,
    ) -> PortResult<bool> {
        let id = RecordId(read::uuid(p, "id")?);
        let version = Value::Int(read::int(p, manifest::VERSION)?);
        let as_read = Record::from([(manifest::VERSION.to_string(), version)]);
        let run = (self.records).command(ctx, pairs, id, command, Record::new(), as_read);
        match run.await {
            Ok(_) => Ok(true),
            Err(PortError::Refused(_) | PortError::NotFound) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Whether the two people of the pair have a remote session that ends after `after`: one still planned
    /// (`planned`), or one in any state but cancelled.
    async fn has_session(
        &self,
        ctx: &RequestCtx,
        n: &Names,
        p: &Record,
        after: DateTime<Utc>,
        planned: bool,
    ) -> PortResult<bool> {
        let of = both(p, ListQuery::default())?
            .filter("delivery_mode", Op::Eq, Value::Text(REMOTE.into()))
            .filter("ends_at", Op::Gt, Value::Time(after));
        // Either side of the one state that does not count: the list has no "is not".
        let states: &[(Op, &str)] = match planned {
            true => &[(Op::Eq, &n.planned)],
            false => &[(Op::Lt, &n.called_off), (Op::Gt, &n.called_off)],
        };
        for (op, state) in states {
            let q = (of.clone()).filter("status", *op, Value::Text((*state).into()));
            if !self.none(ctx, ENTITY, q).await? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Files what became of the pair `p`: changed (`done`), left as it was, or `failed`.
fn note(
    p: &Record,
    ran: PortResult<bool>,
    done: &mut Vec<Uuid>,
    failed: &mut Vec<(Uuid, String)>,
) -> PortResult<()> {
    let id = read::uuid(p, "id")?;
    match ran {
        Ok(true) => done.push(id),
        Ok(false) => {}
        Err(e) => failed.push((id, e.reason().to_string())),
    }
    Ok(())
}

/// `q` on the records that name both people of the pair.
fn both(p: &Record, q: ListQuery) -> PortResult<ListQuery> {
    PEOPLE.iter().try_fold(q, |q, f| {
        Ok(q.filter(f, Op::Eq, Value::Uuid(read::uuid(p, f)?)))
    })
}
