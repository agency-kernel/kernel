//! One request's transaction (`Session`), the write unit of work (`unit!`) and the access residual.
use std::sync::Arc;

use kernel_api::{Reason, RequestCtx, TenantId};

use crate::access::{AccessEngine, PrincipalInfo, Residual};
use crate::catalog::Table;
use crate::db::tx::TenantTx;
use crate::{Kernel, KernelError};

/// Extra runs of a unit of work Postgres aborted for a concurrent one, before `write.contended` (rule R2). A
/// kernel mechanism, not a business limit: one retry resolves a two-way cycle, since the winner has committed.
pub(crate) const CONTENDED_RETRIES: u32 = 1;

/// One write unit of work in its own transaction, committed (`keep`) or always rolled back (dry run). Lock
/// order (rule R2): each write locks its record `FOR UPDATE`, then the related records its guards and locks read
/// `FOR SHARE`, relation by relation in name order and rows in id order. Two commands guarded across entities in
/// both directions can still wait on each other; Postgres then aborts one (40P01), and since nothing of it stayed
/// the kernel runs it again on fresh rows, after the winner. A unit still contended after `CONTENDED_RETRIES` is
/// the declared, retryable 409 `write.contended`, never a 500. (A macro, not a closure: the port futures are
/// `Send`, which an `AsyncFn` bound cannot promise.)
macro_rules! unit {
    ($k:expr, $ctx:expr, $keep:expr, |$s:ident| $body:expr) => {{
        let mut retries = 0;
        loop {
            let session = $k.open($ctx, true).await?;
            let r = {
                let $s = &session;
                $body
            };
            let r = if $keep {
                $k.finish(session, r).await
            } else {
                session.tx.rollback().await.and(r)
            };
            match r {
                Err(KernelError::Contended(_)) if retries < CONTENDED_RETRIES => retries += 1,
                r => break r,
            }
        }
    }};
}
pub(crate) use unit;

/// One request's transaction with the principal and the policy set it is judged by.
pub(crate) struct Session {
    pub(crate) tx: TenantTx,
    pub(crate) principal: PrincipalInfo,
    pub(crate) engine: Arc<AccessEngine>,
    /// The agency's reader lists (`readers`), read once: a list missing here reads nothing.
    pub(crate) reader_lists: crate::readers::Lists,
    /// Automation chain depth of the writes in this session: 0 for requests, a job's depth + 1 inside a job run.
    pub(crate) depth: i64,
    /// A run of an `always_runs` flow: its commands pass with the record's module off.
    pub(crate) owed: bool,
    /// A read-write transaction (writes lock what they read; a read-only one, row flags of a list, may not).
    pub(crate) write: bool,
    /// Set while a write's cascades run: cascaded writes do not cascade again (`cascade.rs`).
    pub(crate) cascading: std::sync::atomic::AtomicBool,
    /// The command whose cascade is writing (`<entity>.<command>`), while it does: the cascaded writes' record
    /// events carry it (`event.cascade`), so an automation can tell them from writes made one by one.
    pub(crate) cascade_of: std::sync::Mutex<Option<String>>,
    /// The settings of `access.doers` the write now cascading was held to: what follows from it is not asked them again
    /// (`doers.rs`).
    pub(crate) cascade_lists: std::sync::Mutex<crate::doers::Led>,
    /// Set while a followed record's write moves its followers (`follows.rs`): their events are one level deeper.
    pub(crate) following: std::sync::atomic::AtomicBool,
    /// The choices (target table, id) of the record whose command is cascading, while a cascaded command runs: they
    /// were checked there, so a related record takes them whatever its own fields ask (`sources.rs`).
    pub(crate) handed: std::sync::Mutex<Vec<(&'static str, uuid::Uuid)>>,
    /// A platform operator's read under a support grant (ADR 029): every action but reading is `Never`.
    pub(crate) support: bool,
    /// The records this unit of work created (`create.beside`, kernel `doers`).
    pub(crate) created: std::sync::Mutex<std::collections::BTreeSet<uuid::Uuid>>,
    /// A look at what another member sees (kernel `assisted`): the tables it shows. Every other table and every action but
    /// reading is `Never`.
    pub(crate) look: Option<std::collections::BTreeSet<String>>,
    /// The agency's form rules, read once: one write never mixes two sets (ADR 033 decision 20).
    pub(crate) agency_rules: tokio::sync::OnceCell<crate::agency_rules::Rules>,
}

impl Session {
    /// What the write now cascading was held to (`doers.rs`); nothing outside a cascade.
    pub(crate) fn led(&self) -> crate::doers::Led {
        (self.cascade_lists.lock()).map_or_else(|_| Default::default(), |l| l.clone())
    }

    /// The chain depth of the jobs a write plans now.
    pub(crate) fn job_depth(&self) -> i64 {
        self.depth + i64::from(self.following.load(std::sync::atomic::Ordering::SeqCst))
    }
}

impl Kernel {
    pub(crate) fn exposed(&self, entity: &str) -> Result<&Table, KernelError> {
        match self.catalog.table(entity) {
            Some(t) if t.exposed => Ok(t),
            _ => Err(KernelError::Invalid(
                Reason::new("entity.unknown").with("entity", entity),
            )),
        }
    }

    pub(crate) fn internal(&self, name: &str) -> Result<&Table, KernelError> {
        self.catalog
            .table(name)
            .ok_or_else(|| KernelError::Config(format!("no table {name}")))
    }

    pub(crate) async fn begin(
        &self,
        tenant: TenantId,
        write: bool,
    ) -> Result<TenantTx, KernelError> {
        self.refresh_platform_values(self.router.ttl()).await?;
        // The cache only picks the pool; the database decides the schema and refuses writes during a move.
        let (pool, _) = self.router.route(tenant).await?;
        TenantTx::begin(pool, tenant, !write).await
    }

    pub(crate) async fn open(&self, ctx: &RequestCtx, write: bool) -> Result<Session, KernelError> {
        let tx = self.begin(ctx.tenant, write).await?;
        self.session_on(tx, ctx, write).await
    }

    /// A session for `ctx` on a transaction already open for its tenant.
    pub(crate) async fn session_on(
        &self,
        tx: TenantTx,
        ctx: &RequestCtx,
        write: bool,
    ) -> Result<Session, KernelError> {
        self.session_with(tx, ctx, write, false).await
    }

    /// A session on the pack's policy set, whatever the tenant published (ADR 004): what publishes the tenant's own
    /// policies never asks the tenant's live set, so a broken union cannot lock its own repair out.
    pub(crate) async fn open_on_pack(&self, ctx: &RequestCtx) -> Result<Session, KernelError> {
        let tx = self.begin(ctx.tenant, true).await?;
        self.session_with(tx, ctx, true, true).await
    }

    async fn session_with(
        &self,
        tx: TenantTx,
        ctx: &RequestCtx,
        write: bool,
        pack: bool,
    ) -> Result<Session, KernelError> {
        let who = async {
            let mut p = self.principal(&tx, ctx).await?;
            self.check_acting_for(&tx, ctx, &p).await?;
            let e = match pack {
                true => self.access.clone(),
                false => self.engine(&tx, ctx.tenant).await?,
            };
            let l = self.reader_lists(&tx, ctx.tenant).await?;
            p.reads = crate::readers::read_scopes(&l);
            p.hides = crate::readers::hidden(&l);
            Ok::<_, KernelError>((p, e, l))
        }
        .await;
        match who {
            Ok((principal, engine, reader_lists)) => Ok(Session {
                tx,
                principal,
                engine,
                reader_lists,
                depth: 0,
                owed: false,
                write,
                cascading: Default::default(),
                cascade_of: Default::default(),
                cascade_lists: Default::default(),
                following: Default::default(),
                handed: Default::default(),
                support: false,
                created: Default::default(),
                look: None,
                agency_rules: Default::default(),
            }),
            Err(e) => {
                let _ = tx.rollback().await;
                Err(e)
            }
        }
    }

    /// Commits on success, rolls back on failure.
    pub(crate) async fn finish<T>(
        &self,
        s: Session,
        r: Result<T, KernelError>,
    ) -> Result<T, KernelError> {
        match r {
            Ok(v) => {
                s.tx.commit().await?;
                Ok(v)
            }
            Err(e) => {
                let _ = s.tx.rollback().await;
                Err(e)
            }
        }
    }

    pub(crate) fn residual(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        action: &str,
    ) -> Result<Residual, KernelError> {
        // A role that edits by listed acts alone (`access.doers.only`) edits nothing here, where none is named.
        let roles = self.counted_roles(s, ctx, t, action, None);
        let own = self.residual_as(s, ctx, t, roles.as_deref(), action)?;
        self.as_reader(s, ctx, t, own)
    }

    /// [`Kernel::residual`], and (`listed`) the same for the caller holding only those of their roles that it names: a
    /// role's reach is its own, so what an unlisted role reaches is left out with it. Both must allow a row: a policy
    /// that forbids something to an unlisted role of the caller's still forbids it. And no further than the pack itself
    /// lets a role read: who an agency adds through `people.read_scopes` does not bring what only listed roles read.
    pub(crate) fn residual_as(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        listed: Option<&[String]>,
        action: &str,
    ) -> Result<Residual, KernelError> {
        self.residual_held(s, ctx, t, listed, true, action)
    }

    /// [`Kernel::residual_as`], where `by_pack` says whether the listed roles read no further than the pack itself lets
    /// them. `false`: as far as the agency lets them, for what follows the reading of the record itself (`history`).
    pub(crate) fn residual_held(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        listed: Option<&[String]>,
        by_pack: bool,
        action: &str,
    ) -> Result<Residual, KernelError> {
        let map = t.access.as_ref().ok_or(KernelError::Forbidden)?;
        if !s.within_support(action) || !s.within_look(t.name, action) {
            return Ok(Residual::Never);
        }
        // A cascade that runs as a declared principal writes in the caller's session under that principal's context
        // (`cascade.rs`): it is judged by the principal's role and never by the caller's.
        let handed = self.handed_over(ctx)?;
        let held = handed.as_ref().unwrap_or(&s.principal);
        let ask = |p: &crate::access::PrincipalInfo| {
            let by = |e: &AccessEngine| {
                e.residual(
                    map,
                    ctx.tenant,
                    ctx.actor,
                    p,
                    action,
                    self.clock.now(ctx.tenant).timestamp(),
                )
            };
            let r = by(&s.engine)?;
            // The tenant's own set can narrow what support reads, never widen it: the pack's must allow the row too.
            if s.support {
                return Ok(r.and(by(&self.access)?));
            }
            Ok::<_, KernelError>(r)
        };
        let whole = ask(held)?;
        let Some(l) = listed else {
            return Ok(whole);
        };
        let mut p = held.clone();
        p.roles.retain(|r| l.contains(r));
        if by_pack {
            let pack = self.pack_read_scopes()?;
            for (role, scopes) in &mut p.reads {
                scopes.retain(|x| pack.get(role).is_some_and(|own| own.contains(x)));
            }
        }
        if p == *held {
            return Ok(whole);
        }
        let kept = ask(&p)?;
        Ok(crate::access::both(whole, kept))
    }
}
