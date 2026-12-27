//! What a signed-out person who opens an invitation's link may read (k-page-invitation): who invites, as what, and until
//! when. The page then leads to the sign-in, which redeems it.
//!
//! [`Kernel::shown_invitation`] runs the redeem itself and undoes it, so the page never offers a link the sign-in would
//! refuse, nor the other way round. Only the address is left out, for nobody has proved one yet: the page is told
//! nothing of it, of the invitee or of who on the staff invited them. Every link that does not work gets one answer
//! (`identity.invitation_unusable`), whether it is unknown, used, expired, withdrawn, replaced, another
//! agency's or its invitee's access is closed.
use kernel_api::{DateTime, TenantId, Utc, Value};
use uuid::Uuid;

use super::{INVITATIONS, LINKS, refusal};
use crate::access::Residual;
use crate::principal::ACCESS_CLOSED;
use crate::session::Session;
use crate::{Kernel, KernelError, db, query, text_of, tree};

/// An invitation as its link shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct InvitationShown {
    /// The name of the unit that invites.
    pub from: String,
    /// The roles the person has there, as codes of the pack; none when they hold theirs at another unit.
    pub roles: Vec<String>,
    pub expires_at: Option<DateTime<Utc>>,
}

impl Kernel {
    /// The invitation behind a link sent in `round`, if signing in would work now. See the module documentation.
    pub async fn shown_invitation(
        &self,
        tenant: TenantId,
        invitation: Uuid,
        round: i64,
    ) -> Result<InvitationShown, KernelError> {
        let r = self.redeemed((tenant, invitation, round), None).await;
        let r = r.and_then(|(_, shown)| shown.ok_or(KernelError::NotFound));
        // Only what is the platform's own fault answers for itself: whatever the link or its round caused, a round below
        // what the pack takes included, is one answer.
        r.map_err(|e| match e {
            KernelError::Unavailable(_)
            | KernelError::Config(_)
            | KernelError::Db(_)
            | KernelError::Contended(_)
            | KernelError::AccessShape(_) => e,
            _ => refusal("identity.invitation_unusable"),
        })
    }

    /// What `invitation` shows of its invitee `actor` at `unit`; refused for someone who signs in already.
    pub(super) async fn shown(
        &self,
        s: &Session,
        tenant: TenantId,
        invitation: Uuid,
        (actor, unit): (Uuid, Option<Uuid>),
    ) -> Result<InvitationShown, KernelError> {
        let unit = unit.ok_or(KernelError::NotFound)?;
        let linked = self
            .rows_where(&s.tx, self.internal(LINKS)?, tenant, "actor_id", actor)
            .await?;
        if !linked.is_empty() {
            return Err(refusal("identity.already_linked"));
        }
        let row = async |table: &str, id: Uuid| {
            let t = self.internal(table)?;
            let q = query::select_by_id(t, tenant, id, &Residual::Always)?;
            let rows = s.tx.query(&q).await?;
            let row = rows.first().ok_or(KernelError::NotFound)?;
            db::decode(t, row)
        };
        let max = self.limits.memberships;
        let held = self
            .live_memberships(&s.tx, tenant, actor, &Residual::Always, max)
            .await?;
        // Someone whose access is closed would sign in to be refused; a role they lost is not one they have.
        let closed = self.closed_roles(&s.tx, tenant, actor).await?;
        if Self::none_left(&closed, &held) {
            return Err(refusal(ACCESS_CLOSED));
        }
        let mut roles: Vec<String> = held
            .iter()
            .filter(|m| m.get("org_unit_id") == Some(&Value::Uuid(unit)))
            .filter_map(|m| text_of(m, "role"))
            .filter(|role| !closed.contains(role))
            .collect();
        roles.sort();
        roles.dedup();
        Ok(InvitationShown {
            from: text_of(&row(tree::UNITS, unit).await?, "name").unwrap_or_default(),
            roles,
            expires_at: match row(INVITATIONS, invitation).await?.get("expires_at") {
                Some(Value::Time(t)) => Some(*t),
                _ => None,
            },
        })
    }
}
