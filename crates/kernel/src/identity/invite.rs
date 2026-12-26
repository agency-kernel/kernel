//! Inviting someone the agency has a record of (f-invites-email): their record, their role, the invitation and its
//! message in one unit of work.
//!
//! [`Kernel::invite_person`] runs the writes a member of staff could make one by one, each as the caller and under the
//! same checks (the pack's policies and rules, `reach` for the role, `check_invitee` for the invitation), so it gives
//! nobody a right they had not. It adds only what a page cannot do safely: the person's user id is made here, never in
//! a browser, and a refusal at any step leaves no role, link or invitation behind.
//!
//! - The record names the person (`actor_id`) and holds the address (`email`): the invitation goes there and nowhere
//!   else. The caller says which address they were shown, and another one on the record by now is
//!   `identity.invitee_email_changed`: whoever may edit the record may have less right than the caller, and must not
//!   choose where the caller's invitation goes. A record without one, or whose address the caller may not read, is
//!   `identity.invitee_no_email`.
//! - A record that names nobody yet gets a new user id, once the role is given (a pack's rule may ask for it).
//! - A person who already signs in is `identity.already_linked`, and one with an open invitation is
//!   `identity.invitation_open` (that one is sent again, or withdrawn first when the address was wrong). These, and a changed
//!   address, are said last, to a caller who could have invited that person: anyone else is refused before, with the
//!   answer they get today.
use kernel_api::{ListQuery, Op, Record, RecordId, RequestCtx, Value};
use uuid::Uuid;

use super::{INVITATIONS, LINKS, refusal, same_email, uuid_of};
use crate::access::Residual;
use crate::db::Param;
use crate::principal::MEMBERSHIPS;
use crate::query::{self, Built};
use crate::session::{CONTENDED_RETRIES, Session, unit};
use crate::{Kernel, KernelError};

/// Two invitations of one person at once come one after the other: the second sees the first one's.
pub(crate) const PERSON_LOCK: &str = "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text || '/asked/' \
     || $2::uuid::text, 0))";
/// Whom to invite as what.
#[derive(Debug, Clone)]
pub struct PersonInvite {
    /// The address the caller was shown and confirms; it must still be the record's.
    pub email: String,
    /// The unit of the invitation, and of the role.
    pub org_unit: Uuid,
    /// The role to give and what goes with it (`role`, `scope`, `children`...), unless the person holds it at the unit:
    /// a role they hold stays as it is.
    /// `None` for someone who has a role already.
    pub membership: Option<Record>,
    /// More fields of the invitation (which welcome it uses).
    pub invitation: Record,
    /// The inputs of the pack's command that sends it.
    pub inputs: Record,
}

impl Kernel {
    /// Invites the person of `entity`'s record `id`; answers the invitation as the caller sees it. See the module
    /// documentation.
    pub async fn invite_person(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        as_what: &PersonInvite,
    ) -> Result<Record, KernelError> {
        unit!(self, ctx, true, |s| self
            .s_invite_person(s, ctx, entity, id, as_what.clone())
            .await)
    }

    async fn s_invite_person(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        what: PersonInvite,
    ) -> Result<Record, KernelError> {
        // Who invites nobody is told so, whoever the person is.
        let invitations = self.exposed(INVITATIONS)?;
        if self.residual(s, ctx, invitations, "create")? == Residual::Never {
            return Err(KernelError::Forbidden);
        }
        // Two at once for a record that names nobody yet: the second one waits for the user id the first one makes.
        self.invite_lock(s, ctx, id.0).await?;
        let person = self.s_get(s, ctx, entity, id).await?;
        let email = match person.get("email") {
            Some(Value::Text(e)) if !e.is_empty() => e.clone(),
            _ => return Err(refusal("identity.invitee_no_email")),
        };
        let confirmed = same_email(&email, &what.email);
        let known = uuid_of(&person, "actor_id");
        let actor = known.unwrap_or_else(Uuid::now_v7);
        // Another record may name the same person.
        self.invite_lock(s, ctx, actor).await?;
        if let Some(mut m) = what.membership {
            let given = ("org_unit_id".to_string(), Value::Uuid(what.org_unit));
            if !self.role_held_at(s, ctx, actor, &m, what.org_unit).await? {
                m.extend([given, ("actor_id".to_string(), Value::Uuid(actor))]);
                self.s_create(s, ctx, MEMBERSHIPS, m).await?;
            }
        }
        if known.is_none() {
            let mut link = Record::from([("actor_id".to_string(), Value::Uuid(actor))]);
            link.extend(
                person
                    .get(manifest::VERSION)
                    .map(|v| (manifest::VERSION.into(), v.clone())),
            );
            self.s_update(s, ctx, entity, id, link).await?;
        }
        let mut fields = what.invitation;
        fields.extend([
            ("org_unit_id".to_string(), Value::Uuid(what.org_unit)),
            ("actor_id".to_string(), Value::Uuid(actor)),
            ("email".to_string(), Value::Text(email)),
        ]);
        let new = self.s_create(s, ctx, INVITATIONS, fields).await?;
        let new = uuid_of(&new, "id")
            .ok_or_else(|| KernelError::Config("the new row has no id".into()))?;
        // From here on the caller is known to be one who may invite this person.
        if !confirmed {
            return Err(refusal("identity.invitee_email_changed"));
        }
        // Open invitations are read before links: one accepted in between shows in at least one of the two reads.
        let open = self.has_open_invitation(s, ctx, actor).await?;
        let links = self.internal(LINKS)?;
        let linked = self
            .rows_where(&s.tx, links, ctx.tenant, "actor_id", actor)
            .await?;
        if !linked.is_empty() {
            return Err(refusal("identity.already_linked"));
        }
        if open {
            return Err(refusal("identity.invitation_open"));
        }
        let new = RecordId(new);
        let (send, _) = self.send_command(self.internal(INVITATIONS)?)?;
        self.s_command(s, ctx, INVITATIONS, new, &send, what.inputs, Record::new())
            .await?;
        self.s_get(s, ctx, INVITATIONS, new).await
    }

    async fn invite_lock(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        id: Uuid,
    ) -> Result<(), KernelError> {
        s.tx.query(&Built {
            sql: PERSON_LOCK.to_string(),
            params: vec![Param::Uuid(ctx.tenant.0), Param::Uuid(id)],
        })
        .await?;
        Ok(())
    }

    /// Whether the person holds the membership's role at `unit` now (an ended one does not count; one
    /// their suspended or closed record leaves without effect does, or it would be given twice).
    async fn role_held_at(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        actor: Uuid,
        m: &Record,
        unit: Uuid,
    ) -> Result<bool, KernelError> {
        let max = self.limits.memberships;
        let held = self
            .live_memberships(&s.tx, ctx.tenant, actor, &Residual::Always, max)
            .await?;
        Ok(held
            .iter()
            .any(|h| h.get("role") == m.get("role") && uuid_of(h, "org_unit_id") == Some(unit)))
    }

    /// Whether an invitation of the person can still be accepted or sent again: one in a state `redeem` starts from.
    async fn has_open_invitation(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        actor: Uuid,
    ) -> Result<bool, KernelError> {
        let t = self.internal(INVITATIONS)?;
        let from = &t.commands[self.redeem_command(t)?].from;
        for state in from {
            let q = ListQuery::default()
                .filter("actor_id", Op::Eq, Value::Uuid(actor))
                .filter("status", Op::Eq, Value::Text(state.clone()))
                .limit(1);
            let q = query::select_list(t, ctx.tenant, &q, &Residual::Always, self.limits.list)?;
            if !s.tx.query(&q).await?.is_empty() {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
