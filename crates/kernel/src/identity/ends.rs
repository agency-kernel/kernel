//! Ending a membership (k-access-end): from the end on, the role gives no right and no address (`principal::live!`).
//! The row stays, for the history; no update or command changes `ends_at` (`ends_at_unchanged`).
use kernel_api::{Record, RequestCtx, Value};
use uuid::Uuid;

use super::fixed;
use crate::access::Residual;
use crate::config::ADMIN_ROLES;
use crate::db::Param;
use crate::principal::{ENDS_AT, MEMBERSHIPS};
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError, db, query};

/// An update or a command leaves a membership's `ends_at` as it was: only [`Kernel::end_membership`] cuts a live role
/// short, with its checks (one's own role, the agency's last admin). A create may set one (a role that ends later
/// takes nothing from anyone). 422 `field.not_updatable`.
pub(crate) fn ends_at_unchanged(
    t: &crate::catalog::Table,
    before: &Record,
    after: &Record,
) -> Result<(), KernelError> {
    fn set(r: &Record) -> Option<&Value> {
        r.get(ENDS_AT).filter(|v| **v != Value::Null)
    }
    if t.name != MEMBERSHIPS || set(before) == set(after) {
        return Ok(());
    }
    crate::records::invalid_all(vec![
        kernel_api::Reason::new("field.not_updatable").with("field", ENDS_AT),
    ])
}

/// Ends a live membership at `$3` (none ended twice: the row must still be live then).
pub(crate) const END_MEMBERSHIP: &str = concat!(
    "UPDATE memberships m SET ends_at = $3, version = m.version + 1, updated_at = now() \
     WHERE m.tenant_id = $1 AND m.id = $2 AND ",
    crate::principal::live!("m", "$3"),
    " RETURNING m.id"
);

/// One agency's ends of admin memberships, one at a time until commit: two admins ending each other at once would each
/// see the other still live and leave the agency with none.
pub(crate) const ADMIN_END_LOCK: &str =
    "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text || '/kernel/admin_end', 0))";

impl Kernel {
    /// Ends the membership `id` now, as `ctx`, and answers the row as stored.
    ///
    /// Refusals, before any write: a row the caller may not see is not found; one outside what the caller could grant
    /// (`create` on it) forbidden; one already ended `membership.ended`; then the writer's reach as for a grant
    /// (`membership.beyond_reach`, `membership.self_grant`, `membership.admin_grant`); and the last live tenant-wide
    /// admin of the agency is kept (`membership.last_admin`).
    pub async fn end_membership(&self, ctx: &RequestCtx, id: Uuid) -> Result<Record, KernelError> {
        let t = self.internal(MEMBERSHIPS)?;
        unit!(self, ctx, true, |s| {
            async {
                let view = self.residual(s, ctx, t, "view")?;
                let rows =
                    s.tx.query(&query::select_by_id_for_update(t, ctx.tenant, id, &view)?)
                        .await?;
                let row = db::decode(t, rows.first().ok_or(KernelError::NotFound)?)?;
                let grant = self.residual(s, ctx, t, "create")?;
                if s.tx
                    .query(&query::exists_by_id(t, ctx.tenant, id, &grant)?)
                    .await?
                    .is_empty()
                {
                    return Err(KernelError::Forbidden);
                }
                let now = self.clock.now(ctx.tenant);
                if matches!(row.get(ENDS_AT), Some(Value::Time(e)) if *e <= now) {
                    return Err(super::refusal("membership.ended"));
                }
                self.check_membership_write(s, ctx, t, &row).await?;
                if self.tenant_wide_admin(&s.tx, ctx.tenant, &row).await? {
                    // Read committed: once the lock is held, the check below sees every end committed before it.
                    s.tx.query(&fixed(ctx.tenant, ADMIN_END_LOCK, vec![]))
                        .await?;
                    if !self.another_admin(s, ctx.tenant, id).await? {
                        return Err(super::refusal("membership.last_admin"));
                    }
                }
                // The row is locked and live: the update ends exactly it.
                let n =
                    s.tx.query(&fixed(
                        ctx.tenant,
                        END_MEMBERSHIP,
                        vec![Param::Uuid(id), Param::Time(now)],
                    ))
                    .await?
                    .len();
                if n != 1 {
                    return Err(KernelError::Contended(format!("{id} changed meanwhile")));
                }
                // Their last live membership ended: their push devices go with it (ADR 045).
                if let Some(Value::Uuid(actor)) = row.get("actor_id") {
                    let live = crate::messaging::recipients::LIVE_MEMBER;
                    let still = vec![Param::Uuid(*actor), Param::Time(now)];
                    if s.tx
                        .query(&fixed(ctx.tenant, live, still))
                        .await?
                        .is_empty()
                    {
                        crate::push_devices::delete_all(&s.tx, ctx.tenant, *actor).await?;
                    }
                }
                let mut ended = row.clone();
                ended.insert(ENDS_AT.to_string(), Value::Time(now));
                self.trail(&s.tx, ctx, t, id, "end", None, None, None)
                    .await?;
                Ok(ended)
            }
            .await
        })
    }

    /// Whether the role of the membership `m` is lost with its person's closed record (`closed_roles`): they cannot act
    /// in it. A row that names nobody counts as lost (fail closed).
    async fn closed_admin(
        &self,
        tx: &crate::db::tx::TenantTx,
        tenant: kernel_api::TenantId,
        m: &Record,
    ) -> Result<bool, KernelError> {
        let (Some(Value::Uuid(actor)), Some(Value::Text(role))) =
            (m.get("actor_id"), m.get("role"))
        else {
            return Ok(true);
        };
        Ok(self.closed_roles(tx, tenant, *actor).await?.contains(role))
    }

    /// Whether a tenant-wide admin membership other than `id` remains with no end set (a lasting one), of someone whose
    /// record is not closed (k-last-admin-closed). Read as the kernel, every admin role's live rows up to the list cap: a
    /// cut read answers no (fail closed: the end is refused).
    pub(crate) async fn another_admin(
        &self,
        s: &crate::session::Session,
        tenant: kernel_api::TenantId,
        id: Uuid,
    ) -> Result<bool, KernelError> {
        let t = self.internal(MEMBERSHIPS)?;
        let admin = self.base_setting(ADMIN_ROLES.0)?;
        for role in admin
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r.as_str())
        {
            let max = self.limits.list.max;
            let q = kernel_api::ListQuery::default()
                .filter("role", kernel_api::Op::Eq, Value::Text(role.to_string()))
                .limit(max);
            let rows =
                s.tx.query(&self.select_current(t, tenant, &q, &Residual::Always)?)
                    .await?;
            if rows.len() >= max as usize {
                return Ok(false);
            }
            for r in &rows {
                let m = db::decode(t, r)?;
                // Only a lasting admin keeps the agency: one whose role is set to end would leave it with none.
                if m.get("id") != Some(&Value::Uuid(id))
                    && !matches!(m.get(ENDS_AT), Some(Value::Time(_)))
                    && self.tenant_wide_admin(&s.tx, tenant, &m).await?
                    && !self.closed_admin(&s.tx, tenant, &m).await?
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}
