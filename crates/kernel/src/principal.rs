//! Who the caller is: system and automation principals, the host directory or `memberships`, acting for.
use std::collections::BTreeSet;

use kernel_api::{Cause, ListQuery, Op, RequestCtx, SYSTEM_ACTOR, TenantId, Value};
use manifest::SYSTEM_ROLE_PREFIX;
use uuid::Uuid;

use crate::access::{PrincipalInfo, Residual};
use crate::db::tx::TenantTx;
use crate::error::refused;
use crate::{Kernel, KernelError, db, query, text_of};

/// Columns of the `memberships` blueprint the kernel reads to know a principal (a core contract).
pub(crate) const MEMBERSHIP_COLUMNS: [&str; 6] = [
    "actor_id",
    "org_unit_id",
    "role",
    "scope",
    "children",
    ENDS_AT,
];
/// The refusal of a person whose access is closed (`access.person_status`, k-access-end).
pub(crate) const ACCESS_CLOSED: &str = "identity.access_closed";
/// When a membership ends (k-access-end): null for none. From then on it gives no right and reaches nobody.
pub(crate) const ENDS_AT: &str = "ends_at";

/// The condition "the membership `$alias` is live at the time `$now`" (a placeholder such as `"$3"`), for fixed SQL:
/// no end, or one after `$now`. Every read of memberships that gives a right or an address uses it, or
/// `Kernel::live_memberships` (lesson id-4). `$now` is the kernel clock's time, never SQL `now()`.
macro_rules! live {
    ($alias:literal, $now:literal) => {
        concat!(
            "(",
            $alias,
            ".ends_at IS NULL OR ",
            $alias,
            ".ends_at > ",
            $now,
            ")"
        )
    };
}
pub(crate) use live;
/// Delegations (acting for someone without being their guardian), a core contract like `memberships`:
/// `actor_id`, `subject_id` and a nullable `until`. A pack without the table allows guardians only.
pub(crate) const DELEGATIONS: &str = "delegations";
/// What a membership may name beside its units, in a pack that has them (k-read-scopes): the records of one kind its
/// holder follows (ids) and the areas (words). The pack's policies say what each opens.
pub(crate) const GROUPS: &str = "groups";
pub(crate) const AREAS: &str = "areas";
/// The table whose rows give a principal their roles (column `role`), read by the edge too: the roles page names a
/// role by that column's value label (k-access-labels).
pub const MEMBERSHIPS: &str = "memberships";
pub(crate) const DELEGATION_COLUMNS: [&str; 3] = ["actor_id", "subject_id", "until"];

pub(crate) fn uuids(v: Option<&Value>) -> Vec<Uuid> {
    match v {
        Some(Value::Json(serde_json::Value::Array(a))) => a
            .iter()
            .filter_map(|x| x.as_str().and_then(|s| Uuid::parse_str(s).ok()))
            .collect(),
        _ => vec![],
    }
}

pub(crate) fn words(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Json(v)) => crate::readers::words(v),
        _ => vec![],
    }
}

/// Adds to `to` what it does not hold yet.
fn add<T: PartialEq>(to: &mut Vec<T>, more: Vec<T>) {
    for x in more {
        if !to.contains(&x) {
            to.push(x);
        }
    }
}

impl Kernel {
    /// Roles as tenant data (ADR 004): principals from `memberships`, policies from the tenant's latest published
    /// set (the pack's default until it publishes one). Replaces the host directory.
    pub fn roles_from_tenant_data(mut self) -> Result<Self, KernelError> {
        let t = self
            .catalog
            .table(MEMBERSHIPS)
            .ok_or_else(|| KernelError::Config("no memberships table".into()))?;
        for c in MEMBERSHIP_COLUMNS {
            t.column(c)
                .ok_or_else(|| KernelError::Config(format!("memberships.{c} is required")))?;
        }
        if let Some(t) = self.catalog.table(DELEGATIONS) {
            for c in DELEGATION_COLUMNS {
                t.column(c)
                    .ok_or_else(|| KernelError::Config(format!("{DELEGATIONS}.{c} is required")))?;
            }
        }
        self.check_role_order()?;
        self.check_child_role()?;
        self.check_support_role()?;
        self.check_birth_dates()?;
        self.check_looked_at()?;
        self.check_invitations()?;
        self.check_signups()?;
        self.check_signup_open()?;
        self.directory = None;
        Ok(self)
    }

    /// The declared principal `ctx` acts as, if it is one: its own role and nothing else, only as a flow.
    pub(crate) fn handed_over(
        &self,
        ctx: &RequestCtx,
    ) -> Result<Option<PrincipalInfo>, KernelError> {
        match self.automation_role(ctx.actor) {
            None => Ok(None),
            Some(_) if ctx.cause != Cause::Flow || ctx.subject != ctx.actor => {
                Err(KernelError::Forbidden)
            }
            Some(role) => Ok(Some(PrincipalInfo {
                roles: vec![role],
                ..Default::default()
            })),
        }
    }

    /// Who the caller is. A system principal (timer, webhook, flow) gets the role `system_<cause>`; a user
    /// comes from the host directory or from the tenant's memberships. Nobody else is anyone.
    pub(crate) async fn principal(
        &self,
        tx: &TenantTx,
        ctx: &RequestCtx,
    ) -> Result<PrincipalInfo, KernelError> {
        if ctx.actor == SYSTEM_ACTOR {
            if ctx.cause == Cause::User {
                return Err(KernelError::Forbidden);
            }
            return Ok(PrincipalInfo {
                roles: vec![format!("{SYSTEM_ROLE_PREFIX}{}", ctx.cause.as_str())],
                ..Default::default()
            });
        }
        // A declared automation principal (automations.yaml): only as a flow, with its own role and nothing else.
        if let Some(p) = self.handed_over(ctx)? {
            return Ok(p);
        }
        if ctx.cause != Cause::User {
            return Err(KernelError::Forbidden);
        }
        // System roles belong to system principals only: a user holding one (a membership row or a host
        // directory entry naming `system_...`) does not get it.
        if let Some(d) = &self.directory {
            let mut p = d
                .principal(ctx.tenant, ctx.actor)
                .ok_or(KernelError::Forbidden)?;
            p.roles.retain(|r| !r.starts_with(SYSTEM_ROLE_PREFIX));
            return Ok(p);
        }
        let mut rows = self
            .live_memberships(
                tx,
                ctx.tenant,
                ctx.actor.0,
                &Residual::Always,
                self.limits.memberships,
            )
            .await?;
        if rows.is_empty() {
            return Err(KernelError::Forbidden);
        }
        // A closed record takes away its kind's roles, with their scopes, units, children and pairs; a person with
        // no role left is nobody, on every kernel call (sign-in refuses them too, k-access-end).
        let closed = self.closed_roles(tx, ctx.tenant, ctx.actor.0).await?;
        if Self::none_left(&closed, &rows) {
            return Err(KernelError::Refused(refused(ACCESS_CLOSED)));
        }
        rows.retain(|r| text_of(r, "role").is_none_or(|role| !closed.contains(&role)));
        // A scope belongs to its membership's role: a user who is coordinator at one site and holds a wider
        // membership of another role is a coordinator at that site only (no union across roles).
        let mut p = PrincipalInfo::default();
        for r in &rows {
            if let Some(role) = text_of(r, "role")
                && !role.starts_with(SYSTEM_ROLE_PREFIX)
            {
                if !p.roles.contains(&role) {
                    p.roles.push(role.clone());
                }
                let scope = p.scopes.entry(role.clone()).or_default();
                add(scope, uuids(r.get("scope")));
                // So do the groups and the areas it names.
                let groups = p.groups.entry(role.clone()).or_default();
                add(groups, uuids(r.get(GROUPS)));
                add(
                    p.areas.entry(role.clone()).or_default(),
                    words(r.get(AREAS)),
                );
                // The unit of the membership itself: where the caller holds this role.
                if let Some(Value::Uuid(u)) = r.get("org_unit_id") {
                    let units = p.units.entry(role.clone()).or_default();
                    if !units.contains(u) {
                        units.push(*u);
                    }
                }
                // Children belong to their membership's role too: a staff membership that lists children makes
                // nobody a parent of them. A system-role row gives neither.
                let children = p.children.entry(role).or_default();
                add(children, uuids(r.get("children")));
            }
        }
        self.add_paired(tx, ctx, &mut p).await?;
        self.person_rights(tx, ctx.tenant, ctx.actor.0, &mut p)
            .await?;
        Ok(p)
    }

    /// The other party of the caller's live pairs (blueprint `access.pairs`, G3), for each role the caller holds:
    /// the rows where the caller is `by` and the state is a live one, read with no access filter (this
    /// is what the policies are about to be given) but inside the caller's tenant. At most `limits.memberships` rows
    /// per state are read: a caller with more live pairs sees the first ones only (fails closed, never wider).
    async fn add_paired(
        &self,
        tx: &TenantTx,
        ctx: &RequestCtx,
        p: &mut PrincipalInfo,
    ) -> Result<(), KernelError> {
        for t in self.catalog.tables() {
            let Some(pr) = t.access.as_ref().and_then(|a| a.pairs.as_ref()) else {
                continue;
            };
            if !p.roles.iter().any(|r| r == pr.role) {
                continue;
            }
            for state in &pr.states {
                let q = ListQuery::default()
                    .filter(pr.by, Op::Eq, Value::Uuid(ctx.actor.0))
                    .filter(pr.state, Op::Eq, Value::Text(state.to_string()))
                    .limit(self.limits.memberships);
                let rows = tx
                    .query(&query::select_list(
                        t,
                        ctx.tenant,
                        &q,
                        &Residual::Always,
                        self.limits.list,
                    )?)
                    .await?;
                let mine = p.paired.entry(pr.role.to_string()).or_default();
                for row in &rows {
                    if let Some(Value::Uuid(b)) = db::decode(t, row)?.get(pr.to)
                        && !mine.contains(b)
                    {
                        mine.push(*b);
                    }
                }
            }
        }
        Ok(())
    }

    /// A user acting for someone else (ADR 004, 006) must be their guardian (a membership's `children`) or hold an
    /// active delegation (`delegations`: actor, subject, optional end). Anyone else is refused, whatever the header
    /// says: the check is here, in the one door, so no route can skip it. Role-independent by design (ADR 004): a
    /// child listed on any of the caller's memberships (system-role rows aside) counts, whatever role the membership
    /// has; what the caller may then do is the policies' answer for the subject. Nobody acts for a tenant-wide admin
    /// (review of lane KD4's bulk create, decided): not through a delegation, whenever it was written, nor as a
    /// guardian, so a delegation can never lend admin rights, not even one an admin wrote.
    pub(crate) async fn check_acting_for(
        &self,
        tx: &TenantTx,
        ctx: &RequestCtx,
        p: &PrincipalInfo,
    ) -> Result<(), KernelError> {
        if ctx.actor == ctx.subject || ctx.actor == SYSTEM_ACTOR {
            return Ok(());
        }
        let not_allowed = || KernelError::Refused(refused("auth.acting_for_not_allowed"));
        let (rows, cut) = self.memberships_read(tx, ctx.tenant, ctx.subject.0).await?;
        // A subject with more memberships than one read takes: the admin row could be one not read.
        if cut {
            return Err(not_allowed());
        }
        // Nobody acts for a person whose access is closed (k-access-end): a suspended child's guardian included.
        let closed = self.closed_roles(tx, ctx.tenant, ctx.subject.0).await?;
        if Self::none_left(&closed, &rows) {
            return Err(not_allowed());
        }
        for m in rows {
            if self.tenant_wide_admin(tx, ctx.tenant, &m).await? {
                return Err(not_allowed());
            }
        }
        if p.all_children().contains(&ctx.subject.0) {
            return Ok(());
        }
        let Some(t) = self.catalog.table(DELEGATIONS) else {
            return Err(not_allowed());
        };
        let q = ListQuery::default()
            .filter("actor_id", Op::Eq, Value::Uuid(ctx.actor.0))
            .filter("subject_id", Op::Eq, Value::Uuid(ctx.subject.0))
            .limit(self.limits.memberships);
        let rows = tx
            .query(&query::select_list(
                t,
                ctx.tenant,
                &q,
                &Residual::Always,
                self.limits.list,
            )?)
            .await?;
        let now = self.clock.now(ctx.tenant);
        for row in &rows {
            match db::decode(t, row)?.get("until") {
                None | Some(Value::Null) => return Ok(()),
                Some(Value::Time(u)) if *u > now => return Ok(()),
                _ => {}
            }
        }
        Err(not_allowed())
    }
}

/// The signed-in person behind a request (its actor, never someone they act for): the roles they hold and the people
/// they have legal authority for (row k-video-join-who: who may join a call besides its participants).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Signer {
    pub roles: std::collections::BTreeSet<String>,
    pub children: std::collections::BTreeSet<Uuid>,
}

impl Kernel {
    /// Who `ctx.actor` is ([`Signer`]), from their own memberships: a person acting for someone else answers as
    /// themself. Opened with the request as it is, so acting for someone the actor may not act for is refused here
    /// like on every other route (`auth.acting_for_not_allowed`), never quietly ignored. A user only; a timer,
    /// webhook, flow or system principal is refused like an unknown person.
    pub async fn signer(&self, ctx: &RequestCtx) -> kernel_api::PortResult<Signer> {
        if ctx.cause != Cause::User {
            return Err(kernel_api::PortError::NotFound);
        }
        // the principal is always the actor's (`principal` reads `ctx.actor`); the open checks the acting-for
        let checked = self.open(ctx, false).await?;
        let p = checked.principal.clone();
        self.finish(checked, Ok(())).await?;
        Ok(Signer {
            roles: p.roles.iter().cloned().collect(),
            children: p.all_children(),
        })
    }

    /// The roles `actor` has lost (`access.person_status`, k-access-end): those of each kind whose records of
    /// theirs all hold a closed status. A person with no record (staff without one, a new account) loses nothing; a
    /// kind without a record of theirs, or with one live record, takes nothing away.
    pub(crate) async fn closed_roles(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        actor: Uuid,
    ) -> Result<BTreeSet<String>, KernelError> {
        let mut shut = BTreeSet::new();
        for t in self.catalog.tables() {
            let Some(ps) = &t.person_status else { continue };
            let rows = tx
                .query(&query::person_status_counts(t, tenant, actor)?)
                .await?;
            for r in rows {
                let kind: Option<String> = r.get(0);
                let open: i64 = r.get(1);
                let roles = ps
                    .roles
                    .iter()
                    .find(|(k, _)| Some(k) == kind.as_ref())
                    .map(|(_, roles)| roles.as_slice())
                    .unwrap_or_default();
                if open == 0 {
                    shut.extend(roles.iter().cloned());
                }
            }
        }
        Ok(shut)
    }

    /// The rights staff gave `actor` on their own live records (`access.person_rights`, k-tutor-creates-pupil), into
    /// `p.rights` under each role that carries one: a right given on a tutor's record is the tutor role's, never the
    /// parent role the same person also holds. Only the roles `p` holds become entities (`principal_entities`, and
    /// `only` keeps the one role's), so a right of a role not held is never read. A closed record gives none.
    pub(crate) async fn person_rights(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        actor: Uuid,
        p: &mut PrincipalInfo,
    ) -> Result<(), KernelError> {
        for t in self.catalog.tables() {
            let Some(ps) = t.person_status.as_ref().filter(|ps| !ps.rights.is_empty()) else {
                continue;
            };
            let rows = tx
                .query(&query::person_rights_held(t, tenant, actor)?)
                .await?;
            for row in rows {
                let kind: Option<String> = row.get(0);
                for (i, r) in ps.rights.iter().enumerate() {
                    let set: bool = row.get(i + 1);
                    if !set || !kind.as_ref().is_some_and(|k| r.kinds.contains(k)) {
                        continue;
                    }
                    for role in &r.roles {
                        let held = p.rights.entry(role.clone()).or_default();
                        if !held.iter().any(|x| x == r.field) {
                            held.push(r.field.to_string());
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Whether `actor`'s access is closed: they lost roles, and none of their memberships `rows` holds another.
    pub(crate) fn none_left(closed: &BTreeSet<String>, rows: &[kernel_api::Record]) -> bool {
        !closed.is_empty()
            && rows
                .iter()
                .all(|r| text_of(r, "role").is_some_and(|role| closed.contains(&role)))
    }

    /// A list of `t` for the kernel's own checks: `select_list`, and live rows only when `t` holds memberships
    /// (k-access-end). A relation into memberships (a pair's provider is a tutor) counts roles that have not ended.
    pub(crate) fn select_current(
        &self,
        t: &crate::catalog::Table,
        tenant: TenantId,
        q: &ListQuery,
        access: &Residual,
    ) -> Result<query::Built, KernelError> {
        if t.name == MEMBERSHIPS {
            query::select_live(
                t,
                tenant,
                q,
                access,
                self.limits.list,
                (ENDS_AT, self.clock.now(tenant)),
            )
        } else {
            query::select_list(t, tenant, q, access, self.limits.list)
        }
    }

    /// The memberships of `actor` live now (no end, or one still ahead: `live!`), at most `limit` (`limit + 1` lets a
    /// caller see a cut), in id order, under `access`. The one read of memberships by person: an ended row gives no
    /// role, scope, unit, child or reach.
    pub(crate) async fn live_memberships(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        actor: Uuid,
        access: &Residual,
        limit: u32,
    ) -> Result<Vec<kernel_api::Record>, KernelError> {
        let t = self.internal(MEMBERSHIPS)?;
        let q = ListQuery::default()
            .filter("actor_id", Op::Eq, Value::Uuid(actor))
            .limit(limit);
        let built = query::select_live(
            t,
            tenant,
            &q,
            access,
            query::ListLimits {
                default: limit,
                max: limit.max(self.limits.list.max),
            },
            (ENDS_AT, self.clock.now(tenant)),
        )?;
        tx.query(&built)
            .await?
            .iter()
            .map(|r| db::decode(t, r))
            .collect()
    }

    /// Of `actors`, those with a membership of the caller's agency that the caller may see (an occurrence's organiser
    /// is one, KD3). Read under the caller's own view of memberships, so a member they may not see, another agency's
    /// person and an unknown id are alike: absent. At most the declared `limits.related` ids are looked up (the rest read as absent).
    pub async fn visible_members(
        &self,
        ctx: &RequestCtx,
        actors: &[Uuid],
    ) -> kernel_api::PortResult<std::collections::BTreeSet<Uuid>> {
        let t = self.internal(MEMBERSHIPS)?;
        if actors.is_empty() {
            return Ok(std::collections::BTreeSet::new());
        }
        let s = self.open(ctx, false).await?;
        let r = async {
            let view = self.residual(&s, ctx, t, "view")?;
            let mut out = std::collections::BTreeSet::new();
            if view == crate::access::Residual::Never {
                return Ok(out);
            }
            // A person whose memberships have all ended is no member (k-access-end).
            for a in actors.iter().take(self.limits.related as usize) {
                if !self
                    .live_memberships(&s.tx, ctx.tenant, *a, &view, 1)
                    .await?
                    .is_empty()
                {
                    out.insert(*a);
                }
            }
            Ok(out)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }
}
