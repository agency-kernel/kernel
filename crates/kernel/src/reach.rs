//! Who may hand out a role (ADR 004): a membership is within a granter's reach when ONE membership of the granter
//! both ranks at least as high as its role and manages (`scope`) every org unit it names (its own and those it
//! manages), and holds every child it gives guardian authority over (`children`: each child's memberships all inside
//! that membership's scope; a child unknown to the agency, with no membership, is refused). Rank and scope always come
//! from the same membership, never from different ones: a coordinator of one
//! site who is also a tutor across the network cannot combine the coordinator's rank with the tutor's reach. The rank
//! is the role's position in the declared `access.role_order` (lowest first, a pack value); a role it does not list
//! ranks above every role, so nobody hands it out, and a granter's unlisted role grants nothing.
//!
//! Used for every membership a user writes: create, update and commands, each for the row before and after the change
//! (`Kernel::s_create`, `Kernel::s_update`, `Kernel::s_command`). A coordinator of a site cannot make or become a
//! director, of that site or of any other.
use kernel_api::{Cause, ConfigKey, ListQuery, Op, Reason, Record, RequestCtx, TenantId, Value};
use uuid::Uuid;

use crate::access::Residual;
use crate::catalog::Table;
use crate::db::Param;
use crate::db::tx::TenantTx;
use crate::principal::{MEMBERSHIPS, uuids};
use crate::query::Built;
use crate::session::Session;
use crate::{Kernel, KernelError, db, query, text_of};

/// The roles in rank order, lowest first (declared config, `packs/core/config-registry.yaml`).
pub(crate) const ROLE_ORDER: ConfigKey = ConfigKey("access.role_order");

/// The org units among `$2` that sit under none of the units `$3` (closure self links included).
const OUTSIDE_SCOPE: &str = "SELECT count(*) FROM unnest($2::uuid[]) AS u(id) WHERE NOT EXISTS \
     (SELECT 1 FROM org_closure c WHERE c.tenant_id = $1 AND c.descendant = u.id AND c.ancestor = ANY($3))";

/// The children among `$2` (guardian authority, `memberships.children`) that the units `$3` do not hold: a child with
/// no membership (unknown to the agency, fail closed), or with any membership outside those units.
const CHILDREN_OUTSIDE: &str = "SELECT count(*) FROM unnest($2::uuid[]) AS ch(id) WHERE \
     NOT EXISTS (SELECT 1 FROM memberships m WHERE m.tenant_id = $1 AND m.actor_id = ch.id) \
     OR EXISTS (SELECT 1 FROM memberships m WHERE m.tenant_id = $1 AND m.actor_id = ch.id AND NOT EXISTS \
     (SELECT 1 FROM org_closure c WHERE c.tenant_id = $1 AND c.descendant = m.org_unit_id AND c.ancestor = ANY($3)))";

/// The fixed SQL of this module (guardrails lint).
pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![OUTSIDE_SCOPE, CHILDREN_OUTSIDE]
}

fn beyond() -> KernelError {
    KernelError::Refused(Reason::new("membership.beyond_reach"))
}

impl Kernel {
    /// The rank of `role` in `access.role_order`, if the order lists it.
    fn role_rank(&self, role: &str) -> Result<Option<usize>, KernelError> {
        let order = self.base_setting(ROLE_ORDER.0)?;
        Ok(order
            .as_array()
            .and_then(|a| a.iter().position(|r| r.as_str() == Some(role))))
    }

    /// Refuses a role order that lists a role twice (a rank would depend on which copy is found first).
    pub(crate) fn check_role_order(&self) -> Result<(), KernelError> {
        let order = self.base_setting(ROLE_ORDER.0)?;
        let mut seen = std::collections::BTreeSet::new();
        for r in order.as_array().into_iter().flatten() {
            let r = r.as_str().unwrap_or_default();
            if !seen.insert(r.to_string()) {
                return Err(KernelError::Config(format!(
                    "{}: {r} is listed twice",
                    ROLE_ORDER.0
                )));
            }
        }
        Ok(())
    }

    /// The memberships of `actor` (the granter), as stored.
    async fn memberships_of(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        actor: Uuid,
    ) -> Result<Vec<Record>, KernelError> {
        let t = self.internal(MEMBERSHIPS)?;
        let q = ListQuery::default()
            .filter("actor_id", Op::Eq, Value::Uuid(actor))
            .limit(self.limits.memberships);
        let rows = tx
            .query(&query::select_list(
                t,
                tenant,
                &q,
                &Residual::Always,
                self.limits.list,
            )?)
            .await?;
        rows.iter().map(|r| db::decode(t, r)).collect()
    }

    /// Refuses (`membership.beyond_reach`) a membership row that no single membership of `granter` reaches.
    pub(crate) async fn within_reach(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        granter: Uuid,
        m: &Record,
    ) -> Result<(), KernelError> {
        let Some(rank) = text_of(m, "role")
            .map(|r| self.role_rank(&r))
            .transpose()?
            .flatten()
        else {
            return Err(beyond());
        };
        let children = uuids(m.get("children"));
        let mut units = uuids(m.get("scope"));
        match m.get("org_unit_id") {
            Some(Value::Uuid(u)) => units.push(*u),
            _ => return Err(beyond()),
        }
        for g in self.memberships_of(tx, tenant, granter).await? {
            let Some(own) = text_of(&g, "role")
                .map(|r| self.role_rank(&r))
                .transpose()?
                .flatten()
            else {
                continue;
            };
            if own < rank {
                continue;
            }
            let rows = tx
                .query(&Built {
                    sql: OUTSIDE_SCOPE.to_string(),
                    params: vec![
                        Param::Uuid(tenant.0),
                        Param::UuidArray(units.clone()),
                        Param::UuidArray(uuids(g.get("scope"))),
                    ],
                })
                .await?;
            // No answer counts as outside (fail closed).
            if rows.first().map_or(1, |r| r.get::<_, i64>(0)) != 0 {
                continue;
            }
            // Guardian authority (`children`) only over people the same membership manages.
            if !children.is_empty() {
                let rows = tx
                    .query(&Built {
                        sql: CHILDREN_OUTSIDE.to_string(),
                        params: vec![
                            Param::Uuid(tenant.0),
                            Param::UuidArray(children.clone()),
                            Param::UuidArray(uuids(g.get("scope"))),
                        ],
                    })
                    .await?;
                if rows.first().map_or(1, |r| r.get::<_, i64>(0)) != 0 {
                    continue;
                }
            }
            return Ok(());
        }
        Err(beyond())
    }

    /// A membership a user writes (`row`: the record as it will be stored, or as it was before a change) must be
    /// within the writer's reach. System and automation writers are judged by their policies alone.
    pub(crate) async fn check_membership_write(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        row: &Record,
    ) -> Result<(), KernelError> {
        if t.name != MEMBERSHIPS || ctx.cause != Cause::User {
            return Ok(());
        }
        self.within_reach(&s.tx, ctx.tenant, ctx.actor.0, row).await
    }
}
