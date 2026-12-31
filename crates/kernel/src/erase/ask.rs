//! Who may ask for the erase of a person, hold it or call it off (ADR 048 points 5 and 9): someone with the action `erase`
//! on every record of theirs, whose reach covers every role they have, signed in as themself and not about themself.
//!
//! What would refuse the erase when it is due refuses the request at once: the closing is run and undone.
use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use kernel_api::{Cause, ConfigKey, Reason, Record, RecordId, RequestCtx, Value};
use uuid::Uuid;

use super::request::{Erasure, Whom, no};
use crate::access::Residual;
use crate::catalog::Table;
use crate::reach;
use crate::session::{CONTENDED_RETRIES, Session, unit};
use crate::{Kernel, KernelError, db, query};

const REASON_MAX: ConfigKey = ConfigKey("people.erase_reason_max");

/// What the trail calls the four things staff do. The history of a record shows them only to who may erase it: somebody
/// under investigation must not read that their erase is on hold, nor why.
pub(crate) const TOLD: [&str; 4] = ["erase_ask", "erase_call_off", "erase_hold", "erase_let_go"];

/// What staff do to a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EraseAct {
    Ask,
    CallOff,
    /// With the reason typed, which the trail keeps until the person is erased.
    Hold(String),
    LetGo,
}

/// A request as staff see it: times only, and the code of what refused it when it was due.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EraseStatus {
    pub asked_at: Option<DateTime<Utc>>,
    pub due_at: Option<DateTime<Utc>>,
    pub held_at: Option<DateTime<Utc>>,
    pub started_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    /// Somebody ended it: nobody was erased.
    pub called_off: bool,
    pub refused: Option<String>,
}

impl From<Erasure> for EraseStatus {
    fn from(e: Erasure) -> Self {
        Self {
            asked_at: e.asked.map(|a| a.1),
            due_at: e.due_at,
            held_at: e.held.map(|h| h.1),
            started_at: e.started_at,
            called_off: e.ended_at.is_some() && e.started_at.is_none(),
            ended_at: e.ended_at,
            refused: e.refused.map(|r| r.0),
        }
    }
}

/// The person a caller may erase, and the last request about them.
struct Of<'a> {
    t: &'a Table,
    /// Their account, or their record when it has none.
    who: Uuid,
    /// Under the id of the open request when there is one.
    whom: Whom,
    last: Option<Erasure>,
    /// The stop on a record of theirs, from before it was linked to the account the request is under: it waits for this.
    stop: Option<Erasure>,
}

impl Of<'_> {
    /// The request, held by whichever stop there is.
    fn shown(&self, mut e: Erasure) -> Erasure {
        if e.held.is_none()
            && let Some(stop) = &self.stop
        {
            e.held = stop.held;
        }
        e
    }
}

impl Kernel {
    /// The last request about the person of this record, the open one if there is one.
    pub async fn erase_status(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
    ) -> Result<Option<EraseStatus>, KernelError> {
        let of = unit!(self, ctx, true, |s| self
            .may_erase(s, ctx, entity, id)
            .await)?;
        Ok(of.last.clone().map(|e| of.shown(e).into()))
    }

    /// Asks, holds, lets go or calls off, with an entry in the trail of the record.
    pub async fn erase_act(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        act: &EraseAct,
    ) -> Result<EraseStatus, KernelError> {
        if ctx.cause != Cause::User || ctx.subject != ctx.actor {
            return Err(no("erase.as_yourself"));
        }
        if *act == EraseAct::Ask {
            // Undone whatever it says. What only waits for a worker is no answer to the one who asks.
            let r = unit!(self, ctx, false, |s| async {
                let of = self.may_erase(s, ctx, entity, id).await?;
                match of.last {
                    Some(e) if e.ended_at.is_none() && e.asked.is_some() => Ok(()),
                    _ => self.erase_try(s, ctx, of.whom.person).await,
                }
            }
            .await);
            match r {
                Ok(()) | Err(KernelError::Contended(_)) => {}
                Err(e) => return Err(e),
            }
        }
        let e = unit!(self, ctx, true, |s| self
            .erase_do(s, ctx, entity, id, act)
            .await)?;
        Ok(e.into())
    }

    async fn erase_do(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        act: &EraseAct,
    ) -> Result<Erasure, KernelError> {
        let of = self.may_erase(s, ctx, entity, id).await?;
        let (t, whom, last) = (of.t, of.whom, &of.last);
        // Of a person who is gone nothing is asked, and no word is written about them anew.
        let gone = |e: &Erasure| e.started_at.is_some() && e.ended_at.is_some();
        if matches!(act, EraseAct::Ask | EraseAct::Hold(_)) && last.as_ref().is_some_and(gone) {
            return Err(no("record.forgotten"));
        }
        let (e, action, inputs) = match act {
            EraseAct::Ask => {
                let e = self.erase_ask(s, ctx, whom).await?;
                self.erase_tell(s, ctx.tenant, t, id.0, of.who, &e).await?;
                (of.shown(e), "erase_ask", None)
            }
            EraseAct::CallOff => {
                let e = self.erase_call_off(s, ctx, whom.person).await?;
                (e, "erase_call_off", None)
            }
            EraseAct::Hold(why) => {
                if why.trim().is_empty() {
                    let missing = Reason::new("field.missing").with("field", "reason");
                    return Err(KernelError::Invalid(missing));
                }
                let max = self.setting_in(&s.tx, ctx.tenant, REASON_MAX).await?;
                let max = max
                    .as_u64()
                    .ok_or_else(|| KernelError::Config(REASON_MAX.0.into()))?;
                if why.chars().count() as u64 > max {
                    let long = Reason::new("field.too_long").with("field", "reason");
                    return Err(KernelError::Invalid(long.with("max", max as i64)));
                }
                let why = Record::from([("reason".to_string(), Value::Text(why.clone()))]);
                (
                    self.erase_hold(s, ctx, whom).await?,
                    "erase_hold",
                    Some(why),
                )
            }
            EraseAct::LetGo => {
                let stopped = of.stop.as_ref().map_or(whom, |e| e.whom);
                let gone = self.erase_let_go(s, ctx, stopped.person).await?;
                // The request that waited for a stop of another row is what there is now.
                let e = of.stop.as_ref().and(last.clone()).unwrap_or(gone);
                (e, "erase_let_go", None)
            }
        };
        self.trail(&s.tx, ctx, t, id.0, action, None, None, inputs.as_ref())
            .await?;
        Ok(e)
    }

    /// The person behind the record, for a caller who may erase all there is of them. A record they may not erase reads
    /// as not found; one they may, of a person they do not wholly reach, is refused without a word about the others.
    async fn may_erase(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
    ) -> Result<Of<'_>, KernelError> {
        let t = self.exposed(entity)?;
        let ps = t.person_status.as_ref().ok_or(KernelError::NotFound)?;
        let may = self.residual(s, ctx, t, "erase")?;
        let q = query::select_by_id(t, ctx.tenant, id.0, &may)?;
        let rows = s.tx.query(&q).await?;
        let rec = db::decode(t, rows.first().ok_or(KernelError::NotFound)?)?;
        let person = match rec.get(ps.by) {
            Some(Value::Uuid(actor)) => *actor,
            _ => id.0,
        };
        let ids = self.everyone_they_are(s, ctx.tenant, person).await?;
        self.may_erase_all(s, ctx, &ids).await?;
        let last = self.erase_last(s, ctx.tenant, &ids).await?;
        let open = last.as_ref().filter(|e| e.ended_at.is_none());
        let whom = Whom {
            person: open.map_or(person, |e| e.whom.person),
            record: Some(id.0),
        };
        let stop = match open {
            Some(e) if e.held.is_none() && e.started_at.is_none() => {
                let stop = self.erase_stop(s, ctx.tenant, &ids).await?;
                // One of somebody else, on a record that was theirs, is not told here.
                stop.filter(|e| ids.contains(&e.whom.person))
            }
            _ => None,
        };
        Ok(Of {
            t,
            who: person,
            whom,
            last,
            stop,
        })
    }

    /// Whether the caller may erase the person of this record, for what only they are told.
    pub(crate) async fn is_told_of_erase(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
    ) -> Result<bool, KernelError> {
        match self.may_erase(s, ctx, entity, id).await {
            Ok(_) => Ok(true),
            Err(
                KernelError::NotFound
                | KernelError::Forbidden
                | KernelError::Refused(_)
                | KernelError::Invalid(_),
            ) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// The caller may erase all there is of the person who goes by `ids`: every record, over every role.
    pub(super) async fn may_erase_all(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        ids: &[Uuid],
    ) -> Result<(), KernelError> {
        if ids.contains(&ctx.actor.0) {
            return Err(no("erase.not_yourself"));
        }
        // The roles that may erase every kind of record they have: the reach of another one lends nothing to these.
        let mut by: Option<BTreeSet<String>> = None;
        for t in self.catalog.tables().filter(|t| t.person_status.is_some()) {
            let all = Residual::Always;
            let theirs = query::select_by_ids_masked(t, ctx.tenant, ids, &all, &[])?;
            let theirs = s.tx.query(&theirs).await?.len();
            let may = self.residual(s, ctx, t, "erase")?;
            let mine = query::select_by_ids_masked(t, ctx.tenant, ids, &may, &[])?;
            if s.tx.query(&mine).await?.len() != theirs {
                return Err(reach::beyond());
            }
            if theirs == 0 {
                continue;
            }
            let mut able = BTreeSet::new();
            for role in &s.principal.roles {
                let alone = std::slice::from_ref(role);
                if self.residual_as(s, ctx, t, Some(alone), "erase")? != Residual::Never {
                    able.insert(role.clone());
                }
            }
            by = Some(by.map_or(able.clone(), |b| &b & &able));
        }
        let by = by.unwrap_or_default();
        for who in ids {
            // Those that ended too: what they left there is erased with the rest.
            let (roles, cut) = self.memberships_read(&s.tx, ctx.tenant, *who).await?;
            let reached = self.reached_wholly_by(&s.tx, ctx.tenant, ctx.actor.0, Some(&by), *who);
            if (cut || !roles.is_empty()) && reached.await?.is_none() {
                return Err(reach::beyond());
            }
        }
        Ok(())
    }
}
