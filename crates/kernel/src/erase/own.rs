//! One's own erase (ADR 048 point 9): whoever has a role the agency lists asks for themself, and everyone sees and calls off
//! what was asked about them, by them or by staff. Signed in as themself, never while acting for someone.
use chrono::{DateTime, Utc};
use kernel_api::{Cause, ConfigKey, RequestCtx, TenantId};
use uuid::Uuid;

use super::request::{Erasure, Whom, no};
use crate::session::{CONTENDED_RETRIES, Session, unit};
use crate::{Kernel, KernelError};

const SELF_ROLES: ConfigKey = ConfigKey("people.erase_self_roles");

/// A request, as the person it is about is told of it. Not that staff hold it: the reason may be an investigation of
/// them. Nor why it was refused when it was due, which tells of a hold too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnRequest {
    pub asked_at: Option<DateTime<Utc>>,
    pub due_at: Option<DateTime<Utc>>,
    pub started_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub called_off: bool,
}

/// What a person sees of their own erase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnErase {
    /// The last request. A stop with no request behind it is staff's, and changes nothing here.
    pub request: Option<OwnRequest>,
    /// Whether they may ask: a role of theirs is listed.
    pub may_ask: bool,
}

fn as_oneself(ctx: &RequestCtx) -> Result<(), KernelError> {
    let oneself = ctx.cause == Cause::User && ctx.subject == ctx.actor;
    oneself.then_some(()).ok_or_else(|| no("erase.as_yourself"))
}

fn told(e: Erasure) -> OwnRequest {
    OwnRequest {
        asked_at: e.asked.map(|a| a.1),
        due_at: e.due_at,
        started_at: e.started_at,
        ended_at: e.ended_at,
        called_off: e.ended_at.is_some() && e.started_at.is_none(),
    }
}

impl Kernel {
    pub async fn own_erase(&self, ctx: &RequestCtx) -> Result<OwnErase, KernelError> {
        as_oneself(ctx)?;
        unit!(self, ctx, true, |s| async {
            self.may_own(s, ctx, "view")?;
            let (_, last) = self.own_last(s, ctx).await?;
            Ok(OwnErase {
                request: last.map(told),
                may_ask: self.erases_themself(s, ctx.tenant).await?,
            })
        }
        .await)
    }

    pub async fn own_erase_ask(&self, ctx: &RequestCtx) -> Result<OwnRequest, KernelError> {
        as_oneself(ctx)?;
        // Undone whatever it says, as for staff.
        let r = unit!(self, ctx, false, |s| async {
            self.may_own(s, ctx, "edit")?;
            if !self.erases_themself(s, ctx.tenant).await? {
                return Err(no("erase.not_offered"));
            }
            match self.own_last(s, ctx).await? {
                (_, Some(e)) if e.ended_at.is_none() => Ok(()),
                (me, _) => self.erase_try(s, ctx, me).await,
            }
        }
        .await);
        match r {
            Ok(()) | Err(KernelError::Contended(_)) => {}
            Err(e) => return Err(e),
        }
        let e = unit!(self, ctx, true, |s| async {
            self.may_own(s, ctx, "edit")?;
            if !self.erases_themself(s, ctx.tenant).await? {
                return Err(no("erase.not_offered"));
            }
            let (person, _) = self.own_last(s, ctx).await?;
            let record = None;
            let e = self.erase_ask(s, ctx, Whom { person, record }).await?;
            self.note_own(s, ctx, &e, "erase_ask", true).await?;
            Ok(e)
        }
        .await)?;
        Ok(told(e))
    }

    pub async fn own_erase_call_off(&self, ctx: &RequestCtx) -> Result<OwnRequest, KernelError> {
        as_oneself(ctx)?;
        let e = unit!(self, ctx, true, |s| async {
            self.may_own(s, ctx, "edit")?;
            let (me, _) = self.own_last(s, ctx).await?;
            let e = self.erase_call_off(s, ctx, me).await?;
            self.note_own(s, ctx, &e, "erase_call_off", false).await?;
            Ok(e)
        }
        .await)?;
        Ok(told(e))
    }

    /// The id what is open about them is kept under, a stop too: it may be older than the link between their record and
    /// their account. And the last request, whatever staff put on it since.
    async fn own_last(
        &self,
        s: &Session,
        ctx: &RequestCtx,
    ) -> Result<(Uuid, Option<Erasure>), KernelError> {
        let ids = self.everyone_they_are(s, ctx.tenant, ctx.actor.0).await?;
        let last = self.erase_last(s, ctx.tenant, &ids).await?;
        let open = last.filter(|e| e.ended_at.is_none());
        let me = open.map_or(ctx.actor.0, |e| e.whom.person);
        Ok((me, self.erase_last_asked(s, ctx.tenant, &ids).await?))
    }

    fn may_own(&self, s: &Session, ctx: &RequestCtx, action: &str) -> Result<(), KernelError> {
        let now = self.clock.now(ctx.tenant).timestamp();
        let may = s
            .engine
            .account_allowed(ctx.tenant, ctx.actor, &s.principal, action, now);
        may.then_some(()).ok_or(KernelError::Forbidden)
    }

    async fn erases_themself(&self, s: &Session, tenant: TenantId) -> Result<bool, KernelError> {
        let listed = self.setting_in(&s.tx, tenant, SELF_ROLES).await?;
        let mut listed = listed.as_array().into_iter().flatten();
        Ok(listed.any(|r| {
            r.as_str()
                .is_some_and(|r| s.principal.roles.iter().any(|mine| mine == r))
        }))
    }

    /// The trail of each record of theirs; of the request, when they have none. With `tell`, what a pack does then.
    async fn note_own(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        e: &Erasure,
        action: &str,
        tell: bool,
    ) -> Result<(), KernelError> {
        let ids: Vec<Uuid> = self.everyone_they_are(s, ctx.tenant, ctx.actor.0).await?;
        let records = self.closing_records(s, ctx, &ids).await?;
        for r in &records {
            self.trail(&s.tx, ctx, r.t, r.id, action, None, None, None)
                .await?;
            if tell {
                self.erase_tell(s, ctx.tenant, r.t, r.id, ctx.actor.0, e)
                    .await?;
            }
        }
        if records.is_empty() {
            let t = self.internal("erasures")?;
            self.trail(&s.tx, ctx, t, e.id, action, None, None, None)
                .await?;
        }
        Ok(())
    }
}
