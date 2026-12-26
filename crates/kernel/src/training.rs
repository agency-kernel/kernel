//! Who is enrolled on an agency's training platform, and when (ADR 044, part 2). `training_people` has one row per person
//! enrolled or to enrol: its id is the person's key on the platform, and it stays until the platform accepted the
//! person's removal, so a removal is never lost. [`Enrolment`] adds the people the pack names once the agency switches
//! enrolment on, and looks at each again every `training.check_hours`: enrolled again (which changes nothing when all is
//! as it was), removed, or left. Nothing of the person is stored.
use std::sync::Arc;

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use kernel_api::training::{Trainee, Training};
use kernel_api::{
    Cause, ConfigKey, PortError, PortResult, Reason, Record, RecordId, Records, RequestCtx,
    TenantId, Value, settings,
};
use uuid::Uuid;

use crate::access::Residual;
use crate::db::tx::TenantTx;
use crate::db::{self, Param};
use crate::lease::{ClaimSpec, LeasedTable, Release, Stop, backoff, reason_json};
use crate::query::{self, Binder};
use crate::{Kernel, KernelError};

const PEOPLE: &str = "training_people";
static QUEUE: LeasedTable = LeasedTable::new(PEOPLE, "pending", "sending");

const ENROL: ConfigKey = ConfigKey("training.enrol");
const ENROL_SETTLED: ConfigKey = ConfigKey("training.enrol_settled");
const CHECK_HOURS: ConfigKey = ConfigKey("training.check_hours");
const REMIND_DAYS: ConfigKey = ConfigKey("training.remind_days");
const REMIND_TIMES: ConfigKey = ConfigKey("training.remind_times");
const BATCH: ConfigKey = ConfigKey("automations.batch");
const LEASE: ConfigKey = ConfigKey("automations.lease_seconds");
const MAX_ATTEMPTS: ConfigKey = ConfigKey("automations.max_attempts");
const RETRY_BASE: ConfigKey = ConfigKey("automations.retry_base_seconds");
const RETRY_MAX: ConfigKey = ConfigKey("automations.retry_max_seconds");

/// The gate's answer for a person none of whose modes has a group.
const NO_GROUP: &str = "training.no_group";

/// `$2` the key a platform's message carries.
const WHOSE: &str = "SELECT person_id FROM training_people WHERE tenant_id = $1 AND id = $2";
/// `$2` the time before which a row given up is tried again: a removal is, until the platform accepts it.
const REVIVE: &str = "UPDATE training_people SET state = 'pending', attempts = 0 \
     WHERE tenant_id = $1 AND state = 'dead' AND next_at <= $2 RETURNING id";
/// `$2` id, `$3` owner. Before the call: if its answer is lost, the person is still removed later.
const STARTED: &str = "UPDATE training_people SET enrolled = true WHERE tenant_id = $1 AND id = $2 \
     AND lease_owner = $3 AND state = 'sending' AND lease_until > now() RETURNING id";
/// `$2` id, `$3` owner, `$4` whether the platform has the person, `$5` the next look, `$6` why they are not enrolled.
const LOOKED: &str = "UPDATE training_people SET state = 'pending', attempts = 0, enrolled = $4, next_at = $5, \
     reason = $6, lease_owner = NULL, lease_until = NULL \
     WHERE tenant_id = $1 AND id = $2 AND lease_owner = $3 AND state = 'sending' RETURNING id";
/// `$2` id, `$3` owner. The platform accepted the removal.
const GONE: &str = "DELETE FROM training_people \
     WHERE tenant_id = $1 AND id = $2 AND lease_owner = $3 AND state = 'sending' RETURNING id";

pub(crate) fn static_sql() -> Vec<&'static str> {
    let mut v = vec![WHOSE, REVIVE, STARTED, LOOKED, GONE];
    v.extend(QUEUE.static_sql());
    v
}

/// A claimed row.
struct Held {
    key: Uuid,
    person: Uuid,
    attempts: i64,
    /// The platform has them, or may have.
    enrolled: bool,
}

impl Held {
    fn from_row(r: &Record) -> Result<Self, KernelError> {
        let (
            Some(Value::Uuid(key)),
            Some(Value::Uuid(person)),
            Some(Value::Int(attempts)),
            Some(Value::Bool(enrolled)),
        ) = (
            r.get("id"),
            r.get("person_id"),
            r.get("attempts"),
            r.get("enrolled"),
        )
        else {
            return Err(KernelError::Db("training row".into()));
        };
        Ok(Self {
            key: *key,
            person: *person,
            attempts: *attempts,
            enrolled: *enrolled,
        })
    }
}

/// What becomes of one person.
enum Turn {
    Enrol(Trainee, Noted),
    Remove,
    /// The platform keeps what it has; the reason when the agency has something to do.
    Leave(Option<Reason>),
}

/// What the person's record says of their enrolment.
struct Noted {
    since: Option<NaiveDate>,
    reminded: Option<NaiveDate>,
    reminders: i64,
    version: Option<Value>,
}

/// What one person's turn did.
#[derive(Clone, Copy)]
enum Done {
    Enrolled,
    Removed,
    Left,
}

impl Kernel {
    /// The pack's people, or `None` for a pack that trains nobody.
    fn trained(&self) -> Option<&manifest::TrainingPeople> {
        let people = self.config.as_ref().map(|c| &c.training)?;
        (!people.entity.is_empty()).then_some(people)
    }

    /// The person `key` stands for on the tenant's training platform: only its signed message may ask, as the tenant's
    /// webhook principal.
    pub async fn trained_person(&self, ctx: &RequestCtx, key: Uuid) -> PortResult<Uuid> {
        if *ctx != RequestCtx::system(ctx.tenant, Cause::Webhook) {
            return Err(KernelError::Forbidden.into());
        }
        let tx = self.begin(ctx.tenant, false).await?;
        let mut b = Binder::new(ctx.tenant);
        b.bind(Param::Uuid(key));
        let rows = tx.query(&b.finish(WHOSE.into())).await;
        let rows = Kernel::end(tx, rows).await?;
        let person = rows.first().map(|r| r.get::<_, Uuid>(0));
        person.ok_or_else(|| PortError::refused("training.unknown_person"))
    }

    async fn training_flag(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        key: ConfigKey,
    ) -> Result<bool, KernelError> {
        Ok(self.setting_in(tx, tenant, key).await?.as_bool() == Some(true))
    }

    /// Before a round: a row for each person not known yet, at most `batch` of them, and what was given up due again.
    async fn training_plan_in(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        people: &manifest::TrainingPeople,
        now: DateTime<Utc>,
        batch: i64,
    ) -> Result<(), KernelError> {
        let mut b = Binder::new(tenant);
        b.bind(Param::Time(now - self.training_check_in(tx, tenant).await?));
        tx.query(&b.finish(REVIVE.into())).await?;
        if !self.training_flag(tx, tenant, ENROL).await? {
            return Ok(());
        }
        let settled = self.training_flag(tx, tenant, ENROL_SETTLED).await?;
        let mut b = Binder::new(tenant);
        b.bind(Param::Time(now));
        b.bind(Param::TextArray(people.people.values.clone()));
        b.bind(Param::TextArray(people.left.values.clone()));
        b.bind(Param::Int8(batch));
        // The names are the blueprint's, checked when the pack loaded.
        let sql = format!(
            "INSERT INTO training_people (tenant_id, id, person_id, next_at) \
             SELECT p.tenant_id, gen_random_uuid(), p.id, $2 FROM {t} p \
             WHERE p.tenant_id = $1 AND p.{kind} = ANY($3) AND NOT (p.{left} = ANY($4)) AND p.{trained} IS NULL {unsettled} \
             AND NOT EXISTS (SELECT 1 FROM training_people x WHERE x.tenant_id = $1 AND x.person_id = p.id) \
             ORDER BY p.id LIMIT $5 ON CONFLICT DO NOTHING RETURNING id",
            t = self.exposed(&people.table)?.name,
            kind = people.people.field,
            left = people.left.field,
            trained = people.done,
            unsettled = if settled {
                String::new()
            } else {
                format!("AND p.{} IS NULL", people.settled)
            },
        );
        tx.query(&b.finish(sql)).await?;
        Ok(())
    }

    async fn training_check_in(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
    ) -> Result<TimeDelta, KernelError> {
        let hours = self.setting_in(tx, tenant, CHECK_HOURS).await?.as_i64();
        hours
            .and_then(TimeDelta::try_hours)
            .ok_or_else(|| KernelError::Config("training.check_hours is no number".into()))
    }

    /// What becomes of the person of `h` now, read afresh: one who left the set is removed, enrolment on or off.
    async fn training_turn_in(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        h: &Held,
    ) -> Result<Turn, KernelError> {
        let Some(people) = self.trained() else {
            return Ok(Turn::Remove);
        };
        let t = self.exposed(&people.table)?;
        let rows = tx
            .query(&query::select_by_id(
                t,
                tenant,
                h.person,
                &Residual::Always,
            )?)
            .await?;
        let Some(row) = rows.first() else {
            return Ok(Turn::Remove);
        };
        let rec = db::decode(t, row)?;
        let among = |a: &manifest::Among| matches!(rec.get(&a.field), Some(Value::Text(v)) if a.values.contains(v));
        if !among(&people.people) || among(&people.left) {
            return Ok(Turn::Remove);
        }
        if !self.training_flag(tx, tenant, ENROL).await? {
            return Ok(Turn::Leave(None));
        }
        let set = |f: &str| !matches!(rec.get(f), None | Some(Value::Null));
        // Trained: they keep their place, and nothing more is asked.
        if set(&people.done) {
            return Ok(Turn::Leave(None));
        }
        let settled = set(&people.settled);
        if settled && !self.training_flag(tx, tenant, ENROL_SETTLED).await? {
            return Ok(Turn::Leave(None));
        }
        let text = |f: &str| match rec.get(f) {
            Some(Value::Text(v)) => v.trim().to_string(),
            _ => String::new(),
        };
        let email = text(&people.email);
        if email.is_empty() {
            return Ok(Turn::Leave(Some(Reason::new("training.no_email"))));
        }
        let modes = match rec.get(&people.group_by) {
            Some(Value::Json(j)) => j.as_array(),
            _ => None,
        };
        let date = |f: &str| match rec.get(f) {
            Some(Value::Date(d)) => Some(*d),
            _ => None,
        };
        Ok(Turn::Enrol(
            Trainee {
                key: h.key,
                first_name: text(&people.first_name),
                last_name: text(&people.last_name),
                email,
                modes: modes
                    .into_iter()
                    .flatten()
                    .filter_map(|m| m.as_str().map(String::from))
                    .collect(),
            },
            Noted {
                since: date(&people.since),
                reminded: date(&people.reminded),
                reminders: match rec.get(&people.reminders) {
                    Some(Value::Int(n)) => *n,
                    _ => 0,
                },
                version: rec.get("version").cloned(),
            },
        ))
    }
}

/// What one round did for a tenant.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EnrolmentReport {
    pub enrolled: usize,
    pub removed: usize,
    /// Looked at, and nothing asked of the platform.
    pub left: usize,
    /// Tried again later.
    pub failed: usize,
}

/// The worker's side: finds each tenant's people and asks the platform for what is due.
pub struct Enrolment<T> {
    kernel: Arc<Kernel>,
    platform: T,
    owner: Uuid,
    stop: Stop,
}

impl<T: Training> Enrolment<T> {
    pub fn new(kernel: Arc<Kernel>, platform: T) -> Self {
        Self {
            kernel,
            platform,
            owner: Uuid::new_v4(),
            stop: Stop::default(),
        }
    }

    /// Stops between two people when `stop` is requested.
    pub fn with_stop(mut self, stop: Stop) -> Self {
        self.stop = stop;
        self
    }

    /// Writes with the guard of the lease; `false`: another worker has the row now.
    async fn write(
        &self,
        tenant: TenantId,
        sql: &str,
        h: &Held,
        more: Vec<Param>,
    ) -> Result<bool, KernelError> {
        let mut b = Binder::new(tenant);
        b.bind(Param::Uuid(h.key));
        b.bind(Param::Uuid(self.owner));
        for p in more {
            b.bind(p);
        }
        self.kernel.lease_write(tenant, b.finish(sql.into())).await
    }

    async fn looked(
        &self,
        tenant: TenantId,
        h: &Held,
        enrolled: bool,
        next: DateTime<Utc>,
        why: Option<&Reason>,
    ) -> Result<bool, KernelError> {
        let why = why.map_or(Param::Null, |r| Param::Json(reason_json(r)));
        let more = vec![Param::Bool(enrolled), Param::Time(next), why];
        self.write(tenant, LOOKED, h, more).await
    }

    /// Notes on the person's record since when they are enrolled, or that they are reminded today: the pack's automation
    /// sends the message when that day changes. Before the row is given back, so a round cut short is run again and
    /// finds today's note. When the note itself fails, the person is enrolled once more: the platform knows them by their
    /// key, so nothing changes there.
    async fn note(
        &self,
        ctx: &RequestCtx,
        h: &Held,
        noted: &Noted,
        now: DateTime<Utc>,
    ) -> PortResult<()> {
        let k = &*self.kernel;
        let Some(people) = k.trained() else {
            return Ok(());
        };
        let today = now.date_naive();
        let mut fields = Record::new();
        if let Some(since) = noted.since {
            let days = settings::int(k, ctx, REMIND_DAYS).await?;
            let last = noted.reminded.map_or(since, |d| d.max(since));
            if days == 0
                || (today - last).num_days() < days
                || noted.reminders >= settings::int(k, ctx, REMIND_TIMES).await?
            {
                return Ok(());
            }
            fields.insert(people.reminded.clone(), Value::Date(today));
            fields.insert(people.reminders.clone(), Value::Int(noted.reminders + 1));
        } else {
            fields.insert(people.since.clone(), Value::Date(today));
        }
        if let Some(v) = &noted.version {
            fields.insert("version".into(), v.clone());
        }
        let (table, id, cmd) = (&people.table, RecordId(h.person), &people.noted_command);
        k.command(ctx, table, id, cmd, Record::new(), fields)
            .await?;
        Ok(())
    }

    async fn turn(
        &self,
        ctx: &RequestCtx,
        h: &Held,
        now: DateTime<Utc>,
        lease_secs: i64,
    ) -> PortResult<Done> {
        let k = &*self.kernel;
        let t = ctx.tenant;
        // A row another worker took is theirs to finish.
        if !k
            .lease_touch(&QUEUE, t, h.key, self.owner, lease_secs)
            .await?
        {
            return Ok(Done::Left);
        }
        let tx = k.begin(t, false).await?;
        let read = async {
            let turn = k.training_turn_in(&tx, t, h).await?;
            Ok((turn, now + k.training_check_in(&tx, t).await?))
        }
        .await;
        let (turn, next) = Kernel::end(tx, read).await?;
        let (person, noted) = match turn {
            Turn::Enrol(person, noted) => (person, noted),
            Turn::Leave(why) => {
                self.looked(t, h, h.enrolled, next, why.as_ref()).await?;
                return Ok(Done::Left);
            }
            Turn::Remove => {
                // Someone the platform never heard of needs no call.
                if h.enrolled {
                    self.platform.withdraw(ctx, h.key).await?;
                }
                self.write(t, GONE, h, vec![]).await?;
                return Ok(Done::Removed);
            }
        };
        if !self.write(t, STARTED, h, vec![]).await? {
            return Ok(Done::Left);
        }
        match self.platform.enrol(ctx, &person).await {
            Ok(()) => {
                self.note(ctx, h, &noted, now).await?;
                self.looked(t, h, true, next, None).await?;
                Ok(Done::Enrolled)
            }
            // None of their modes has a group any more: they leave the one they had, and are looked at again.
            Err(PortError::Refused(r)) if r.code == NO_GROUP => {
                if h.enrolled {
                    self.platform.withdraw(ctx, h.key).await?;
                }
                self.looked(t, h, false, next, Some(&r)).await?;
                Ok(Done::Left)
            }
            Err(e) => Err(e),
        }
    }

    /// One bounded round for one tenant.
    pub async fn run_once(&self, tenant: TenantId) -> PortResult<EnrolmentReport> {
        let k = &*self.kernel;
        let mut rep = EnrolmentReport::default();
        let Some(people) = k.trained() else {
            return Ok(rep);
        };
        if self.stop.requested() {
            return Ok(rep);
        }
        let ctx = RequestCtx::system(tenant, Cause::Timer);
        let now = k.due_now(tenant).await?;
        let batch = settings::int(k, &ctx, BATCH).await?;
        let tx = k.begin(tenant, true).await?;
        let planned = k.training_plan_in(&tx, tenant, people, now, batch).await;
        Kernel::end(tx, planned).await?;
        let lease_secs = settings::int(k, &ctx, LEASE).await?;
        let gave_up = Reason::new("training.unavailable");
        let spec = ClaimSpec {
            owner: self.owner,
            lease_secs,
            batch,
            now,
            max_attempts: settings::int(k, &ctx, MAX_ATTEMPTS).await?,
            exhausted: &gave_up,
        };
        let claim = k.lease_claim(&QUEUE, tenant, &spec).await?;
        rep.failed += claim.dead;
        for row in &claim.rows {
            if self.stop.requested() {
                k.lease_release_owned(&QUEUE, tenant, self.owner, None)
                    .await?;
                break;
            }
            let h = Held::from_row(row)?;
            let e = match self.turn(&ctx, &h, now, lease_secs).await {
                Ok(Done::Enrolled) => {
                    rep.enrolled += 1;
                    continue;
                }
                Ok(Done::Removed) => {
                    rep.removed += 1;
                    continue;
                }
                Ok(Done::Left) => {
                    rep.left += 1;
                    continue;
                }
                Err(e) => e,
            };
            rep.failed += 1;
            let base = settings::int(k, &ctx, RETRY_BASE).await?;
            let max = settings::int(k, &ctx, RETRY_MAX).await?;
            let reason = match &e {
                PortError::Refused(r) | PortError::Invalid(r) | PortError::Unavailable(r) => {
                    Some(r)
                }
                _ => None,
            };
            let later = Release {
                state: QUEUE.ready,
                next_at: now + backoff(base, max, h.attempts),
                reason,
                give_back: false,
            };
            k.lease_release(&QUEUE, tenant, h.key, self.owner, later)
                .await?;
        }
        Ok(rep)
    }

    /// One bounded round for every tenant; a failing one does not stop the others.
    pub async fn run_all(&self) -> Vec<(TenantId, PortResult<EnrolmentReport>)> {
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
            let r = self.kernel.lease_release_owned(&QUEUE, t, self.owner, None);
            out.push((t, r.await.map_err(Into::into)));
        }
        out
    }
}
