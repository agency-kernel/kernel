//! A guardian adds their own child (f-guardian-child): a signed-in member whose membership carries guardian authority
//! (`access.children_roles`) adds a person they then have legal authority for, in one unit of work.
//!
//! [`Kernel::add_child`]: off unless the pack names the child's role (`identity.child_role`), which answers
//! `identity.not_member` like an agency that takes no sign-ups. The caller acts for themself and names one of their
//! own memberships whose role carries guardian authority (`identity.not_guardian` otherwise, for someone else's or an
//! unknown one too), or none: a page that offers no choice leaves it to the kernel (`guardian_home`). The kernel then
//! mints the child's actor, gives it a membership in that role at the guardian membership's org unit (no scope, no
//! children), lists it in the guardian membership's `children` (at most `records.membership_children_max`), and trails both writes with the caller's context. These are the kernel's
//! own writes, never a system principal's: no pack policy lets any principal write memberships for this.
//!
//! Last, the caller's principal is read again in the same transaction (it now holds the child) and the child's
//! record is created as the caller: the pack's access rules, rules and references decide it as for any create, and
//! the kernel sets its `actor_id` (`field.not_creatable` for a caller naming one). Any refusal rolls everything back:
//! no actor, membership or link is left without its record.
use kernel_api::{ActorId, ConfigKey, Reason, Record, RequestCtx, Value};
use uuid::Uuid;

use super::refusal;
use crate::access::Residual;
use crate::db::Param;
use crate::principal::{MEMBERSHIPS, uuids};
use crate::query::Built;
use crate::reach::CHILDREN_ROLES;
use crate::session::CONTENDED_RETRIES;
use crate::{Kernel, KernelError, db, query, text_of};

/// The role a guardian's new child gets (registry: text, platform and pack; empty: guardians add no children).
pub(crate) const CHILD_ROLE: ConfigKey = ConfigKey("identity.child_role");

/// The child's membership: the kernel's own write, at the guardian membership's org unit.
pub(crate) const INSERT_CHILD: &str = "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope, \
     children) VALUES ($1, $2, $3, $4, $5, '[]'::jsonb, '[]'::jsonb)";
/// The guardian membership with the child listed (`$3`: the whole list, as stored).
pub(crate) const LIST_CHILD: &str = "UPDATE memberships SET children = $3, version = version + 1, \
     updated_at = now() WHERE tenant_id = $1 AND id = $2";

impl Kernel {
    /// Refuses at load a child role a guardian could not hand out: a role of `access.role_order` ranked below every
    /// role that carries guardian authority (`access.children_roles`). The kernel's own membership write skips the
    /// record rules, so a pack naming a staff or guardian role here would let any guardian mint one.
    pub(crate) fn check_child_role(&self) -> Result<(), KernelError> {
        let role = self.base_setting(CHILD_ROLE.0)?;
        let role = role.as_str().unwrap_or_default();
        if role.is_empty() {
            return Ok(());
        }
        let bad = |m: String| KernelError::Config(format!("{}: {m}", CHILD_ROLE.0));
        let Some(rank) = self.role_rank(role)? else {
            return Err(bad(format!("{role} is no role of access.role_order")));
        };
        let guardians = self.base_setting(CHILDREN_ROLES.0)?;
        for g in guardians
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r.as_str())
        {
            if !self.role_rank(g)?.is_some_and(|gr| rank < gr) {
                return Err(bad(format!(
                    "{role} does not rank below the guardian role {g}"
                )));
            }
        }
        Ok(())
    }

    /// The role a guardian's new child gets (`identity.child_role`, empty for none), checked again on every read: the
    /// role order and the guardian roles keep a platform level, so an operator's change on a running server could
    /// move the ranks after the load check (review).
    pub(crate) fn child_role(&self) -> Result<String, KernelError> {
        self.check_child_role()?;
        Ok(self
            .base_setting(CHILD_ROLE.0)?
            .as_str()
            .unwrap_or_default()
            .to_string())
    }

    /// Adds a child of the guardian membership `membership` (the caller's own; none: `guardian_home`) and creates its
    /// `entity` record from `fields` as the caller; returns the child's actor and the record as the caller sees it.
    /// See the module documentation for the order and the refusals.
    pub async fn add_child(
        &self,
        ctx: &RequestCtx,
        membership: Option<Uuid>,
        entity: &str,
        fields: Record,
    ) -> Result<(ActorId, Record), KernelError> {
        let role = self.child_role()?;
        if role.is_empty() {
            return Err(refusal("identity.not_member"));
        }
        // Only for oneself: a guardian acting for someone, or a delegate, adds no child in their name.
        if ctx.actor != ctx.subject {
            return Err(refusal("identity.not_guardian"));
        }
        if fields.contains_key("actor_id") {
            return Err(KernelError::Invalid(
                Reason::new("field.not_creatable").with("field", "actor_id"),
            ));
        }
        let mut retries = 0;
        loop {
            let mut s = self.open(ctx, true).await?;
            let r = async {
                let mut fields = fields.clone();
                let membership = match membership {
                    Some(m) => m,
                    None => self.guardian_home(&s, ctx, entity, &mut fields).await?,
                };
                let child = self.list_new_child(&s, ctx, membership, &role).await?;
                // The child is now the caller's: read the principal again, then the record is theirs to create.
                s.principal = self.principal(&s.tx, ctx).await?;
                fields.insert("actor_id".into(), Value::Uuid(child.0));
                let record = self.s_create(&s, ctx, entity, fields).await?;
                // The answer is the record as they read it, not every value they sent.
                let id = match record.get("id") {
                    Some(Value::Uuid(id)) => *id,
                    _ => {
                        return Err(KernelError::Config(format!(
                            "{entity}: a record without an id"
                        )));
                    }
                };
                let read = self.s_get(&s, ctx, entity, kernel_api::RecordId(id));
                let record = read.await?;
                Ok((child, record))
            }
            .await;
            match self.finish(s, r).await {
                Err(KernelError::Contended(_)) if retries < CONTENDED_RETRIES => retries += 1,
                r => break r,
            }
        }
    }

    /// The caller's guardian membership when they name none: the one at the org unit the child's record names, else
    /// the first they hold, and only that one is tried. A record that names no unit (left out, or null) gets that
    /// membership's; the unit it names is never changed. Only chosen here: `list_new_child` locks it and checks it
    /// like one they name.
    async fn guardian_home(
        &self,
        s: &crate::session::Session,
        ctx: &RequestCtx,
        entity: &str,
        fields: &mut Record,
    ) -> Result<Uuid, KernelError> {
        let roles = self.base_setting(CHILDREN_ROLES.0)?;
        let roles = crate::readers::words(&roles);
        let mut own = self
            .live_memberships(
                &s.tx,
                ctx.tenant,
                ctx.actor.0,
                &Residual::Always,
                self.limits.memberships,
            )
            .await?;
        own.retain(|m| text_of(m, "role").is_some_and(|r| roles.contains(&r)));
        // Where the record sits: its one place in the org tree that a create may set. A record with several, or none,
        // is left as it was sent.
        let t = self.internal(entity)?;
        let scopes = t.access.iter().flat_map(|a| &a.closures);
        let scopes: Vec<&str> = scopes.map(|c| c.column).collect();
        let unit = match scopes[..] {
            [c] if t.create_fields.iter().flatten().any(|f| f == c) => Some(c),
            _ => None,
        };
        let asked = unit
            .and_then(|c| fields.get(c))
            .filter(|v| **v != Value::Null)
            .cloned();
        let at = asked
            .as_ref()
            .and_then(|u| own.iter().position(|m| m.get("org_unit_id") == Some(u)));
        let home = own.into_iter().nth(at.unwrap_or(0));
        let home = home.ok_or_else(|| refusal("identity.not_guardian"))?;
        if let (Some(c), Some(u), None) = (unit, home.get("org_unit_id"), asked) {
            fields.insert(c.into(), u.clone());
        }
        match home.get("id") {
            Some(Value::Uuid(id)) => Ok(*id),
            _ => Err(refusal("identity.not_guardian")),
        }
    }

    /// Mints the child, adds its membership and lists it in the caller's guardian membership; returns the child.
    async fn list_new_child(
        &self,
        s: &crate::session::Session,
        ctx: &RequestCtx,
        membership: Uuid,
        role: &str,
    ) -> Result<ActorId, KernelError> {
        let (t, g, unit) = self.lock_guardian(s, ctx, membership).await?;
        let child = Uuid::now_v7();
        let id = Uuid::new_v4();
        s.tx.query(&Built {
            sql: INSERT_CHILD.to_string(),
            params: vec![
                Param::Uuid(ctx.tenant.0),
                Param::Uuid(id),
                Param::Uuid(child),
                Param::Uuid(unit),
                Param::Text(role.to_string()),
            ],
        })
        .await?;
        self.trail(&s.tx, ctx, t, id, "create", None, None, None)
            .await?;
        self.list_child(s, ctx, t, g, membership, child).await?;
        Ok(ActorId(child))
    }

    /// Locks the caller's own guardian membership `membership` (`identity.not_guardian` for anyone else's, an
    /// unknown one, one whose role carries no guardian authority, or one not live now) and returns its table, its
    /// row and its org unit.
    pub(super) async fn lock_guardian(
        &self,
        s: &crate::session::Session,
        ctx: &RequestCtx,
        membership: Uuid,
    ) -> Result<(&crate::catalog::Table, kernel_api::Record, Uuid), KernelError> {
        let not_guardian = || refusal("identity.not_guardian");
        let t = self.catalog.table(MEMBERSHIPS).ok_or_else(not_guardian)?;
        let rows =
            s.tx.query(&query::select_by_id_for_update(
                t,
                ctx.tenant,
                membership,
                &Residual::Always,
            )?)
            .await?;
        let g = db::decode(t, rows.first().ok_or_else(not_guardian)?)?;
        let own = g.get("actor_id") == Some(&Value::Uuid(ctx.actor.0));
        let carries = self
            .base_setting(CHILDREN_ROLES.0)?
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r.as_str())
            .any(|r| text_of(&g, "role").as_deref() == Some(r));
        if !own || !carries {
            return Err(not_guardian());
        }
        let unit = match g.get("org_unit_id") {
            Some(Value::Uuid(u)) => *u,
            _ => return Err(not_guardian()),
        };
        // The role must be one the caller holds there now: the principal reads live memberships only, so an ended
        // guardian role adds no child, whatever its row still says.
        let held = text_of(&g, "role").is_some_and(|r| s.principal.units_of(&r).contains(&unit));
        // And the row as locked: an end that came in between the principal's read and this lock shows here.
        let live = match g.get("ends_at") {
            None | Some(Value::Null) => true,
            Some(Value::Time(at)) => *at > self.clock.now(ctx.tenant),
            _ => false,
        };
        if !held || !live {
            return Err(not_guardian());
        }
        Ok((t, g, unit))
    }

    /// Lists `child` in the locked guardian membership `g` (at most `records.membership_children_max`) and trails
    /// the write with the caller's context. A child it already lists stays listed once.
    pub(super) async fn list_child(
        &self,
        s: &crate::session::Session,
        ctx: &RequestCtx,
        t: &crate::catalog::Table,
        mut g: kernel_api::Record,
        membership: Uuid,
        child: Uuid,
    ) -> Result<(), KernelError> {
        let mut children = uuids(g.get("children"));
        if children.contains(&child) {
            return Ok(());
        }
        children.push(child);
        let list =
            serde_json::Value::from(children.iter().map(|c| c.to_string()).collect::<Vec<_>>());
        g.insert("children".into(), Value::Json(list.clone()));
        self.check_children_count(t, &g)?;
        s.tx.query(&Built {
            sql: LIST_CHILD.to_string(),
            params: vec![
                Param::Uuid(ctx.tenant.0),
                Param::Uuid(membership),
                Param::Json(list),
            ],
        })
        .await?;
        self.trail(&s.tx, ctx, t, membership, "update", None, None, None)
            .await
    }
}
