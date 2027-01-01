//! Assisted access (docs/assisted-access.md): a member asks to see what another member sees, for a short time and only to
//! read. This module holds the requests and their answers; [`view`] the look they open.
//!
//! - **The person decides**, on their own sign-in: accept, refuse, or let it lapse. Nobody answers for someone else, not a
//!   guardian, not someone they delegated to, not an admin.
//! - **Who may ask**: a member holding a role the tenant lists (`assisted.roles`, its administrators by default), about a person that one
//!   membership in such a role reaches wholly, as a delegation is judged (kernel `reach`).
//! - **Never**: a tenant-wide admin's account, a minor's, or one whose age is not known. All of these, a person out of reach
//!   and an unknown id get one answer, so asking tells nothing about anyone.
//! - **Nobody makes an adult of a minor to look**: who last changed the birth date of a record that names the person, also
//!   before it named them, does not see their account until someone else has changed that date; nor does who took such a
//!   record off them. Each change leaves an audit row, without the date.
//! - A role the member has lost (`access.person_status`) asks nothing, though its membership is still there.
//! - The rules are asked again when the person accepts: what changed since the request counts.
//! - Every request, answer and end leaves an audit row naming both people.
pub mod view;

use std::collections::{BTreeMap, BTreeSet};

use kernel_api::{
    Cause, ConfigKey, DateTime, ListQuery, Op, PortResult, Reason, Record, RequestCtx, TenantId,
    Utc, Value,
};
use tokio_postgres::Row;
use uuid::Uuid;

use crate::access::Residual;
use crate::db::Param;
use crate::db::tx::TenantTx;
use crate::error::refused;
use crate::platform::audit::{Change, Why};
use crate::query::Built;
use crate::session::Session;
use crate::{DbResult, Kernel, KernelError, db, query};

/// Emitted by `kernel::schema`; the same text as the migration.
pub(crate) const ASSISTED_SQL: &str = r#"-- One member asks to see what another member sees, for a short time and only to read. The database holds what no code may
-- loosen: nobody but the person asked answers, nobody asks themselves, and it never lasts longer than was asked for.
CREATE TABLE IF NOT EXISTS assisted_requests (
  id uuid PRIMARY KEY,
  tenant_id uuid NOT NULL,
  helper_id uuid NOT NULL,
  helper_role text NOT NULL,
  person_id uuid NOT NULL,
  reason text NOT NULL CHECK (btrim(reason) <> ''),
  minutes integer NOT NULL CHECK (minutes BETWEEN 1 AND 30),
  asked_at timestamptz NOT NULL DEFAULT now(),
  lapses_at timestamptz NOT NULL,
  answered_at timestamptz,
  answered_by uuid,
  accepted boolean,
  ends_at timestamptz,
  ended_at timestamptz,
  ended_by uuid,
  CONSTRAINT assisted_requests_two_people CHECK (helper_id <> person_id),
  CONSTRAINT assisted_requests_answer CHECK ((answered_at IS NULL) = (accepted IS NULL)
    AND (answered_at IS NULL) = (answered_by IS NULL) AND (answered_at IS NULL OR answered_at <= lapses_at)),
  CONSTRAINT assisted_requests_answered_by CHECK (answered_by IS NULL OR answered_by = person_id),
  CONSTRAINT assisted_requests_window CHECK ((ends_at IS NOT NULL) = (accepted IS TRUE)
    AND (ends_at IS NULL OR ends_at <= answered_at + make_interval(mins => minutes))),
  CONSTRAINT assisted_requests_ended CHECK ((ended_at IS NULL) = (ended_by IS NULL)
    AND (ended_by IS NULL OR ended_by IN (helper_id, person_id)))
);
CREATE INDEX IF NOT EXISTS assisted_requests_person ON assisted_requests (tenant_id, person_id, asked_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS assisted_requests_helper ON assisted_requests (tenant_id, helper_id, asked_at DESC, id DESC);
-- Who last changed the birth date of a record, and who last took a dated record off a person.
CREATE INDEX IF NOT EXISTS audit_log_birth_date ON audit_log (tenant_id, object, at DESC, id DESC)
  WHERE action = 'assisted.birth_date';
CREATE INDEX IF NOT EXISTS audit_log_record_off ON audit_log (tenant_id, (to_value ->> 'person'), object, at DESC, id DESC)
  WHERE action = 'assisted.record_off';
SELECT kernel_protect('assisted_requests');
REVOKE ALL ON assisted_requests FROM kernel_app;
GRANT SELECT, INSERT ON assisted_requests TO kernel_app;
GRANT UPDATE (answered_at, answered_by, accepted, ends_at, ended_at, ended_by) ON assisted_requests TO kernel_app;
-- An erase (ADR 048) leaves no typed reason: the one word that may take its place, and nothing else.
CREATE OR REPLACE FUNCTION assisted_requests_reason() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  RAISE EXCEPTION 'a reason becomes the word of an erase and nothing else' USING CONSTRAINT = 'assisted_requests_reason';
END $$;
REVOKE ALL ON FUNCTION assisted_requests_reason() FROM PUBLIC;
DROP TRIGGER IF EXISTS assisted_requests_reason ON assisted_requests;
CREATE TRIGGER assisted_requests_reason BEFORE UPDATE OF reason ON assisted_requests
  FOR EACH ROW WHEN (NEW.reason <> 'forgotten') EXECUTE FUNCTION assisted_requests_reason();
GRANT UPDATE (reason) ON assisted_requests TO kernel_app;
"#;

/// The roles whose holders may ask.
const ROLES: ConfigKey = ConfigKey("assisted.roles");
const MAX_MINUTES: ConfigKey = ConfigKey("assisted.max_minutes");
/// How long a request waits for its answer.
const ANSWER_MINUTES: ConfigKey = ConfigKey("assisted.answer_minutes");
/// How long after a refusal the same member may not ask the same person again.
const PAUSE_HOURS: ConfigKey = ConfigKey("assisted.pause_after_refusal_hours");
/// How many requests one member may leave unanswered with one person (lapsed or taken back) within that time.
const MAX_UNANSWERED: ConfigKey = ConfigKey("assisted.max_unanswered");
const ADULT_AGE: ConfigKey = ConfigKey("assisted.adult_age");
/// Where the pack keeps birth dates: `table.date column.person column`.
const BIRTH_DATES: ConfigKey = ConfigKey("assisted.birth_dates");
const MONTHS_PER_YEAR: u32 = 12;

macro_rules! columns {
    () => {
        "id, helper_id, helper_role, person_id, reason, minutes, asked_at, lapses_at, answered_at, ends_at, ended_at, \
         ended_by, CASE WHEN ended_at IS NOT NULL THEN 'stopped' WHEN accepted IS FALSE THEN 'refused' \
         WHEN accepted THEN CASE WHEN ends_at > now() THEN 'live' ELSE 'over' END \
         WHEN lapses_at <= now() THEN 'lapsed' ELSE 'waiting' END"
    };
}

/// One request about a person at a time, so two sent together cannot both pass the checks.
const LOCK: &str = "SELECT pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended('assisted.' || $1::uuid::text \
     || '.' || $2::uuid::text, 0))";
/// The member's requests about the person that forbid another: one still open, or refused within `$4` hours; and how
/// many got no answer within them.
const BLOCKING: &str = "SELECT coalesce(bool_or(ended_at IS NULL AND ((accepted AND ends_at > now()) \
     OR (answered_at IS NULL AND lapses_at > now()))), false), \
     coalesce(bool_or(accepted IS FALSE AND answered_at > now() - make_interval(hours => $4::bigint::integer)), false), \
     count(*) FILTER (WHERE answered_at IS NULL AND asked_at > now() - make_interval(hours => $4::bigint::integer)) \
     FROM assisted_requests WHERE tenant_id = $1 AND helper_id = $2 AND person_id = $3";
const ASK: &str = concat!(
    "INSERT INTO assisted_requests (tenant_id, id, helper_id, helper_role, person_id, reason, minutes, lapses_at) \
     VALUES ($1, $2, $3, $4, $5, $6, $7::bigint::integer, now() + make_interval(mins => $8::bigint::integer)) RETURNING ",
    columns!()
);
/// A request, for either of its two people only.
const ONE: &str = concat!(
    "SELECT ",
    columns!(),
    " FROM assisted_requests WHERE tenant_id = $1 AND id = $2 AND $3 IN (helper_id, person_id)"
);
const LIST: &str = concat!(
    "SELECT ",
    columns!(),
    " FROM assisted_requests WHERE tenant_id = $1 AND $2 IN (helper_id, person_id) \
     ORDER BY asked_at DESC, id DESC LIMIT $3"
);
/// The person's one answer. `$5`: the longest time allowed now, if it was lowered since the request.
const ANSWER: &str = concat!(
    "UPDATE assisted_requests SET answered_at = now(), answered_by = $3, accepted = $4::boolean, \
     ends_at = CASE WHEN $4::boolean THEN now() + make_interval(mins => least(minutes, $5::bigint::integer)) END \
     WHERE tenant_id = $1 AND id = $2 AND person_id = $3 AND answered_at IS NULL AND ended_at IS NULL \
     AND lapses_at > now() RETURNING ",
    columns!()
);
/// Either of the two ends it; a request not answered yet is taken back by who asked.
const END: &str = concat!(
    "UPDATE assisted_requests SET ended_at = now(), ended_by = $3 WHERE tenant_id = $1 AND id = $2 AND ended_at IS NULL \
     AND ((accepted AND ends_at > now() AND $3 IN (helper_id, person_id)) \
     OR (answered_at IS NULL AND lapses_at > now() AND helper_id = $3)) RETURNING ",
    columns!()
);

/// The birth date of a record changed, whoever it names then, and a dated record no longer names a person: in the audit log.
const BIRTH_DATE_CHANGED: &str = "assisted.birth_date";
const RECORD_OFF: &str = "assisted.record_off";

pub(crate) fn static_sql() -> Vec<&'static str> {
    let mut v = vec![LOCK, BLOCKING, ASK, ONE, LIST, ANSWER, END];
    v.extend(view::SQL);
    v
}

/// A request, as its two people see it.
#[derive(Debug, Clone, PartialEq)]
pub struct AssistedRequest {
    pub id: Uuid,
    /// Who asked, and the role they asked in.
    pub helper: Uuid,
    pub helper_role: String,
    /// Null when the member has no record that names them.
    pub helper_name: Option<String>,
    pub person: Uuid,
    pub person_name: Option<String>,
    pub reason: String,
    pub minutes: i32,
    /// `waiting`, `lapsed`, `refused`, `live`, `over` or `stopped`.
    pub state: String,
    pub asked_at: DateTime<Utc>,
    pub lapses_at: DateTime<Utc>,
    pub answered_at: Option<DateTime<Utc>>,
    pub ends_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub ended_by: Option<Uuid>,
}

fn request(r: &Row) -> Result<AssistedRequest, KernelError> {
    Ok(AssistedRequest {
        id: r.try_get(0).db()?,
        helper: r.try_get(1).db()?,
        helper_role: r.try_get(2).db()?,
        helper_name: None,
        person: r.try_get(3).db()?,
        person_name: None,
        reason: r.try_get(4).db()?,
        minutes: r.try_get(5).db()?,
        asked_at: r.try_get(6).db()?,
        lapses_at: r.try_get(7).db()?,
        answered_at: r.try_get(8).db()?,
        ends_at: r.try_get(9).db()?,
        ended_at: r.try_get(10).db()?,
        ended_by: r.try_get(11).db()?,
        state: r.try_get(12).db()?,
    })
}

fn no(code: &'static str) -> KernelError {
    KernelError::Refused(refused(code))
}

fn built(sql: &'static str, tenant: TenantId, rest: Vec<Param>) -> Built {
    let mut params = vec![Param::Uuid(tenant.0)];
    params.extend(rest);
    Built {
        sql: sql.to_string(),
        params,
    }
}

fn object(id: Uuid) -> String {
    format!("assisted-access/{id}")
}

/// A place the pack keeps birth dates in.
struct BirthDates<'a> {
    table: &'a crate::catalog::Table,
    born: &'static str,
    person: &'static str,
}

impl Kernel {
    fn birth_dates(&self) -> Result<Vec<BirthDates<'_>>, KernelError> {
        let v = self.base_setting(BIRTH_DATES.0)?;
        let mut out = vec![];
        for s in v
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s.as_str())
        {
            let bad = |what: &str| KernelError::Config(format!("{}: {s}: {what}", BIRTH_DATES.0));
            let mut parts = s.split('.');
            let (Some(table), Some(born), Some(person), None) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                return Err(bad("want table.date column.person column"));
            };
            let table = self
                .catalog
                .table(table)
                .ok_or_else(|| bad("no such table"))?;
            let of = |name: &str, ty: crate::catalog::SqlType| {
                table
                    .column(name)
                    .filter(|c| c.ty == ty)
                    .map(|c| c.name)
                    .ok_or_else(|| bad("a column is missing or has another type"))
            };
            out.push(BirthDates {
                born: of(born, crate::catalog::SqlType::Date)?,
                person: of(person, crate::catalog::SqlType::Uuid)?,
                table,
            });
        }
        Ok(out)
    }

    /// The pack names real columns, checked when the kernel is built.
    pub(crate) fn check_birth_dates(&self) -> Result<(), KernelError> {
        self.birth_dates().map(|_| ())
    }

    /// Whether every record about `person` that has a place for a birth date shows an adult, and at least one does. A
    /// missing date is a minor's.
    async fn known_adult(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        person: Uuid,
    ) -> Result<bool, KernelError> {
        let years = self.assisted_number(tx, tenant, ADULT_AGE).await?;
        let years = u32::try_from(years).map_err(|_| KernelError::Config(ADULT_AGE.0.into()))?;
        let Some(latest) = self
            .clock
            .now(tenant)
            .date_naive()
            .checked_sub_months(chrono::Months::new(years * MONTHS_PER_YEAR))
        else {
            return Ok(false);
        };
        let mut known = false;
        for b in self.birth_dates()? {
            // Strictly before: on the birthday itself it may still be the day before where the person is.
            let rows = tx
                .query(&Built {
                    sql: format!(
                        "SELECT count(*), count(*) FILTER (WHERE r.{} < $3) FROM {} r WHERE r.tenant_id = $1 AND r.{} = $2",
                        b.born, b.table.name, b.person
                    ),
                    params: vec![
                        Param::Uuid(tenant.0),
                        Param::Uuid(person),
                        Param::Date(latest),
                    ],
                })
                .await?;
            let row = rows.first().ok_or(KernelError::NotFound)?;
            let (all, adult): (i64, i64) = (row.try_get(0).db()?, row.try_get(1).db()?);
            if all != adult {
                return Ok(false);
            }
            known |= adult > 0;
        }
        Ok(known)
    }

    /// Notes in the audit log who changed the birth date of a record, whether or not it names someone yet, and who took a
    /// dated record off the person it named. The log never holds the date.
    pub(crate) async fn note_birth_date(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &crate::catalog::Table,
        id: Uuid,
        before: &Record,
        after: &Record,
    ) -> Result<(), KernelError> {
        for b in self.birth_dates()? {
            if b.table.name != t.name {
                continue;
            }
            let person = match before.get(b.person) {
                Some(Value::Uuid(p)) => Some(*p),
                _ => None,
            };
            let changed = |f: &str| before.get(f) != after.get(f);
            for (action, field, note) in [
                (BIRTH_DATE_CHANGED, b.born, changed(b.born)),
                (RECORD_OFF, b.person, person.is_some() && changed(b.person)),
            ] {
                if !note {
                    continue;
                }
                let c = Change {
                    action,
                    object: &format!("{}/{id}", t.name),
                    from: None,
                    to: Some(serde_json::json!({ "person": person })),
                    why: &Why::generated(&[&format!("{}.{field}", t.name)]),
                };
                self.audit(s, ctx, c).await?;
            }
        }
        Ok(())
    }

    /// Whether `helper` made the last change to the birth date of a record that names `person` now, whomever it named
    /// then, or was the last to take a record off them that does not name them now.
    async fn changed_birth_date(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        helper: Uuid,
        person: Uuid,
    ) -> Result<bool, KernelError> {
        for b in self.birth_dates()? {
            let (table, names) = (b.table.name, b.person);
            let sql = format!(
                "SELECT EXISTS (SELECT 1 FROM {table} r CROSS JOIN LATERAL (SELECT a.actor_id FROM public.audit_log a \
                 WHERE a.tenant_id = $1 AND a.action = 'assisted.birth_date' AND a.object = '{table}/' || r.id::text \
                 ORDER BY a.at DESC, a.id DESC LIMIT 1) l \
                 WHERE r.tenant_id = $1 AND r.{names} = $2 AND l.actor_id = $3) \
                 OR EXISTS (SELECT 1 FROM (SELECT DISTINCT ON (a.object) a.object, a.actor_id FROM public.audit_log a \
                 WHERE a.tenant_id = $1 AND a.action = 'assisted.record_off' AND a.to_value ->> 'person' = $2::uuid::text \
                 AND starts_with(a.object, '{table}/') ORDER BY a.object, a.at DESC, a.id DESC) l \
                 WHERE l.actor_id = $3 AND NOT EXISTS (SELECT 1 FROM {table} r WHERE r.tenant_id = $1 \
                 AND r.{names} = $2 AND l.object = '{table}/' || r.id::text))"
            );
            let params = vec![
                Param::Uuid(tenant.0),
                Param::Uuid(person),
                Param::Uuid(helper),
            ];
            let rows = tx.query(&Built { sql, params }).await?;
            if rows.first().ok_or(KernelError::NotFound)?.try_get(0).db()? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn assisted_number(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        key: ConfigKey,
    ) -> Result<i64, KernelError> {
        self.setting_in(tx, tenant, key)
            .await?
            .as_i64()
            .ok_or_else(|| KernelError::Config(format!("{} is not a number", key.0)))
    }

    async fn assisted_roles(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
    ) -> Result<BTreeSet<String>, KernelError> {
        let v = self.setting_in(tx, tenant, ROLES).await?;
        Ok(v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r.as_str().map(String::from))
            .collect())
    }

    /// The role in which `helper` may see `person`'s account now, if any (see the module). The one place that decides it.
    pub(crate) async fn assisted_as(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        helper: Uuid,
        person: Uuid,
    ) -> Result<Option<String>, KernelError> {
        if helper == person {
            return Ok(None);
        }
        // `memberships_of` leaves out what the helper lost: an ended membership, a role closed with their record.
        let roles = self.assisted_roles(tx, tenant).await?;
        let Some((role, theirs)) = self
            .reached_wholly_by(tx, tenant, helper, Some(&roles), person)
            .await?
        else {
            return Ok(None);
        };
        for m in &theirs {
            if self.tenant_wide_admin(tx, tenant, m).await? {
                return Ok(None);
            }
        }
        if self.changed_birth_date(tx, tenant, helper, person).await? {
            return Ok(None);
        }
        Ok(self.known_adult(tx, tenant, person).await?.then_some(role))
    }

    /// A session of a person acting as themself. `action`: what the policies must let them do with what is their own
    /// (their inbox, ADR 004); ending asks nothing, since it only takes away.
    async fn assisted_session(
        &self,
        ctx: &RequestCtx,
        action: Option<&str>,
        write: bool,
    ) -> Result<Session, KernelError> {
        if ctx.cause != Cause::User || ctx.subject != ctx.actor {
            return Err(KernelError::Forbidden);
        }
        let s = self.open(ctx, write).await?;
        let now = self.clock.now(ctx.tenant).timestamp();
        if action.is_some_and(|a| {
            !s.engine
                .inbox_allowed(ctx.tenant, ctx.actor, &s.principal, a, now)
        }) {
            let _ = s.tx.rollback().await;
            return Err(KernelError::Forbidden);
        }
        Ok(s)
    }

    /// Fills in both people's names: their own record's display, in the first place the pack names. Each of the two was
    /// already known to the other when the request was made.
    async fn with_names(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        mut l: Vec<AssistedRequest>,
    ) -> Result<Vec<AssistedRequest>, KernelError> {
        let places = self.birth_dates()?;
        let Some(place) = places.first() else {
            return Ok(l);
        };
        let people: BTreeSet<Uuid> = l.iter().flat_map(|r| [r.helper, r.person]).collect();
        let mut names = BTreeMap::new();
        for p in people {
            let q = ListQuery::default()
                .filter(place.person, Op::Eq, Value::Uuid(p))
                .limit(1);
            let q = query::select_list(
                place.table,
                ctx.tenant,
                &q,
                &Residual::Always,
                self.limits.list,
            )?;
            if let Some(row) = s.tx.query(&q).await?.first()
                && let Value::Text(n) =
                    crate::refs::display_of(place.table, &db::decode(place.table, row)?)
            {
                names.insert(p, n);
            }
        }
        for r in &mut l {
            r.helper_name = names.get(&r.helper).cloned();
            r.person_name = names.get(&r.person).cloned();
        }
        Ok(l)
    }

    async fn with_its_names(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        r: AssistedRequest,
    ) -> Result<AssistedRequest, KernelError> {
        let l = self.with_names(s, ctx, vec![r]).await?;
        l.into_iter().next().ok_or(KernelError::NotFound)
    }

    async fn assisted_audit(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        action: &str,
        r: &AssistedRequest,
        why: &Why,
    ) -> Result<(), KernelError> {
        let to = serde_json::json!({
            "helper": r.helper, "person": r.person, "minutes": r.minutes, "state": r.state,
        });
        let c = Change {
            action,
            object: &object(r.id),
            from: None,
            to: Some(to),
            why,
        };
        self.audit(s, ctx, c).await
    }

    /// The caller asks to see what `person` sees.
    pub async fn ask_assisted(
        &self,
        ctx: &RequestCtx,
        person: Uuid,
        minutes: i64,
        reason: &str,
    ) -> PortResult<AssistedRequest> {
        // Not blank. The words stay on the request, where an erase empties them; the log never holds them (ADR 048).
        let why = Why::withheld(reason)?;
        let s = self.assisted_session(ctx, Some("edit"), true).await?;
        let r = async {
            let (tx, t, me) = (&s.tx, ctx.tenant, ctx.actor.0);
            let roles = self.assisted_roles(tx, t).await?;
            let mut may_ask = false;
            for m in self.memberships_of(tx, t, me).await? {
                may_ask |= self.named_in(tx, t, &roles, &m).await?;
            }
            if !may_ask {
                return Err(KernelError::Forbidden);
            }
            let max = self.assisted_number(tx, t, MAX_MINUTES).await?;
            if minutes < 1 || minutes > max {
                let (code, bound, n) = if minutes < 1 {
                    ("field.below_min", "min", 1)
                } else {
                    ("field.above_max", "max", max)
                };
                let r = Reason::new(code).with("field", "minutes").with(bound, n);
                return Err(KernelError::Invalid(r));
            }
            let role = self
                .assisted_as(tx, t, me, person)
                .await?
                .ok_or_else(|| no("assisted.not_possible"))?;
            tx.query(&built(LOCK, t, vec![Param::Uuid(person)])).await?;
            let pause = self.assisted_number(tx, t, PAUSE_HOURS).await?;
            let args = vec![Param::Uuid(me), Param::Uuid(person), Param::Int8(pause)];
            let rows = tx.query(&built(BLOCKING, t, args)).await?;
            let b = rows.first().ok_or(KernelError::NotFound)?;
            if b.try_get::<_, bool>(0).db()? {
                return Err(no("assisted.already_asked"));
            }
            if b.try_get::<_, bool>(1).db()? {
                return Err(no("assisted.refused_recently"));
            }
            let most = self.assisted_number(tx, t, MAX_UNANSWERED).await?;
            if b.try_get::<_, i64>(2).db()? >= most {
                return Err(no("assisted.asked_often"));
            }
            let wait = self.assisted_number(tx, t, ANSWER_MINUTES).await?;
            let args = vec![
                Param::Uuid(Uuid::now_v7()),
                Param::Uuid(me),
                Param::Text(role),
                Param::Uuid(person),
                Param::Text(reason.to_string()),
                Param::Int8(minutes),
                Param::Int8(wait),
            ];
            let rows = tx.query(&built(ASK, t, args)).await?;
            let r = request(rows.first().ok_or(KernelError::NotFound)?)?;
            self.assisted_audit(&s, ctx, "assisted.ask", &r, &why)
                .await?;
            self.with_its_names(&s, ctx, r).await
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// The caller answers a request about themself, once.
    pub async fn answer_assisted(
        &self,
        ctx: &RequestCtx,
        id: Uuid,
        accept: bool,
    ) -> PortResult<AssistedRequest> {
        let s = self.assisted_session(ctx, Some("edit"), true).await?;
        let r = async {
            let (tx, t, me) = (&s.tx, ctx.tenant, ctx.actor.0);
            let asked = self.own_request(&s, ctx, id).await?;
            // The one who asked sees the request, and never answers it.
            if asked.person != me {
                return Err(no("assisted.not_yours"));
            }
            if accept
                && self
                    .assisted_as(tx, t, asked.helper, asked.person)
                    .await?
                    .is_none()
            {
                return Err(no("assisted.not_possible"));
            }
            let max = self.assisted_number(tx, t, MAX_MINUTES).await?;
            let args = vec![
                Param::Uuid(id),
                Param::Uuid(me),
                Param::Bool(accept),
                Param::Int8(max),
            ];
            let rows = tx.query(&built(ANSWER, t, args)).await?;
            let r = request(rows.first().ok_or_else(|| no("assisted.not_open"))?)?;
            let action = if accept {
                "assisted.accept"
            } else {
                "assisted.refuse"
            };
            let why = Why::generated(&[&object(id)]);
            self.assisted_audit(&s, ctx, action, &r, &why).await?;
            self.with_its_names(&s, ctx, r).await
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Either of the two ends it, or the one who asked takes the request back.
    pub async fn end_assisted(&self, ctx: &RequestCtx, id: Uuid) -> PortResult<AssistedRequest> {
        let s = self.assisted_session(ctx, None, true).await?;
        let r = async {
            self.own_request(&s, ctx, id).await?;
            let args = vec![Param::Uuid(id), Param::Uuid(ctx.actor.0)];
            let rows = s.tx.query(&built(END, ctx.tenant, args)).await?;
            let r = request(rows.first().ok_or_else(|| no("assisted.not_open"))?)?;
            let why = Why::generated(&[&object(id)]);
            self.assisted_audit(&s, ctx, "assisted.end", &r, &why)
                .await?;
            self.with_its_names(&s, ctx, r).await
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// The requests the caller made and those about them, newest first.
    pub async fn assisted_requests(&self, ctx: &RequestCtx) -> PortResult<Vec<AssistedRequest>> {
        let s = self.assisted_session(ctx, Some("view"), false).await?;
        let r = async {
            let max = i64::from(self.limits.list.default);
            let args = vec![Param::Uuid(ctx.actor.0), Param::Int8(max)];
            let rows = s.tx.query(&built(LIST, ctx.tenant, args)).await?;
            let l = rows.iter().map(request).collect::<Result<Vec<_>, _>>()?;
            self.with_names(&s, ctx, l).await
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// The request, if the caller is one of its two people; anyone else's reads as not found.
    async fn own_request(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        id: Uuid,
    ) -> Result<AssistedRequest, KernelError> {
        let args = vec![Param::Uuid(id), Param::Uuid(ctx.actor.0)];
        let rows = s.tx.query(&built(ONE, ctx.tenant, args)).await?;
        request(rows.first().ok_or(KernelError::NotFound)?)
    }
}
