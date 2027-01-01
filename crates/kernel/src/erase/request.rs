//! The request to erase a person (ADR 048 points 6 and 7): one open row for each person, with ids and times only. The row
//! is the proof afterwards.
//!
//! - What is open is one row, so two people who ask at once get the same answer, and asking again changes no date.
//! - A stop is of the person: it may come before any request, and then makes a later one wait.
//! - Once the work has started nobody calls it off or stops it. Each change is one statement, so whoever comes second
//!   finds what the first one left.
//!
//! Who may do any of this is asked before, by the caller.
use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::{ConfigKey, RequestCtx, TenantId};
use tokio_postgres::Row;
use uuid::Uuid;

use crate::db::Param;
use crate::error::refused;
use crate::query::Built;
use crate::session::Session;
use crate::{DbResult, Kernel, KernelError};

const WAIT_DAYS: ConfigKey = ConfigKey("people.erase_wait_days");

macro_rules! columns {
    () => {
        "id, person_id, record_id, asked_by, asked_at, due_at, held_by, held_at, started_at, ended_at, \
         refused, refused_at, known_as"
    };
}
pub(super) use columns;

/// A new request, or the open one as it is. One that only holds a stop becomes a request, and keeps the stop and the ids
/// it was put on. One that did not start because whoever asked may no longer erase the person is now asked by whoever
/// asks again, and is due at the next round.
const ASK: &str = concat!(
    "INSERT INTO erasures AS e (tenant_id, id, person_id, record_id, known_as, asked_by, asked_at, due_at) \
     VALUES ($1, $2, $3, $4, to_jsonb($5::uuid[]), $6, $7, $8) \
     ON CONFLICT (tenant_id, person_id) WHERE ended_at IS NULL DO UPDATE SET \
     record_id = coalesce(e.record_id, excluded.record_id), \
     known_as = CASE WHEN e.asked_at IS NULL THEN e.known_as || excluded.known_as ELSE e.known_as END, \
     asked_by = CASE WHEN e.refused = 'erase.asked_beyond' THEN excluded.asked_by ELSE coalesce(e.asked_by, excluded.asked_by) END, \
     next_at = CASE WHEN e.refused = 'erase.asked_beyond' THEN NULL ELSE e.next_at END, \
     refused = nullif(e.refused, 'erase.asked_beyond'), \
     refused_at = CASE WHEN e.refused = 'erase.asked_beyond' THEN NULL ELSE e.refused_at END, \
     asked_at = coalesce(e.asked_at, excluded.asked_at), due_at = coalesce(e.due_at, excluded.due_at) RETURNING ",
    columns!()
);
/// Ends the request; a stop goes on in a row of its own.
const CALL_OFF: &str = concat!(
    "UPDATE erasures SET ended_at = $3, ended_by = $4 WHERE tenant_id = $1 AND person_id = $2 \
     AND ended_at IS NULL AND asked_at IS NOT NULL AND started_at IS NULL RETURNING ",
    columns!()
);
/// A stop, or the one that stands: its first author and time stay. The records the person has by now come under it too.
const HOLD: &str = concat!(
    "INSERT INTO erasures AS e (tenant_id, id, person_id, record_id, known_as, held_by, held_at) \
     VALUES ($1, $2, $3, $4, to_jsonb($5::uuid[]), $6, $7) \
     ON CONFLICT (tenant_id, person_id) WHERE ended_at IS NULL DO UPDATE SET \
     known_as = e.known_as || (SELECT coalesce(jsonb_agg(x), '[]') FROM jsonb_array_elements(excluded.known_as) AS x \
     WHERE NOT e.known_as @> x), \
     held_by = coalesce(e.held_by, excluded.held_by), held_at = coalesce(e.held_at, excluded.held_at) \
     WHERE e.started_at IS NULL RETURNING ",
    columns!()
);
/// Lets go. A stop with no request behind it is over with that.
const LET_GO: &str = concat!(
    "UPDATE erasures SET held_at = NULL, held_by = NULL, \
     ended_at = CASE WHEN asked_at IS NULL THEN $3::timestamptz END, ended_by = CASE WHEN asked_at IS NULL THEN $4::uuid END \
     WHERE tenant_id = $1 AND person_id = $2 AND ended_at IS NULL AND held_at IS NOT NULL RETURNING ",
    columns!()
);
const OPEN: &str = concat!(
    "SELECT ",
    columns!(),
    " FROM erasures WHERE tenant_id = $1 AND person_id = $2 AND ended_at IS NULL"
);

/// Of all the ids a person goes by: a request made before their record was linked to an account is under the record. The
/// open one, else the one that ended last.
const LAST: &str = concat!(
    "SELECT ",
    columns!(),
    " FROM erasures WHERE tenant_id = $1 AND person_id = ANY($2) \
     ORDER BY ended_at DESC NULLS FIRST, asked_at NULLS LAST, id LIMIT 1"
);

/// The same without the stops nobody asked behind.
const LAST_ASKED: &str = concat!(
    "SELECT ",
    columns!(),
    " FROM erasures WHERE tenant_id = $1 AND person_id = ANY($2) AND asked_at IS NOT NULL \
     ORDER BY ended_at DESC NULLS FIRST, id LIMIT 1"
);

pub(super) const SQL: [&str; 7] = [ASK, CALL_OFF, HOLD, LET_GO, OPEN, LAST, LAST_ASKED];

/// Whom a request is about: their actor when they have one, for it covers all their records, else their one record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Whom {
    pub person: Uuid,
    /// The record it was asked from.
    pub record: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Erasure {
    pub id: Uuid,
    pub whom: Whom,
    /// Every id the person went by when it was asked, and at each stop: the actor and each of their records.
    pub known_as: Vec<Uuid>,
    pub asked: Option<(Uuid, DateTime<Utc>)>,
    pub due_at: Option<DateTime<Utc>>,
    pub held: Option<(Uuid, DateTime<Utc>)>,
    pub started_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    /// Why it could not start when it was due: a code, and when that was.
    pub refused: Option<(String, DateTime<Utc>)>,
}

fn erasure(r: &Row) -> Result<Erasure, KernelError> {
    let who = |at: usize| -> Result<Option<(Uuid, DateTime<Utc>)>, KernelError> {
        let by: Option<Uuid> = r.try_get(at).db()?;
        let when: Option<DateTime<Utc>> = r.try_get(at + 1).db()?;
        Ok(by.zip(when))
    };
    let why: Option<String> = r.try_get(10).db()?;
    let when: Option<DateTime<Utc>> = r.try_get(11).db()?;
    let ids = serde_json::from_value(r.try_get(12).db()?);
    Ok(Erasure {
        refused: why.zip(when),
        id: r.try_get(0).db()?,
        whom: Whom {
            person: r.try_get(1).db()?,
            record: r.try_get(2).db()?,
        },
        known_as: ids.map_err(|e| KernelError::Config(format!("erasures.known_as: {e}")))?,
        asked: who(3)?,
        due_at: r.try_get(5).db()?,
        held: who(6)?,
        started_at: r.try_get(8).db()?,
        ended_at: r.try_get(9).db()?,
    })
}

pub(super) async fn one(
    s: &Session,
    sql: &str,
    tenant: TenantId,
    rest: Vec<Param>,
) -> Result<Option<Erasure>, KernelError> {
    let mut params = vec![Param::Uuid(tenant.0)];
    params.extend(rest);
    let sql = sql.to_string();
    let rows = s.tx.query(&Built { sql, params }).await?;
    rows.first().map(erasure).transpose()
}

/// The values of [`HOLD`].
fn stop(whom: Whom, known_as: Vec<Uuid>, by: Uuid, at: DateTime<Utc>) -> Vec<Param> {
    vec![
        Param::Uuid(Uuid::new_v4()),
        Param::Uuid(whom.person),
        whom.record.map_or(Param::Null, Param::Uuid),
        Param::UuidArray(known_as),
        Param::Uuid(by),
        Param::Time(at),
    ]
}

pub(super) fn no(code: &'static str) -> KernelError {
    KernelError::Refused(refused(code))
}

impl Kernel {
    /// Asks, or answers the open request as it stands, whoever asked it.
    pub(crate) async fn erase_ask(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        whom: Whom,
    ) -> Result<Erasure, KernelError> {
        let days = self.setting_in(&s.tx, ctx.tenant, WAIT_DAYS).await?;
        let days = days.as_i64().and_then(TimeDelta::try_days);
        let days = days.ok_or_else(|| KernelError::Config(WAIT_DAYS.0.into()))?;
        let now = self.clock.now(ctx.tenant);
        let known_as = self.everyone_they_are(s, ctx.tenant, whom.person).await?;
        let row = vec![
            Param::Uuid(Uuid::new_v4()),
            Param::Uuid(whom.person),
            whom.record.map_or(Param::Null, Param::Uuid),
            Param::UuidArray(known_as),
            Param::Uuid(ctx.actor.0),
            Param::Time(now),
            Param::Time(now + days),
        ];
        let got = one(s, ASK, ctx.tenant, row).await?;
        got.ok_or_else(|| KernelError::Contended("the request changed meanwhile".into()))
    }

    /// Calls the request off, held or not. A stop stays: it is of the person, not of the request.
    pub(crate) async fn erase_call_off(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        person: Uuid,
    ) -> Result<Erasure, KernelError> {
        let now = self.clock.now(ctx.tenant);
        let by = vec![
            Param::Uuid(person),
            Param::Time(now),
            Param::Uuid(ctx.actor.0),
        ];
        let Some(ended) = one(s, CALL_OFF, ctx.tenant, by).await? else {
            return Err(self.why_not(s, ctx.tenant, person).await?);
        };
        self.erase_untell(s, ctx.tenant, person).await?;
        if let Some((held_by, held_at)) = ended.held {
            let stop = stop(ended.whom, ended.known_as.clone(), held_by, held_at);
            one(s, HOLD, ctx.tenant, stop).await?;
        }
        Ok(ended)
    }

    /// Stops the erase of a person, asked or not yet. A second stop only adds the records they have since.
    pub(crate) async fn erase_hold(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        whom: Whom,
    ) -> Result<Erasure, KernelError> {
        let ids = self.everyone_they_are(s, ctx.tenant, whom.person).await?;
        let row = stop(whom, ids, ctx.actor.0, self.clock.now(ctx.tenant));
        // No row: the open one has started.
        let got = one(s, HOLD, ctx.tenant, row).await?;
        got.ok_or_else(|| no("erase.started"))
    }

    pub(crate) async fn erase_let_go(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        person: Uuid,
    ) -> Result<Erasure, KernelError> {
        let now = Param::Time(self.clock.now(ctx.tenant));
        let by = vec![Param::Uuid(person), now, Param::Uuid(ctx.actor.0)];
        let got = one(s, LET_GO, ctx.tenant, by).await?;
        got.ok_or_else(|| no("erase.not_held"))
    }

    pub(crate) async fn erase_open(
        &self,
        s: &Session,
        tenant: TenantId,
        person: Uuid,
    ) -> Result<Option<Erasure>, KernelError> {
        one(s, OPEN, tenant, vec![Param::Uuid(person)]).await
    }

    pub(super) async fn erase_last(
        &self,
        s: &Session,
        tenant: TenantId,
        ids: &[Uuid],
    ) -> Result<Option<Erasure>, KernelError> {
        one(s, LAST, tenant, vec![Param::UuidArray(ids.to_vec())]).await
    }

    pub(super) async fn erase_last_asked(
        &self,
        s: &Session,
        tenant: TenantId,
        ids: &[Uuid],
    ) -> Result<Option<Erasure>, KernelError> {
        one(s, LAST_ASKED, tenant, vec![Param::UuidArray(ids.to_vec())]).await
    }

    async fn why_not(
        &self,
        s: &Session,
        tenant: TenantId,
        person: Uuid,
    ) -> Result<KernelError, KernelError> {
        let open = self.erase_open(s, tenant, person).await?;
        Ok(match open.and_then(|e| e.started_at) {
            Some(_) => no("erase.started"),
            None => no("erase.not_asked"),
        })
    }
}
