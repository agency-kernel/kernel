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
//!
//! Sign-in invitations hold every membership of the invited person to the inviter's reach the same way (kernel
//! `identity`).
//!
//! Two more refusals on the user path (review of lane KD4's memberships edge): nobody writes their own membership
//! (`membership.self_grant`: a grant within reach is still a promotion of oneself, e.g. a manager making themselves a
//! tenant-wide coordinator, which is an admin), and only a tenant-wide admin writes a membership that makes one
//! (`membership.admin_grant`: an admin role, `admin.roles`, over a scope that manages every org unit). And for every
//! writer: guardian authority (`children`) only on a role that carries it (`access.children_roles`,
//! `membership.children_role`): an actor acts for any child any of their memberships lists.
//!
//! A role whose own policies are not limited to a unit (`access::unit_unlimited_roles`, derived from the tenant's
//! live policy set: a remote coordinator reads every site's remote pairs, a manager everything) reaches the whole
//! tenant wherever its membership is seated, whatever its rank. Handing one out is therefore tenant-wide: the one
//! granter membership must manage every org unit (its scope covers the root), or hold a role that is itself not
//! limited to a unit. A coordinator of one site, though ranked above a remote coordinator, cannot make one.
use std::collections::BTreeSet;

use kernel_api::{Cause, ConfigKey, ListQuery, Op, Reason, Record, RequestCtx, TenantId, Value};
use uuid::Uuid;

use crate::access::Residual;
use crate::catalog::Table;
use crate::db::Param;
use crate::db::tx::TenantTx;
use crate::principal::{AREAS, DELEGATIONS, GROUPS, MEMBERSHIPS, live, uuids, words};
use crate::query::Built;
use crate::session::Session;
use crate::{Kernel, KernelError, db, query, text_of};

/// The Cedar type of a person (the principal's type): access attributes of this type name people.
pub(crate) const PERSON_TYPE: &str = "User";

/// The roles in rank order, lowest first (declared config, `packs/core/config-registry.yaml`).
pub(crate) const ROLE_ORDER: ConfigKey = ConfigKey("access.role_order");

/// The roles whose memberships may list children (guardian authority); declared config.
pub(crate) const CHILDREN_ROLES: ConfigKey = ConfigKey("access.children_roles");

/// In a setting that lists roles: the tenant's administrators (`tenant_wide_admin`), never a role of that name.
const TENANT_ADMIN: &str = "tenant_admin";

/// The org units among `$2` that sit under none of the units `$3` (closure self links included).
const OUTSIDE_SCOPE: &str = "SELECT count(*) FROM unnest($2::uuid[]) AS u(id) WHERE NOT EXISTS \
     (SELECT 1 FROM org_closure c WHERE c.tenant_id = $1 AND c.descendant = u.id AND c.ancestor = ANY($3))";

/// The children among `$2` (guardian authority, `memberships.children`) that the units `$3` do not hold: a child with
/// no live membership (unknown to the agency, or gone: fail closed), or with any membership outside those units
/// (ended ones included: fail closed).
const CHILDREN_OUTSIDE: &str = concat!(
    "SELECT count(*) FROM unnest($2::uuid[]) AS ch(id) WHERE NOT EXISTS (SELECT 1 FROM memberships m \
     WHERE m.tenant_id = $1 AND m.actor_id = ch.id AND ",
    live!("m", "$4"),
    ") OR EXISTS (SELECT 1 FROM memberships m WHERE m.tenant_id = $1 AND m.actor_id = ch.id AND NOT EXISTS \
     (SELECT 1 FROM org_closure c WHERE c.tenant_id = $1 AND c.descendant = m.org_unit_id AND c.ancestor = ANY($3)))"
);

/// The tenant's org units that sit under none of the units `$2`.
const UNITS_OUTSIDE: &str = "SELECT count(DISTINCT u.descendant) FROM org_closure u WHERE u.tenant_id = $1 \
     AND NOT EXISTS (SELECT 1 FROM org_closure c WHERE c.tenant_id = $1 AND c.descendant = u.descendant \
     AND c.ancestor = ANY($2))";

/// The fixed SQL of this module (guardrails lint).
pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![OUTSIDE_SCOPE, CHILDREN_OUTSIDE, UNITS_OUTSIDE]
}

pub(crate) fn beyond() -> KernelError {
    KernelError::Refused(Reason::new("membership.beyond_reach"))
}

impl Kernel {
    /// The rank of `role` in `access.role_order`, if the order lists it.
    pub(crate) fn role_rank(&self, role: &str) -> Result<Option<usize>, KernelError> {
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

    /// The memberships through which `actor` (the granter) reaches: live ones (k-access-end), in a role their own closed
    /// record has not taken away (`closed_roles`, as `principal` reads them). Another role of theirs may still pass the
    /// policy, and an invitation is redeemed when its creator is not there to be refused.
    pub(crate) async fn memberships_of(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        actor: Uuid,
    ) -> Result<Vec<Record>, KernelError> {
        let mut rows = self
            .live_memberships(
                tx,
                tenant,
                actor,
                &Residual::Always,
                self.limits.memberships,
            )
            .await?;
        let closed = self.closed_roles(tx, tenant, actor).await?;
        rows.retain(|r| text_of(r, "role").is_none_or(|role| !closed.contains(&role)));
        Ok(rows)
    }

    /// Every membership of `person`, ended ones included: what reads it limits a right (is the person a tenant-wide
    /// admin, does a writer reach all of them), so a row it skipped could only widen one (k-access-end). Also whether there were more than `kernel.memberships_read_max` (then only that
    /// many are returned). A check that must see every row (is this person a tenant-wide admin?) fails closed on a cut
    /// read: the row it misses could be the admin one (REV review of lane KD4b's bulk create, M2).
    pub(crate) async fn memberships_read(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        person: Uuid,
    ) -> Result<(Vec<Record>, bool), KernelError> {
        let t = self.internal(MEMBERSHIPS)?;
        let n = self.limits.memberships;
        let one_more = n.saturating_add(1);
        let q = ListQuery::default()
            .filter("actor_id", Op::Eq, Value::Uuid(person))
            .limit(one_more);
        let rows = tx
            .query(&query::select_list(
                t,
                tenant,
                &q,
                &Residual::Always,
                query::ListLimits {
                    default: one_more,
                    max: one_more,
                },
            )?)
            .await?;
        let mut out = rows
            .iter()
            .map(|r| db::decode(t, r))
            .collect::<Result<Vec<_>, _>>()?;
        let cut = out.len() > n as usize;
        out.truncate(n as usize);
        Ok((out, cut))
    }

    /// Refuses (`access.not_admin`) a caller without one admin-role membership (`admin.roles`) whose scope manages
    /// every org unit of the tenant: what holds for the whole tenant is changed by tenant-wide admins only.
    pub(crate) async fn require_tenant_wide(
        &self,
        s: &Session,
        ctx: &RequestCtx,
    ) -> Result<(), KernelError> {
        // Publishing for someone else is not tenant administration.
        if ctx.actor != ctx.subject {
            return Err(KernelError::Refused(Reason::new("access.not_admin")));
        }
        for g in self.memberships_of(&s.tx, ctx.tenant, ctx.actor.0).await? {
            if self.tenant_wide_admin(&s.tx, ctx.tenant, &g).await? {
                return Ok(());
            }
        }
        Err(KernelError::Refused(Reason::new("access.not_admin")))
    }

    /// Whether the membership `m` makes its holder a tenant-wide admin: an admin role (`admin.roles`) whose scope
    /// manages every org unit of the tenant. Judged when a membership or an invitation is written, on the org tree
    /// as it is then: an org-unit change that widens a scope to the whole tenant must check admins again (lesson me-8).
    pub(crate) async fn tenant_wide_admin(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        m: &Record,
    ) -> Result<bool, KernelError> {
        let admin = self.base_setting(crate::config::ADMIN_ROLES.0)?;
        let role = text_of(m, "role");
        let is_admin_role = admin
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r.as_str())
            .any(|r| role.as_deref() == Some(r));
        if !is_admin_role {
            return Ok(false);
        }
        self.covers_tenant(tx, tenant, uuids(m.get("scope"))).await
    }

    /// Whether the scope `scope` manages every org unit of the tenant. A scope managing nothing is not tenant-wide
    /// (even in a tenant without org units yet); no answer counts as not (fail closed).
    pub(crate) async fn covers_tenant(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        scope: Vec<Uuid>,
    ) -> Result<bool, KernelError> {
        if scope.is_empty() {
            return Ok(false);
        }
        let rows = tx
            .query(&Built {
                sql: UNITS_OUTSIDE.to_string(),
                params: vec![Param::Uuid(tenant.0), Param::UuidArray(scope)],
            })
            .await?;
        Ok(rows.first().map_or(1, |r| r.get::<_, i64>(0)) == 0)
    }

    /// The roles of the tenant's live policy set that are not limited to a unit (see the module): judged over the
    /// entity types that sit in the org tree (an access attribute with a closure table). Computed once per reach
    /// check and passed to `reaches_via` for every granter membership.
    pub(crate) async fn unit_unlimited_roles(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
    ) -> Result<BTreeSet<String>, KernelError> {
        let eng = self.engine(tx, tenant).await?;
        let located: BTreeSet<&str> = self
            .catalog
            .tables()
            .filter_map(|t| t.access.as_ref())
            .filter(|a| !a.closures.is_empty())
            .map(|a| a.entity_type)
            .collect();
        let ranked: Vec<String> = self
            .base_setting(ROLE_ORDER.0)?
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r.as_str().map(String::from))
            .collect();
        crate::access::unit_unlimited_roles(&eng.policies, &located, &ranked)
    }

    /// Whether the org units `units` all sit under the units `scope` (closure self links included). No answer
    /// counts as outside (fail closed).
    pub(crate) async fn units_inside(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        units: Vec<Uuid>,
        scope: Vec<Uuid>,
    ) -> Result<bool, KernelError> {
        let rows = tx
            .query(&Built {
                sql: OUTSIDE_SCOPE.to_string(),
                params: vec![
                    Param::Uuid(tenant.0),
                    Param::UuidArray(units),
                    Param::UuidArray(scope),
                ],
            })
            .await?;
        Ok(rows.first().map_or(1, |r| r.get::<_, i64>(0)) == 0)
    }

    /// Whether every record that names one of `people` in a person attribute sits inside `scope`. Person
    /// attributes are derived from the blueprints' access maps: every access attribute of Cedar type `User` (the
    /// principal's type), the kind policies compare to the principal (provider, author, beneficiary, substitute...),
    /// so a new person field is covered without a list here. One count per table and person attribute: rows naming
    /// a person whose scope unit is missing or under none of the `scope` units (closure self links included). A record of
    /// no unit at all is the whole tenant's: inside a scope that covers the tenant, outside any other. A table
    /// that names people without any scope attribute counts every such row (fail closed), except a person attribute
    /// that is the row's own creator (`create.as_caller`), left out there.
    pub(crate) async fn records_inside(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        people: &[Uuid],
        scope: &[Uuid],
    ) -> Result<bool, KernelError> {
        if people.is_empty() {
            return Ok(true);
        }
        let whole = self.covers_tenant(tx, tenant, scope.to_vec()).await?;
        for t in self.catalog.tables() {
            let Some(a) = &t.access else { continue };
            let scopes: Vec<&str> = a.closures.iter().map(|c| c.column).collect();
            let outside = if scopes.is_empty() {
                "true".to_string()
            } else {
                scopes
                    .iter()
                    .map(|c| {
                        // A missing unit (NULL) matches no closure row: counted as outside, but for the whole tenant.
                        let placed = if whole {
                            format!("r.{c} IS NOT NULL AND ")
                        } else {
                            String::new()
                        };
                        format!(
                            "{placed}NOT EXISTS (SELECT 1 FROM org_closure c WHERE c.tenant_id = $1 \
                             AND c.descendant = r.{c} AND c.ancestor = ANY($3))"
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" OR ")
            };
            // On a table without a scope attribute, a person attribute that is the record's own creator
            // (`create.as_caller`, G35: a member's own settings) names only that member's own row: it reaches
            // nothing of theirs, so it never puts them out of a writer's reach (with no unit, it would fail every
            // writer closed for good). A scoped table keeps the check.
            let own = a
                .attrs
                .values()
                .filter(|x| x.ent_type == Some(PERSON_TYPE))
                .map(|x| x.column)
                .filter(|c| !scopes.is_empty() || !t.create_as_caller.contains(c))
                .map(|p| format!("r.{p} = ANY($2)"));
            // A field that names a person's record (who follows someone) names the account behind it.
            let behind = (a.attrs.values().filter_map(|x| x.people.as_deref()))
                .filter(|c| c.below == "id")
                .map(|c| {
                    format!(
                        "r.{} IN (SELECT x.id FROM {} x WHERE x.tenant_id = $1 AND x.{} = ANY($2))",
                        c.column, c.table, c.above
                    )
                });
            for names in own.chain(behind) {
                let rows = tx
                    .query(&Built {
                        sql: format!(
                            "SELECT count(*) FROM {} r WHERE r.tenant_id = $1 AND {names} AND ({outside})",
                            t.name
                        ),
                        // The unscoped form has no `$3`: Postgres refuses a parameter the text does not use.
                        params: if scopes.is_empty() {
                            vec![Param::Uuid(tenant.0), Param::UuidArray(people.to_vec())]
                        } else {
                            vec![
                                Param::Uuid(tenant.0),
                                Param::UuidArray(people.to_vec()),
                                Param::UuidArray(scope.to_vec()),
                            ]
                        },
                    })
                    .await?;
                if rows.first().map_or(1, |r| r.get::<_, i64>(0)) != 0 {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// Whether the one granter membership `g` reaches the membership row `m`: its rank at least `m`'s, tenant-wide
    /// when `m`'s role is not limited to a unit (`unlimited`, from `unit_unlimited_roles`), its scope over `m`'s
    /// unit, scope units and children (see the module).
    pub(crate) async fn reaches_via(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        unlimited: &BTreeSet<String>,
        g: &Record,
        m: &Record,
    ) -> Result<bool, KernelError> {
        let role = text_of(m, "role");
        let Some(rank) = role
            .as_deref()
            .map(|r| self.role_rank(r))
            .transpose()?
            .flatten()
        else {
            return Ok(false);
        };
        let mut units = uuids(m.get("scope"));
        match m.get("org_unit_id") {
            Some(Value::Uuid(u)) => units.push(*u),
            _ => return Ok(false),
        }
        let granter_role = text_of(g, "role");
        let Some(own) = granter_role
            .as_deref()
            .map(|r| self.role_rank(r))
            .transpose()?
            .flatten()
        else {
            return Ok(false);
        };
        if own < rank {
            return Ok(false);
        }
        let scope = uuids(g.get("scope"));
        // A role not limited to a unit reaches the whole tenant: only a tenant-wide granter membership hands it out.
        if role.as_ref().is_some_and(|r| unlimited.contains(r))
            && !granter_role.as_ref().is_some_and(|r| unlimited.contains(r))
            && !self.covers_tenant(tx, tenant, scope.clone()).await?
        {
            return Ok(false);
        }
        if !self.units_inside(tx, tenant, units, scope.clone()).await? {
            return Ok(false);
        }
        // What the row reads beyond its units, its granter's own names too, or a granter of the whole tenant gives.
        let (has, gives) = (
            (uuids(g.get(GROUPS)), words(g.get(AREAS))),
            (uuids(m.get(GROUPS)), words(m.get(AREAS))),
        );
        let named =
            gives.0.iter().all(|x| has.0.contains(x)) && gives.1.iter().all(|x| has.1.contains(x));
        if !named && !self.covers_tenant(tx, tenant, scope.clone()).await? {
            return Ok(false);
        }
        // Guardian authority (`children`) only over people the same membership manages.
        let children = uuids(m.get("children"));
        if !children.is_empty() {
            let rows = tx
                .query(&Built {
                    sql: CHILDREN_OUTSIDE.to_string(),
                    params: vec![
                        Param::Uuid(tenant.0),
                        Param::UuidArray(children.clone()),
                        Param::UuidArray(scope.clone()),
                        Param::Time(self.clock.now(tenant)),
                    ],
                })
                .await?;
            if rows.first().map_or(1, |r| r.get::<_, i64>(0)) != 0 {
                return Ok(false);
            }
            // And every record naming a child (a guardian sees the child's sessions, series, reports...).
            if !self.records_inside(tx, tenant, &children, &scope).await? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Refuses (`membership.beyond_reach`) a membership row that no single membership of `granter` reaches.
    pub(crate) async fn within_reach(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        granter: Uuid,
        m: &Record,
    ) -> Result<(), KernelError> {
        let unlimited = self.unit_unlimited_roles(tx, tenant).await?;
        for g in self.memberships_of(tx, tenant, granter).await? {
            if self.reaches_via(tx, tenant, &unlimited, &g, m).await? {
                return Ok(());
            }
        }
        Err(beyond())
    }

    /// A delegation lets its actor act for its subject (`X-Acting-For`), with the subject's roles: as much as a grant
    /// of every membership the subject holds (review of lane KD4's bulk create). So a user writes one (the row as
    /// stored, or as it was) only over a subject one single membership of theirs reaches wholly (every membership of
    /// the subject and every record naming them, as an invitation is judged), and to an actor who is the writer or
    /// someone they reach the same way; anyone else (a subject or actor with no membership, an unknown id) is
    /// `membership.beyond_reach`, so a probe learns nothing it could not see. Within reach, nobody (an admin neither)
    /// delegates a tenant-wide admin (`delegation.admin_subject`; `check_acting_for` refuses acting for one anyway),
    /// and nobody delegates a person to themselves (`delegation.same_person`). The reach check runs first: a
    /// coordinator probing an admin's id gets the answer an unknown id gets (kd4 #12, MUST 2).
    async fn check_delegation_write(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        row: &Record,
    ) -> Result<(), KernelError> {
        let (Some(Value::Uuid(subject)), Some(Value::Uuid(actor))) =
            (row.get("subject_id"), row.get("actor_id"))
        else {
            return Err(beyond());
        };
        if actor == subject {
            return Err(KernelError::Invalid(Reason::new("delegation.same_person")));
        }
        let Some(rows) = self.reached_wholly(s, ctx, *subject).await? else {
            return Err(beyond());
        };
        if *actor != ctx.actor.0 && self.reached_wholly(s, ctx, *actor).await?.is_none() {
            return Err(beyond());
        }
        for m in &rows {
            if self.tenant_wide_admin(&s.tx, ctx.tenant, m).await? {
                return Err(KernelError::Refused(Reason::new(
                    "delegation.admin_subject",
                )));
            }
        }
        Ok(())
    }

    /// The memberships of `person` when one single membership of the writer reaches all of them and every record
    /// naming `person`; `None` otherwise, a person with no membership, or with more than one read takes, too (fail
    /// closed).
    pub(crate) async fn reached_wholly(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        person: Uuid,
    ) -> Result<Option<Vec<Record>>, KernelError> {
        let r = self
            .reached_wholly_by(&s.tx, ctx.tenant, ctx.actor.0, None, person)
            .await?;
        Ok(r.map(|(_, rows)| rows))
    }

    /// Whether a setting that lists roles names the membership `g`: by its role, or, with `TENANT_ADMIN` in the list,
    /// as the tenant's administrator. An administrator's role over a part of the tenant only is not one.
    pub(crate) async fn named_in(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        names: &BTreeSet<String>,
        g: &Record,
    ) -> Result<bool, KernelError> {
        let role = text_of(g, "role").filter(|r| r != TENANT_ADMIN);
        if role.is_some_and(|r| names.contains(&r)) {
            return Ok(true);
        }
        Ok(names.contains(TENANT_ADMIN) && self.tenant_wide_admin(tx, tenant, g).await?)
    }

    /// The same for the memberships of `by`, those `roles` names only when given (`named_in`): the role of the one that
    /// reaches, and the memberships of `person`.
    pub(crate) async fn reached_wholly_by(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        by: Uuid,
        roles: Option<&BTreeSet<String>>,
        person: Uuid,
    ) -> Result<Option<(String, Vec<Record>)>, KernelError> {
        // Every membership of the person, or none: a read cut at `kernel.memberships_read_max` could miss the row
        // that is out of reach or a tenant-wide admin's. For a writer whose scope covers it (a tenant-wide admin),
        // `records_inside` below finds nothing outside, so only this refusal stops the admin check below from
        // judging a partial list (kd4 #15).
        let (rows, cut) = self.memberships_read(tx, tenant, person).await?;
        if cut {
            return Ok(None);
        }
        if rows.is_empty() {
            return Ok(None);
        }
        let unlimited = self.unit_unlimited_roles(tx, tenant).await?;
        for g in self.memberships_of(tx, tenant, by).await? {
            let Some(role) = text_of(&g, "role") else {
                continue;
            };
            if let Some(names) = roles
                && !self.named_in(tx, tenant, names, &g).await?
            {
                continue;
            }
            let mut all = self
                .records_inside(tx, tenant, &[person], &uuids(g.get("scope")))
                .await?;
            for m in &rows {
                if !all {
                    break;
                }
                all = self.reaches_via(tx, tenant, &unlimited, &g, m).await?;
            }
            if all {
                return Ok(Some((role, rows)));
            }
        }
        Ok(None)
    }

    /// Refuses (`membership.too_many_children`, 422) a membership row, as it will be stored, that lists more children
    /// than `records.membership_children_max`: every reach check binds them into its queries (H11). A size limit,
    /// not a reach refusal: it holds for every writer, and only for the row written (the row before a change is
    /// judged by reach alone).
    pub(crate) fn check_children_count(&self, t: &Table, row: &Record) -> Result<(), KernelError> {
        if t.name != MEMBERSHIPS {
            return Ok(());
        }
        let max = self.limits.membership_children;
        let children = uuids(row.get("children"));
        if children.len() > max as usize {
            return Err(KernelError::Invalid(
                Reason::new("membership.too_many_children").with("max", i64::from(max)),
            ));
        }
        // Guardian authority only on a role that carries it (an actor acts for any child any membership lists).
        if !children.is_empty() {
            let guardians = self.base_setting(CHILDREN_ROLES.0)?;
            let role = text_of(row, "role");
            let carries = guardians
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| r.as_str())
                .any(|r| role.as_deref() == Some(r));
            if !carries {
                return Err(KernelError::Invalid(Reason::new(
                    "membership.children_role",
                )));
            }
        }
        Ok(())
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
        if ctx.cause != Cause::User {
            return Ok(());
        }
        if t.name == DELEGATIONS {
            return self.check_delegation_write(s, ctx, row).await;
        }
        if t.name != MEMBERSHIPS {
            return Ok(());
        }
        self.within_reach(&s.tx, ctx.tenant, ctx.actor.0, row)
            .await?;
        // Nobody writes their own membership, even within reach (a grant to oneself is a promotion).
        if matches!(row.get("actor_id"), Some(Value::Uuid(a)) if *a == ctx.actor.0) {
            return Err(KernelError::Refused(Reason::new("membership.self_grant")));
        }
        // Only a tenant-wide admin makes (or changes) one.
        if self.tenant_wide_admin(&s.tx, ctx.tenant, row).await?
            && self.require_tenant_wide(s, ctx).await.is_err()
        {
            return Err(KernelError::Refused(Reason::new("membership.admin_grant")));
        }
        Ok(())
    }
}
