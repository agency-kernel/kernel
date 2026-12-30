//! Support access (ADR 029 item 3): the only way an operator reads a tenant's records. An operator asks with a reason and a
//! length; a longer one waits for a second operator, who is never the one who asked. The grant is a row of the tenant,
//! which its admins see and end.
//!
//! - **Under a grant the operator is a principal of that tenant**, in the pack's declared support role (`support.role`,
//!   pack level only: neither a tenant nor the platform can name another), through the ordinary tenant door.
//! - **Reads only, three times over**: the role is checked when the kernel is built, a support session answers `Never`
//!   for any other action whatever the tenant's own policies say, and its transaction is read-only.
//! - **Logged before it is read.** One audit row per request, committed first: no row, no read. A refused read leaves
//!   its row too.
//! - **The database's clock decides**, on every request. Every way of holding no live grant answers alike.
use kernel_api::{
    ActorId, ConfigKey, PortResult, Reason, Record, RecordId, RequestCtx, TenantId, Utc,
};
use tokio_postgres::Row;
use uuid::Uuid;

use super::audit::{Change, Why, operator_row};
use super::{Operator, access};
use crate::access::PrincipalInfo;
use crate::browse::{Browse, Page};
use crate::db::Param;
use crate::error::refused;
use crate::query::Built;
use crate::session::Session;
use crate::{DbResult, Kernel, KernelError};

/// Emitted by `kernel::schema` after the platform values; the same text as the migration.
pub(crate) const SUPPORT_SQL: &str = r#"-- Support grants (ADR 029 item 3): an operator's time-boxed, read-only look into one tenant, a row of that tenant. The
-- database holds what no code may loosen: who asked never countersigns, a grant that needs a second operator does not start
-- without one, and it never runs longer than it was asked for.
CREATE TABLE IF NOT EXISTS support_grants (
  id uuid PRIMARY KEY,
  tenant_id uuid NOT NULL,
  reason text NOT NULL CHECK (btrim(reason) <> ''),
  minutes integer NOT NULL CHECK (minutes BETWEEN 1 AND 480),
  needs_second boolean NOT NULL,
  requested_by uuid NOT NULL,
  requested_email text NOT NULL,
  requested_at timestamptz NOT NULL DEFAULT now(),
  lapses_at timestamptz NOT NULL,
  approved_by uuid,
  approved_email text,
  starts_at timestamptz,
  ends_at timestamptz,
  ended_at timestamptz,
  ended_by uuid,
  ended_by_operator boolean,
  CONSTRAINT support_grants_second CHECK (approved_by IS NULL OR approved_by <> requested_by),
  CONSTRAINT support_grants_approved CHECK (starts_at IS NULL OR NOT needs_second OR approved_by IS NOT NULL),
  CONSTRAINT support_grants_window CHECK ((starts_at IS NULL) = (ends_at IS NULL)
    AND (ends_at IS NULL OR ends_at <= starts_at + make_interval(mins => minutes))),
  CONSTRAINT support_grants_ended CHECK ((ended_at IS NULL) = (ended_by IS NULL)
    AND (ended_at IS NULL) = (ended_by_operator IS NULL))
);
CREATE INDEX IF NOT EXISTS support_grants_newest ON support_grants (tenant_id, requested_at DESC, id DESC);
SELECT kernel_protect('support_grants');
REVOKE ALL ON support_grants FROM kernel_app;
GRANT SELECT, INSERT ON support_grants TO kernel_app;
GRANT UPDATE (approved_by, approved_email, starts_at, ends_at, ended_at, ended_by, ended_by_operator)
  ON support_grants TO kernel_app;
"#;

/// The role a support grant gives, declared by the pack; empty: this pack allows no support access.
pub(crate) const ROLE: ConfigKey = ConfigKey("support.role");
const MAX_MINUTES: ConfigKey = ConfigKey("support.grant_max_minutes");
/// A grant longer than this waits for a second operator.
const ALONE_MINUTES: ConfigKey = ConfigKey("support.single_approval_max_minutes");

/// What a support session may do. Everything else is refused, whatever a policy says.
const READS: [&str; 3] = ["view", "view_self", "view_summary"];

macro_rules! columns {
    () => {
        "id, reason, minutes, needs_second, requested_by, requested_email, requested_at, lapses_at, approved_by, \
         approved_email, starts_at, ends_at, ended_at, ended_by, ended_by_operator, \
         CASE WHEN ended_at IS NOT NULL THEN 'revoked' WHEN starts_at IS NULL AND lapses_at <= now() THEN 'lapsed' \
         WHEN starts_at IS NULL THEN 'waiting' WHEN ends_at <= now() THEN 'over' ELSE 'live' END"
    };
}

const REQUEST: &str = concat!(
    "INSERT INTO public.support_grants (tenant_id, id, reason, minutes, needs_second, requested_by, \
     requested_email, lapses_at, starts_at, ends_at) \
     SELECT $1, $2, $3, $4::bigint::integer, $5, $6, $7, now() + make_interval(mins => $8::bigint::integer), \
     CASE WHEN NOT $5 THEN now() END, \
     CASE WHEN NOT $5 THEN now() + make_interval(mins => $4::bigint::integer) END RETURNING ",
    columns!()
);
/// Starts a waiting grant, once, inside the platform's present limit.
const APPROVE: &str = concat!(
    "UPDATE public.support_grants SET approved_by = $3, approved_email = $4, starts_at = now(), \
     ends_at = now() + make_interval(mins => minutes) WHERE tenant_id = $1 AND id = $2 AND starts_at IS NULL \
     AND ended_at IS NULL AND lapses_at > now() AND minutes <= $5::bigint RETURNING ",
    columns!()
);
/// Ends a grant that waits or runs, once.
const END: &str = concat!(
    "UPDATE public.support_grants SET ended_at = now(), ended_by = $3, ended_by_operator = $4 \
     WHERE tenant_id = $1 AND id = $2 AND ended_at IS NULL AND coalesce(ends_at, lapses_at) > now() RETURNING ",
    columns!()
);
const ONE: &str = concat!(
    "SELECT ",
    columns!(),
    " FROM public.support_grants WHERE tenant_id = $1 AND id = $2"
);
const LIST: &str = concat!(
    "SELECT ",
    columns!(),
    " FROM public.support_grants WHERE tenant_id = $1 ORDER BY requested_at DESC, id DESC LIMIT $2"
);
/// The grant an operator reads under: theirs, started, not over, not ended.
const LIVE: &str = "SELECT reason FROM public.support_grants WHERE tenant_id = $1 AND id = $2 AND requested_by = $3 \
     AND starts_at <= now() AND ends_at > now() AND ended_at IS NULL";

/// How many of a tenant's grants run, and how many wait for a second operator: the states of `columns!`, counted.
const COUNTS: &str = "SELECT count(*) FILTER (WHERE starts_at IS NOT NULL AND ends_at > now()), \
     count(*) FILTER (WHERE starts_at IS NULL AND lapses_at > now()) \
     FROM public.support_grants WHERE tenant_id = $1 AND ended_at IS NULL";

pub(super) fn static_sql() -> [&'static str; 7] {
    [REQUEST, APPROVE, END, ONE, LIST, LIVE, COUNTS]
}

/// A support grant, as the operators and the tenant's admins see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupportGrant {
    pub tenant: Uuid,
    pub id: Uuid,
    pub reason: String,
    pub minutes: i32,
    pub needs_second: bool,
    pub requested_by: Uuid,
    pub requested_email: String,
    pub requested_at: chrono::DateTime<Utc>,
    /// A request nobody approved by then is void.
    pub lapses_at: chrono::DateTime<Utc>,
    pub approved_by: Option<Uuid>,
    pub approved_email: Option<String>,
    pub starts_at: Option<chrono::DateTime<Utc>>,
    pub ends_at: Option<chrono::DateTime<Utc>>,
    pub ended_at: Option<chrono::DateTime<Utc>>,
    pub ended_by: Option<Uuid>,
    /// Ended by an operator, else by one of the tenant's admins.
    pub ended_by_operator: Option<bool>,
    /// `waiting`, `lapsed`, `live`, `over` or `revoked`.
    pub state: String,
}

fn grant(tenant: TenantId, r: &Row) -> Result<SupportGrant, KernelError> {
    Ok(SupportGrant {
        tenant: tenant.0,
        id: r.try_get(0).db()?,
        reason: r.try_get(1).db()?,
        minutes: r.try_get(2).db()?,
        needs_second: r.try_get(3).db()?,
        requested_by: r.try_get(4).db()?,
        requested_email: r.try_get(5).db()?,
        requested_at: r.try_get(6).db()?,
        lapses_at: r.try_get(7).db()?,
        approved_by: r.try_get(8).db()?,
        approved_email: r.try_get(9).db()?,
        starts_at: r.try_get(10).db()?,
        ends_at: r.try_get(11).db()?,
        ended_at: r.try_get(12).db()?,
        ended_by: r.try_get(13).db()?,
        ended_by_operator: r.try_get(14).db()?,
        state: r.try_get(15).db()?,
    })
}

fn built(sql: &'static str, tenant: TenantId, rest: Vec<Param>) -> Built {
    let mut params = vec![Param::Uuid(tenant.0)];
    params.extend(rest);
    Built {
        sql: sql.to_string(),
        params,
    }
}

/// The audit row's object: which grant it is about.
fn object(id: Uuid) -> String {
    format!("support_grant/{id}")
}

fn state(s: &str) -> serde_json::Value {
    serde_json::json!({ "state": s })
}

fn no(code: &'static str) -> KernelError {
    KernelError::Refused(refused(code))
}

/// A tenant nobody has, as the platform's own lists say it.
fn known(e: KernelError) -> KernelError {
    match e {
        KernelError::UnknownTenant => no("platform.unknown_tenant"),
        e => e,
    }
}

impl Session {
    /// Whether this session may ask for `action` at all: a support session reads and nothing else.
    pub(crate) fn within_support(&self, action: &str) -> bool {
        !self.support || READS.contains(&action)
    }
}

impl Kernel {
    fn support_role(&self) -> Result<Option<String>, KernelError> {
        let r = self.base_setting(ROLE.0)?;
        Ok(r.as_str().filter(|r| !r.is_empty()).map(str::to_string))
    }

    /// The pack's support role reads and nothing else (ADR 029): no write, no internal field, no admin right, and nobody
    /// is handed it as a membership. Checked when the kernel is built, so a pack that says otherwise does not start.
    pub(crate) fn check_support_role(&self) -> Result<(), KernelError> {
        let Some(role) = self.support_role()? else {
            return Ok(());
        };
        let bad = |what: String| Err(KernelError::Config(format!("{}: {role} {what}", ROLE.0)));
        for key in [crate::config::ADMIN_ROLES.0, crate::reach::ROLE_ORDER.0] {
            let l = self.base_setting(key)?;
            let listed = |l: &Vec<serde_json::Value>| l.iter().any(|r| r.as_str() == Some(&role));
            if l.as_array().is_some_and(listed) {
                return bad(format!("is in {key}"));
            }
        }
        let who = PrincipalInfo::single(role.as_str(), vec![Uuid::new_v4()], vec![Uuid::new_v4()]);
        let (tenant, actor) = (TenantId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
        let now = self.clock.now(tenant).timestamp();
        for t in self.catalog.tables() {
            let Some(map) = t.access.as_ref() else {
                continue;
            };
            for action in crate::access::ACTIONS {
                if READS.contains(&action) {
                    continue;
                }
                let r = self
                    .access
                    .residual(map, tenant, actor, &who, action, now)?;
                if r != crate::access::Residual::Never {
                    return bad(format!("may {action} {}", t.name));
                }
            }
        }
        let editors = [];
        if self
            .access
            .settings_allowed(tenant, actor, &who, &editors, "edit", now)
        {
            return bad("may edit the settings".into());
        }
        Ok(())
    }

    fn support_minutes(&self, key: ConfigKey) -> Result<i64, KernelError> {
        self.platform_setting(key)
            .ok()
            .and_then(|v| v.as_i64())
            .ok_or_else(|| KernelError::Config(format!("{} has no platform value", key.0)))
    }

    /// Asks for support access to `tenant`. A short one starts at once; a longer one waits for a second operator.
    pub async fn request_support(
        &self,
        by: &Operator,
        tenant: TenantId,
        minutes: i64,
        reason: &str,
    ) -> PortResult<SupportGrant> {
        by.require(access::REQUEST, access::GRANTS)?;
        let why = Why::typed(reason)?;
        if self.support_role()?.is_none() {
            return Err(no("platform.no_support_role").into());
        }
        self.refresh_platform_values(std::time::Duration::ZERO)
            .await?;
        let max = self.support_minutes(MAX_MINUTES)?;
        if minutes < 1 || minutes > max {
            let (code, bound, n) = if minutes < 1 {
                ("field.below_min", "min", 1)
            } else {
                ("field.above_max", "max", max)
            };
            let r = Reason::new(code).with("field", "minutes").with(bound, n);
            return Err(KernelError::Invalid(r).into());
        }
        let second = minutes > self.support_minutes(ALONE_MINUTES)?;
        self.router.refresh().await?;
        let tx = self.begin(tenant, true).await.map_err(known)?;
        let id = Uuid::now_v7();
        let args = vec![
            Param::Uuid(id),
            Param::Text(reason.trim().to_string()),
            Param::Int8(minutes),
            Param::Bool(second),
            Param::Uuid(by.id()),
            Param::Text(by.email().to_string()),
            Param::Int8(max),
        ];
        let rows = tx.query(&built(REQUEST, tenant, args)).await?;
        let g = grant(tenant, rows.first().ok_or_else(|| no("platform.no_grant"))?)?;
        let to = serde_json::json!({ "state": g.state, "minutes": minutes });
        let none = serde_json::Value::Null;
        tx.query(&operator_row(
            by,
            tenant,
            "support.request",
            &object(id),
            none,
            to,
            &why,
        ))
        .await?;
        tx.commit().await?;
        Ok(g)
    }

    /// Lets a waiting request start: a second operator's decision, never the requester's own.
    pub async fn countersign_support(
        &self,
        by: &Operator,
        tenant: TenantId,
        id: Uuid,
        reason: &str,
    ) -> PortResult<SupportGrant> {
        by.require(access::COUNTERSIGN, access::GRANTS)?;
        let why = Why::typed(reason)?;
        self.refresh_platform_values(std::time::Duration::ZERO)
            .await?;
        let max = self.support_minutes(MAX_MINUTES)?;
        let tx = self.begin(tenant, true).await.map_err(known)?;
        let r = async {
            let rows = tx.query(&built(ONE, tenant, vec![Param::Uuid(id)])).await?;
            let asked = grant(tenant, rows.first().ok_or_else(|| no("platform.no_grant"))?)?;
            if asked.requested_by == by.id() {
                return Err(no("platform.own_request"));
            }
            let args = vec![
                Param::Uuid(id),
                Param::Uuid(by.id()),
                Param::Text(by.email().to_string()),
                Param::Int8(max),
            ];
            let rows = tx.query(&built(APPROVE, tenant, args)).await?;
            let g = rows
                .first()
                .ok_or_else(|| no("platform.grant_not_waiting"))?;
            let g = grant(tenant, g)?;
            let (from, to) = (state(&asked.state), state(&g.state));
            tx.query(&operator_row(
                by,
                tenant,
                "support.countersign",
                &object(id),
                from,
                to,
                &why,
            ))
            .await?;
            Ok(g)
        }
        .await;
        match r {
            Ok(g) => {
                tx.commit().await?;
                Ok(g)
            }
            Err(e) => {
                let _ = tx.rollback().await;
                Err(e.into())
            }
        }
    }

    /// An operator ends a grant, or takes a waiting request back: theirs or another's, since ending only takes away.
    pub async fn end_support(
        &self,
        by: &Operator,
        tenant: TenantId,
        id: Uuid,
        reason: &str,
    ) -> PortResult<SupportGrant> {
        by.require(access::END, access::GRANTS)?;
        let why = Why::typed(reason)?;
        // A suspended tenant's grant is ended too.
        let tx = self.begin_as_operator(tenant, true).await.map_err(known)?;
        let args = vec![Param::Uuid(id), Param::Uuid(by.id()), Param::Bool(true)];
        let rows = tx.query(&built(END, tenant, args)).await?;
        let Some(r) = rows.first() else {
            let _ = tx.rollback().await;
            return Err(no("platform.no_grant").into());
        };
        let g = grant(tenant, r)?;
        let (from, to) = (serde_json::Value::Null, state(&g.state));
        tx.query(&operator_row(
            by,
            tenant,
            "support.end",
            &object(id),
            from,
            to,
            &why,
        ))
        .await?;
        tx.commit().await?;
        Ok(g)
    }

    /// Every tenant's grants, or one tenant's, newest first.
    pub async fn support_grants(
        &self,
        by: &Operator,
        tenant: Option<TenantId>,
    ) -> PortResult<Vec<SupportGrant>> {
        by.require(access::VIEW, access::GRANTS)?;
        self.router.refresh().await?;
        let every = self.router.every()?;
        let of = match tenant {
            None => every,
            Some(t) if every.contains(&t) => vec![t],
            Some(_) => return Err(no("platform.unknown_tenant").into()),
        };
        let max = i64::from(self.limits.list.max);
        let mut out = vec![];
        for t in of {
            let tx = self.begin_as_operator(t, false).await?;
            let rows = tx.query(&built(LIST, t, vec![Param::Int8(max)])).await?;
            tx.commit().await?;
            for r in &rows {
                out.push(grant(t, r)?);
            }
        }
        out.sort_by_key(|g| std::cmp::Reverse((g.requested_at, g.id)));
        out.truncate(self.limits.list.max as usize);
        Ok(out)
    }

    /// How many of a tenant's grants are live, and how many wait.
    pub(super) async fn support_counts(&self, tenant: TenantId) -> Result<(i64, i64), KernelError> {
        let tx = self.begin_as_operator(tenant, false).await?;
        let rows = tx.query(&built(COUNTS, tenant, vec![])).await?;
        tx.commit().await?;
        let none = || KernelError::Db("support grant counts".into());
        let r = rows.first().ok_or_else(none)?;
        Ok((r.try_get(0).db()?, r.try_get(1).db()?))
    }

    /// The grants of the caller's own tenant, for its tenant-wide admins.
    pub async fn tenant_support_grants(&self, ctx: &RequestCtx) -> PortResult<Vec<SupportGrant>> {
        let s = self.open(ctx, false).await?;
        let r = async {
            self.require_support_admin(&s, ctx, "view").await?;
            let max = i64::from(self.limits.list.max);
            let q = built(LIST, ctx.tenant, vec![Param::Int8(max)]);
            let rows = s.tx.query(&q).await?;
            rows.iter().map(|r| grant(ctx.tenant, r)).collect()
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// A tenant's admin ends a grant: from the next request on the operator reads nothing.
    pub async fn end_tenant_support(
        &self,
        ctx: &RequestCtx,
        id: Uuid,
        reason: Option<&str>,
    ) -> PortResult<SupportGrant> {
        // Ending must never wait for words: without a reason the server writes one, marked so.
        let why = match reason {
            Some(r) => Why::typed(r)?,
            None => Why::generated(&[&object(id)]),
        };
        let s = self.open(ctx, true).await?;
        let r = async {
            self.require_support_admin(&s, ctx, "edit").await?;
            let args = vec![
                Param::Uuid(id),
                Param::Uuid(ctx.actor.0),
                Param::Bool(false),
            ];
            let rows = s.tx.query(&built(END, ctx.tenant, args)).await?;
            let g = grant(ctx.tenant, rows.first().ok_or(KernelError::NotFound)?)?;
            let c = Change {
                action: "support.end",
                object: &object(id),
                from: None,
                to: Some(state(&g.state)),
                why: &why,
            };
            self.audit(&s, ctx, c).await?;
            Ok(g)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    async fn require_support_admin(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        action: &str,
    ) -> Result<(), KernelError> {
        if !self.settings_allowed(s, ctx, action)? {
            return Err(KernelError::Forbidden);
        }
        self.require_tenant_wide(s, ctx).await
    }

    /// A read session under the caller's live grant, after the request's audit row is committed. Also the door of
    /// `Kernel::support_diagnostics`.
    pub(crate) async fn support_session(
        &self,
        by: &Operator,
        tenant: TenantId,
        id: Uuid,
        route: &str,
    ) -> Result<(Session, RequestCtx), KernelError> {
        by.require(access::READ, access::GRANTS)?;
        let none = || no("platform.no_grant");
        let hidden = |e: KernelError| match e {
            KernelError::UnknownTenant => none(),
            e => e,
        };
        let role = self.support_role()?.ok_or_else(none)?;
        let live = built(LIVE, tenant, vec![Param::Uuid(id), Param::Uuid(by.id())]);
        let log = self.begin(tenant, true).await.map_err(hidden)?;
        let rows = log.query(&live).await?;
        let Some(r) = rows.first() else {
            let _ = log.rollback().await;
            return Err(none());
        };
        let why = Why::typed(&r.try_get::<_, String>(0).db()?)?;
        let to = serde_json::json!({ "grant": id });
        let from = serde_json::Value::Null;
        log.query(&operator_row(
            by,
            tenant,
            "support.read",
            route,
            from,
            to,
            &why,
        ))
        .await?;
        log.commit().await?;

        let tx = self.begin(tenant, false).await.map_err(hidden)?;
        // Asked again where the records are read: a grant ended in between opens nothing.
        if tx.query(&live).await?.is_empty() {
            let _ = tx.rollback().await;
            return Err(none());
        }
        let engine = self.engine(&tx, tenant).await?;
        let s = Session {
            tx,
            principal: PrincipalInfo::single(role, vec![], vec![]),
            engine,
            // Support reads no record that only listed roles read (`readers`), whatever the agency lists.
            reader_lists: Default::default(),
            depth: 0,
            owed: false,
            write: false,
            cascading: Default::default(),
            cascade_of: Default::default(),
            cascade_lists: Default::default(),
            following: Default::default(),
            handed: Default::default(),
            support: true,
            created: Default::default(),
            look: None,
            agency_rules: Default::default(),
        };
        Ok((s, RequestCtx::user(tenant, ActorId(by.id()))))
    }

    /// A list of `entity` under grant `id`. `route` is what the audit log names.
    pub async fn support_list(
        &self,
        by: &Operator,
        tenant: TenantId,
        id: Uuid,
        route: &str,
        entity: &str,
        b: Browse,
    ) -> PortResult<Page> {
        let (s, ctx) = self.support_session(by, tenant, id, route).await?;
        Ok(self.browse_on(Some(s), &ctx, entity, b).await?)
    }

    /// One record under grant `id`.
    pub async fn support_get(
        &self,
        by: &Operator,
        tenant: TenantId,
        id: Uuid,
        route: &str,
        entity: &str,
        record: RecordId,
    ) -> PortResult<Record> {
        let (s, ctx) = self.support_session(by, tenant, id, route).await?;
        let r = self.s_get(&s, &ctx, entity, record).await;
        Ok(self.finish(s, r).await?)
    }
}
