//! The first transaction of an erase (ADR 048 point 7): once the wait is over, the person's access closes at once, or
//! nothing changes and the request says why.
//!
//! Every refusal of point 9 is asked again here, on what the transaction holds, so a pair opened during the wait is seen.
//! What the queue then empties is found by ids that stay; what is found by a login goes here, before the link to it.
use chrono::{DateTime, Utc};
use kernel_api::{ActorId, Reason, Record, RequestCtx, TenantId, Value};
use uuid::Uuid;

use super::request::{Erasure, columns, no, one};
use super::{Holder, Person, held, page, rows};
use crate::catalog::{PersonStatusDecl, Table, ToCome};
use crate::db::{self, Param, tx::TenantTx};
use crate::error::DbResult;
use crate::identity::codes::digest;
use crate::identity::ends::{ADMIN_END_LOCK, END_MEMBERSHIP};
use crate::principal::{DELEGATIONS, MEMBERSHIPS, live};
use crate::query::{Binder, Built};
use crate::session::{CONTENDED_RETRIES, Session, unit};
use crate::{Kernel, KernelError, text_of};

/// The trail action of every row this closes.
pub(super) const ERASE: &str = "erase";

const START: &str = concat!(
    "UPDATE erasures SET started_at = $3, next_at = NULL, refused = NULL, refused_at = NULL \
     WHERE tenant_id = $1 AND person_id = $2 AND ended_at IS NULL \
     AND held_at IS NULL AND started_at IS NULL AND due_at <= $3 RETURNING ",
    columns!()
);
const NOT_YET: &str = "UPDATE erasures SET refused = $3, refused_at = $4 WHERE tenant_id = $1 AND person_id = $2 \
     AND ended_at IS NULL AND started_at IS NULL RETURNING id";
const MINE: &str = concat!(
    "SELECT m.id, m.role FROM memberships m WHERE m.tenant_id = $1 AND m.actor_id = ANY($2) AND ",
    live!("m", "$3"),
    " ORDER BY m.id FOR UPDATE"
);
/// The people a person is the guardian of, each once.
const CHILDREN: &str = concat!(
    "SELECT DISTINCT c.id::uuid FROM memberships m, jsonb_array_elements_text(m.children) AS c(id) \
     WHERE m.tenant_id = $1 AND m.actor_id = ANY($2) AND ",
    live!("m", "$3")
);
const ROLES: &str = concat!(
    "SELECT m.actor_id, m.role FROM memberships m WHERE m.tenant_id = $1 AND m.actor_id = $2 AND ",
    live!("m", "$3")
);
/// Guardians for good: one whose role has an end is about to leave too.
const GUARDIANS: &str = "SELECT m.actor_id, m.role FROM memberships m \
     WHERE m.tenant_id = $1 AND m.children ? $2::uuid::text AND m.actor_id <> ALL($3) AND m.ends_at IS NULL";
const NO_CHILD: &str = "UPDATE memberships SET children = children - $2::text[], version = version + 1, updated_at = $3 \
     WHERE tenant_id = $1 AND children ?| $2::text[] RETURNING id";
const DELEGATIONS_END: &str = "UPDATE delegations SET until = $3, version = version + 1, updated_at = $3 \
     WHERE tenant_id = $1 AND (actor_id = ANY($2) OR subject_id = ANY($2)) AND (until IS NULL OR until > $3) RETURNING id";
const LINKED: &str =
    "SELECT account_id FROM account_links WHERE tenant_id = $1 AND actor_id = ANY($2)";
/// Platform data: in the tenant's own transaction where that is the shared database, else over there.
const LOGIN_IN_TX: &str = "SELECT issuer, subject FROM public.accounts WHERE id = $1";
const LOGIN: &str = "SELECT issuer, subject FROM accounts WHERE id = $1";
const UNLINK: &str =
    "DELETE FROM account_links WHERE tenant_id = $1 AND actor_id = ANY($2) RETURNING id";
const CODES: &str =
    "DELETE FROM signup_codes WHERE tenant_id = $1 AND account = ANY($2) RETURNING id";
const POPUPS: &str = "SELECT draft, live FROM popups WHERE tenant_id = $1 FOR UPDATE";
const POPUPS_PUT: &str = "UPDATE popups SET draft = $2::jsonb, live = $3::jsonb, version = version + 1 \
     WHERE tenant_id = $1 RETURNING id";

/// Another request or stop on any id of the person, or put when one of these was still another's: the one just started
/// is not held.
const HELD_ELSEWHERE: &str = concat!(
    "SELECT ",
    columns!(),
    " FROM erasures WHERE tenant_id = $1 AND (person_id = ANY($2) OR known_as ?| $2::uuid[]::text[]) \
     AND ended_at IS NULL AND held_at IS NOT NULL LIMIT 1"
);

/// The request of a record that was linked to an account since: it is of the person now.
const IS_NOW: &str = concat!(
    "UPDATE erasures SET person_id = $3 WHERE tenant_id = $1 AND person_id = $2 AND ended_at IS NULL RETURNING ",
    columns!()
);

pub(super) const SQL: [&str; 17] = [
    START,
    NOT_YET,
    MINE,
    CHILDREN,
    ROLES,
    GUARDIANS,
    NO_CHILD,
    DELEGATIONS_END,
    LINKED,
    LOGIN_IN_TX,
    LOGIN,
    UNLINK,
    CODES,
    POPUPS,
    POPUPS_PUT,
    HELD_ELSEWHERE,
    IS_NOW,
];

/// The record of a person, as it stands and as the erase leaves it.
pub(super) struct Closing<'a> {
    pub(super) t: &'a Table,
    pub(super) ps: &'a PersonStatusDecl,
    pub(super) id: Uuid,
    pub(super) before: Record,
}

impl Closing<'_> {
    fn actor(&self) -> Option<Uuid> {
        match self.before.get(self.ps.by) {
            Some(Value::Uuid(id)) => Some(*id),
            _ => None,
        }
    }
}

/// What is still to come for a person, one row of it.
pub(crate) fn ahead(c: &ToCome, tenant: TenantId, ids: &[Uuid], now: DateTime<Utc>) -> Built {
    let mut b = Binder::new(tenant);
    let ids = b.bind(Param::UuidArray(ids.to_vec()));
    let due = (c.starts).map(|at| format!(" AND c.{at} > {}", b.bind(Param::Time(now))));
    let due = due.unwrap_or_default();
    let mut on = |of: &str, by: &[(&'static str, String)]| -> String {
        let each = by
            .iter()
            .map(|(f, v)| format!(" AND {of}.{f} = {}", b.bind(Param::Text(v.clone()))));
        each.collect()
    };
    let states = on("c", &c.states);
    let mut held: Vec<String> = c.by.iter().map(|f| format!("c.{f} = ANY({ids})")).collect();
    if let Some(j) = &c.joined {
        let states = on("j", &j.states);
        held.push(format!(
            "EXISTS (SELECT 1 FROM {} j WHERE j.tenant_id = {} AND j.{} = c.id AND j.{} = ANY({ids}){states})",
            j.table,
            Binder::TENANT,
            j.of,
            j.by
        ));
    }
    let sql = format!(
        "SELECT 1 FROM {} c WHERE c.tenant_id = {}{due}{states} AND ({}) LIMIT 1",
        c.table,
        Binder::TENANT,
        held.join(" OR ")
    );
    b.finish(sql)
}

/// Puts `value` in the state field of the rows of `t` where one of `by` is one of `ids`, unless it is there.
fn close(
    t: &Table,
    tenant: TenantId,
    by: &[&str],
    ids: &[Uuid],
    (field, value): (&str, &str),
    now: DateTime<Utc>,
) -> Built {
    let mut b = Binder::new(tenant);
    let ids = b.bind(Param::UuidArray(ids.to_vec()));
    let to = b.bind(Param::Text(value.to_string()));
    let mut set = format!("{field} = {to}");
    if t.column("version").is_some() {
        set.push_str(", version = version + 1");
    }
    if t.column("updated_at").is_some() {
        set.push_str(&format!(", updated_at = {}", b.bind(Param::Time(now))));
    }
    let by: Vec<String> = by.iter().map(|f| format!("{f} = ANY({ids})")).collect();
    let sql = format!(
        "UPDATE {} SET {set} WHERE tenant_id = {} AND ({}) AND {field} IS DISTINCT FROM {to} RETURNING id",
        t.name,
        Binder::TENANT,
        by.join(" OR ")
    );
    b.finish(sql)
}

async fn read(
    s: &Session,
    sql: &str,
    tenant: TenantId,
    rest: Vec<Param>,
) -> Result<Vec<tokio_postgres::Row>, KernelError> {
    let mut params = vec![Param::Uuid(tenant.0)];
    params.extend(rest);
    let sql = sql.to_string();
    s.tx.query(&Built { sql, params }).await
}

impl Kernel {
    /// Starts the erase of `person` when it is due and nobody holds it (`None`: not so). Refused: nothing changed, but the request says why, and it is asked
    /// again later.
    pub(crate) async fn erase_start(
        &self,
        ctx: &RequestCtx,
        person: Uuid,
    ) -> Result<Option<Erasure>, KernelError> {
        let mut retries = 0;
        let r = loop {
            match self.erase_start_once(ctx, person).await {
                Err(KernelError::Contended(_)) if retries < CONTENDED_RETRIES => retries += 1,
                r => break r,
            }
        };
        if let Err(KernelError::Refused(why) | KernelError::Invalid(why)) = &r {
            let now = self.clock.now(ctx.tenant);
            unit!(self, ctx, true, |s| not_yet(s, ctx, person, why, now).await)?;
        }
        r
    }

    /// One transaction, all or nothing: the request is taken, whoever asked is judged again, everything closes.
    async fn erase_start_once(
        &self,
        ctx: &RequestCtx,
        person: Uuid,
    ) -> Result<Option<Erasure>, KernelError> {
        let s = self.open(ctx, true).await?;
        let (ids, started) = match self.erase_take(&s, ctx, person).await {
            Ok(Some(taken)) => taken,
            r => return self.finish(s, r.map(|_| None)).await,
        };
        let s = self.asked_rightly(s, ctx, &started, &ids).await?;
        let r = self.erase_close(&s, ctx, started, &ids).await;
        self.finish(s, r.map(Some)).await
    }

    /// Whoever asked may still erase all there is of the person: in the wait they may have a role elsewhere, or a record
    /// that moved. Asked under the locks of the start, in its transaction. What someone asked for themself is all
    /// of them, also in a row that is under their record from before it was linked.
    async fn asked_rightly(
        &self,
        s: Session,
        ctx: &RequestCtx,
        started: &Erasure,
        ids: &[Uuid],
    ) -> Result<Session, KernelError> {
        let by = match started.asked {
            Some((by, _)) if !ids.contains(&by) => by,
            _ => return Ok(s),
        };
        let beyond = |e| match e {
            KernelError::Forbidden | KernelError::Refused(_) => no("erase.asked_beyond"),
            e => e,
        };
        let asker = RequestCtx::user(ctx.tenant, ActorId(by));
        let s = self.session_on(s.tx, &asker, true).await.map_err(beyond)?;
        if let Err(e) = self.may_erase_all(&s, &asker, ids).await {
            return self.finish(s, Err(beyond(e))).await;
        }
        self.session_on(s.tx, ctx, true).await
    }

    /// The request, taken for the start under the locks of everything the person goes by, and those ids.
    async fn erase_take(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        person: Uuid,
    ) -> Result<Option<(Vec<Uuid>, Erasure)>, KernelError> {
        let now = self.clock.now(ctx.tenant);
        // Whoever writes about the person holds the same lock until they commit (`erase/gone.rs`): what they wrote is
        // read below, or they come after and are refused.
        let ids = self.everyone_they_are(s, ctx.tenant, person).await?;
        super::gone::lock_alone(s, ctx.tenant, &ids).await?;
        if self.everyone_they_are(s, ctx.tenant, person).await? != ids {
            return Err(KernelError::Contended(
                "a record was linked meanwhile".into(),
            ));
        }
        // The row is held until the end: whoever calls the request off comes before this, or too late.
        let due = vec![Param::Uuid(person), Param::Time(now)];
        let Some(started) = one(s, START, ctx.tenant, due).await? else {
            return Ok(None);
        };
        // A record of theirs that leads elsewhere since, or nowhere, would stay whole while the request reads as done. It
        // is not taken along: it may be somebody else's by now.
        if started.known_as.iter().any(|id| !ids.contains(id)) {
            return Err(no("erase.record_moved"));
        }
        // A stop put on a record of theirs, whoever it was linked to then, is a stop on them.
        if self.erase_stop(s, ctx.tenant, &ids).await?.is_some() {
            return Err(no("erase.asked_twice"));
        }
        Ok(Some((ids, started)))
    }

    /// A stop on any of `ids`, in whichever row.
    pub(super) async fn erase_stop(
        &self,
        s: &Session,
        tenant: TenantId,
        ids: &[Uuid],
    ) -> Result<Option<Erasure>, KernelError> {
        let any = vec![Param::UuidArray(ids.to_vec())];
        one(s, HELD_ELSEWHERE, tenant, any).await
    }

    async fn erase_close(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        mut started: Erasure,
        ids: &[Uuid],
    ) -> Result<Erasure, KernelError> {
        let now = self.clock.now(ctx.tenant);
        let person = started.whom.person;
        let records = self.closing_records(s, ctx, ids).await?;
        if let Some(actor) = records.iter().find_map(Closing::actor)
            && actor != person
        {
            if self.erase_open(s, ctx.tenant, actor).await?.is_some() {
                return Err(no("erase.asked_twice"));
            }
            let is_now = vec![Param::Uuid(person), Param::Uuid(actor)];
            let moved = one(s, IS_NOW, ctx.tenant, is_now).await?;
            started = moved.ok_or(KernelError::NotFound)?;
        }
        self.close_everything(s, ctx, person, ids, &records, now)
            .await?;
        Ok(started)
    }

    /// Closes the person as an erase does, for a caller who undoes it: what refuses it is refused.
    pub(super) async fn erase_try(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        person: Uuid,
    ) -> Result<(), KernelError> {
        let ids = self.everyone_they_are(s, ctx.tenant, person).await?;
        super::gone::lock_alone(s, ctx.tenant, &ids).await?;
        let records = self.closing_records(s, ctx, &ids).await?;
        let now = self.clock.now(ctx.tenant);
        self.close_everything(s, ctx, person, &ids, &records, now)
            .await
    }

    /// Every refusal, then all that closes at once.
    async fn close_everything(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        person: Uuid,
        ids: &[Uuid],
        records: &[Closing<'_>],
        now: DateTime<Utc>,
    ) -> Result<(), KernelError> {
        let them = || Param::UuidArray(ids.to_vec());
        let at = || Param::Time(now);
        // The memberships before the lock, as the end of one takes them.
        let mine = read(s, MINE, ctx.tenant, vec![them(), at()]).await?;
        read(s, ADMIN_END_LOCK, ctx.tenant, vec![]).await?;
        self.check_nothing_open(s, ctx, person, ids, records)
            .await?;
        self.check_children_kept(s, ctx.tenant, ids, now).await?;
        self.end_all(s, ctx, &mine, now).await?;
        let words = Param::TextArray(ids.iter().map(Uuid::to_string).collect());
        let left = read(s, NO_CHILD, ctx.tenant, vec![words, at()]).await?;
        self.told(s, ctx, MEMBERSHIPS, &left).await?;
        let ended = read(s, DELEGATIONS_END, ctx.tenant, vec![them(), at()]).await?;
        self.told(s, ctx, DELEGATIONS, &ended).await?;
        self.leave_popups(s, ctx, ids).await?;
        self.forget_login(s, ctx, ids, records).await?;
        for r in records {
            let to = (r.ps.field, r.ps.erase_to.as_str());
            let by = [r.t.id_column];
            s.tx.query(&close(r.t, ctx.tenant, &by, &[r.id], to, now))
                .await?;
            let from = text_of(&r.before, r.ps.field);
            let to = Some(r.ps.erase_to.clone());
            self.trail(&s.tx, ctx, r.t, r.id, ERASE, from, to, None)
                .await?;
        }
        for t in self.catalog.tables() {
            for w in &t.erase {
                let Some((field, to)) = &w.to else { continue };
                let by = w.by.iter().filter_map(|h| match h {
                    Holder::Field(f) => Some(*f),
                    _ => None,
                });
                let by: Vec<&str> = by.collect();
                let q = close(t, ctx.tenant, &by, ids, (field, to), now);
                let shut = s.tx.query(&q).await?;
                self.told(s, ctx, t.name, &shut).await?;
            }
        }
        Ok(())
    }

    /// The trail of the rows an erase closed, by the ids it answered.
    async fn told(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        table: &str,
        rows: &[tokio_postgres::Row],
    ) -> Result<(), KernelError> {
        let t = self.catalog.table(table);
        let t = t.ok_or_else(|| KernelError::Config(format!("{table}: no such table")))?;
        for r in rows {
            let id: Uuid = r.try_get(0).db()?;
            self.trail(&s.tx, ctx, t, id, ERASE, None, None, None)
                .await?;
        }
        Ok(())
    }

    /// The id a request names and every other the same person goes by, sorted: their records and the actor these name.
    pub(super) async fn everyone_they_are(
        &self,
        s: &Session,
        tenant: TenantId,
        person: Uuid,
    ) -> Result<Vec<Uuid>, KernelError> {
        let mut all = std::collections::BTreeSet::from([person]);
        loop {
            let known = all.len();
            for t in self.catalog.tables() {
                let Some(ps) = &t.person_status else { continue };
                let sql = format!(
                    "SELECT {0}, {1} FROM {2} WHERE tenant_id = $1 AND ({0} = ANY($2) OR {1} = ANY($2))",
                    t.id_column, ps.by, t.name
                );
                let ids = Param::UuidArray(all.iter().copied().collect());
                for r in read(s, &sql, tenant, vec![ids]).await? {
                    all.insert(r.try_get(0).db()?);
                    all.extend(r.try_get::<_, Option<Uuid>>(1).db()?);
                }
            }
            if all.len() == known {
                return Ok(all.into_iter().collect());
            }
        }
    }

    /// The refusals of the pack: its rules for setting the status, asked of each record, and of the person alone where
    /// they have none; then what is still to come.
    async fn check_nothing_open(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        person: Uuid,
        ids: &[Uuid],
        records: &[Closing<'_>],
    ) -> Result<(), KernelError> {
        for t in self.catalog.tables() {
            let Some(ps) = &t.person_status else { continue };
            let mut asked = false;
            for r in records.iter().filter(|r| r.t.name == t.name) {
                self.check_erase(s, ctx, t, ps, &r.before).await?;
                asked = true;
            }
            if !asked {
                let alone = [t.id_column, ps.by].map(|f| (f.to_string(), Value::Uuid(person)));
                self.check_erase(s, ctx, t, ps, &Record::from(alone))
                    .await?;
            }
            if let Some(c) = &ps.to_come
                && !(s
                    .tx
                    .query(&ahead(c, ctx.tenant, ids, self.clock.now(ctx.tenant))))
                .await?
                .is_empty()
            {
                return Err(no(c.refused));
            }
        }
        Ok(())
    }

    /// Every record of the person, locked.
    pub(super) async fn closing_records(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        ids: &[Uuid],
    ) -> Result<Vec<Closing<'_>>, KernelError> {
        let who = Person {
            ids: ids.to_vec(),
            login: None,
        };
        let max = i64::from(self.limits.list.max);
        let mut out = vec![];
        for t in self.catalog.tables() {
            let Some(ps) = &t.person_status else { continue };
            for w in &t.erase {
                let own = |h: &Holder| matches!(h, Holder::Field(f) if *f == t.id_column);
                if !w.by.iter().any(own) {
                    continue;
                }
                let found = s.tx.query(&page(t, w, ctx.tenant, &who, None, max)).await?;
                self.all_found(t, found.len())?;
                for r in &found {
                    let id: Uuid = r.try_get(0).db()?;
                    let all = crate::access::Residual::Always;
                    let q = crate::query::select_by_id_for_update(t, ctx.tenant, id, &all)?;
                    let row = s.tx.query(&q).await?;
                    let row = row.first().ok_or(KernelError::NotFound)?;
                    let before = db::decode(t, row)?;
                    out.push(Closing { t, ps, id, before });
                }
            }
        }
        Ok(out)
    }

    /// One transaction takes all of a person's rows here: a page that is full may not be all.
    fn all_found(&self, t: &Table, found: usize) -> Result<(), KernelError> {
        if found < self.limits.list.max as usize {
            return Ok(());
        }
        let what = format!("{}: too many rows of one person to erase", t.name);
        Err(KernelError::Config(what))
    }

    /// A child who is still here keeps a guardian who is.
    async fn check_children_kept(
        &self,
        s: &Session,
        tenant: TenantId,
        ids: &[Uuid],
        now: DateTime<Utc>,
    ) -> Result<(), KernelError> {
        let mine = vec![Param::UuidArray(ids.to_vec()), Param::Time(now)];
        for c in read(s, CHILDREN, tenant, mine).await? {
            let child: Uuid = c.try_get(0).db()?;
            let of = vec![Param::Uuid(child), Param::Time(now)];
            let roles = read(s, ROLES, tenant, of).await?;
            if !self.has_open_record(s, tenant, child).await?
                && !self.someone_open(&s.tx, tenant, roles).await?
            {
                continue;
            }
            let others = vec![Param::Uuid(child), Param::UuidArray(ids.to_vec())];
            let others = read(s, GUARDIANS, tenant, others).await?;
            if !self.someone_open(&s.tx, tenant, others).await? {
                return Err(no("erase.only_guardian"));
            }
        }
        Ok(())
    }

    /// Whether a record of this person is open: a child may have one and no role yet.
    async fn has_open_record(
        &self,
        s: &Session,
        tenant: TenantId,
        who: Uuid,
    ) -> Result<bool, KernelError> {
        for t in self.catalog.tables() {
            let Some(ps) = &t.person_status else { continue };
            let sql = format!(
                "SELECT 1 FROM {} WHERE tenant_id = $1 AND {} = $2 AND {} <> ALL($3) LIMIT 1",
                t.name, ps.by, ps.field
            );
            let of = vec![Param::Uuid(who), Param::TextArray(ps.closed.clone())];
            if !read(s, &sql, tenant, of).await?.is_empty() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether one of these people (actor, role) still has the role: their record is not closed.
    async fn someone_open(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        rows: Vec<tokio_postgres::Row>,
    ) -> Result<bool, KernelError> {
        for r in &rows {
            let (who, role): (Uuid, String) = (r.try_get(0).db()?, r.try_get(1).db()?);
            if !self.closed_roles(tx, tenant, who).await?.contains(&role) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Ends every membership, and refuses when that leaves the agency without an administrator.
    async fn end_all(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        mine: &[tokio_postgres::Row],
        now: DateTime<Utc>,
    ) -> Result<(), KernelError> {
        let t = self.internal(MEMBERSHIPS)?;
        let mut admin = false;
        for m in mine {
            let id: Uuid = m.try_get(0).db()?;
            let q = crate::query::select_by_id_for_update(
                t,
                ctx.tenant,
                id,
                &crate::access::Residual::Always,
            )?;
            let row = s.tx.query(&q).await?;
            let row = db::decode(t, row.first().ok_or(KernelError::NotFound)?)?;
            admin |= self.tenant_wide_admin(&s.tx, ctx.tenant, &row).await?;
            let end = vec![Param::Uuid(id), Param::Time(now)];
            read(s, END_MEMBERSHIP, ctx.tenant, end).await?;
            self.trail(&s.tx, ctx, t, id, "end", None, None, None)
                .await?;
        }
        // All of theirs have ended, so whoever is found is somebody else.
        if admin && !self.another_admin(s, ctx.tenant, Uuid::nil()).await? {
            return Err(crate::identity::refusal("membership.last_admin"));
        }
        Ok(())
    }

    /// What only the login finds, then the link to it.
    async fn forget_login(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        ids: &[Uuid],
        records: &[Closing<'_>],
    ) -> Result<(), KernelError> {
        let me = || Param::UuidArray(ids.to_vec());
        let login = match read(s, LINKED, ctx.tenant, vec![me()]).await?.first() {
            Some(r) => Some(self.login_of(s, ctx.tenant, r.try_get(0).db()?).await?),
            None => None,
        };
        // Codes are kept under the login, or under the record whose address they prove.
        let mut kept: Vec<String> = records
            .iter()
            .map(|r| crate::contact_codes::account(r.t.name, r.id))
            .collect();
        kept.extend(login.iter().map(|(i, l)| digest(&[i, l])));
        read(s, CODES, ctx.tenant, vec![Param::TextArray(kept)]).await?;
        let who = Person { ids: vec![], login };
        let n = i64::from(self.limits.list.max);
        for t in self.catalog.tables().filter(|_| who.login.is_some()) {
            for w in &t.erase {
                if !w.by.iter().any(|h| matches!(h, Holder::Login(..))) {
                    continue;
                }
                let found = s.tx.query(&page(t, w, ctx.tenant, &who, None, n)).await?;
                self.all_found(t, found.len())?;
                let rows: Vec<Uuid> = found.iter().map(|r| r.get(0)).collect();
                if held(s, super::BUSY_MESSAGES, ctx.tenant, &rows).await? {
                    return Err(KernelError::Contended("a message is on its way".into()));
                }
                self.attached(s, ctx.tenant, t, w, &rows).await?;
                self.erase_records(s, ctx, t, w, &rows).await?;
            }
        }
        read(s, UNLINK, ctx.tenant, vec![me()]).await?;
        Ok(())
    }

    /// A link whose account is nowhere stops the erase: once it is gone, nothing leads to what the login holds.
    async fn login_of(
        &self,
        s: &Session,
        tenant: TenantId,
        account: Uuid,
    ) -> Result<(String, String), KernelError> {
        let rows = if self.router.in_shared_db(tenant)? {
            s.tx.query_platform(LOGIN_IN_TX, &[&account]).await?
        } else {
            // Another pool than this transaction's, and nobody there waits for it.
            let c = self.router.shared().get().await;
            let c = c.map_err(|e| KernelError::Db(format!("pool: {e}")))?;
            c.query(LOGIN, &[&account]).await.db()?
        };
        let r = rows.first();
        let r = r.ok_or_else(|| KernelError::Db("a login whose account is not stored".into()))?;
        Ok((r.try_get(0).db()?, r.try_get(1).db()?))
    }

    async fn leave_popups(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        ids: &[Uuid],
    ) -> Result<(), KernelError> {
        for r in read(s, POPUPS, ctx.tenant, vec![]).await? {
            let mut draft: serde_json::Value = r.try_get(0).db()?;
            let mut live: serde_json::Value = r.try_get(1).db()?;
            if unnamed(&mut draft, ids) | unnamed(&mut live, ids) {
                let docs = vec![Param::Json(draft), Param::Json(live)];
                let put = read(s, POPUPS_PUT, ctx.tenant, docs).await?;
                self.told(s, ctx, "popups", &put).await?;
            }
        }
        Ok(())
    }
}

/// Takes `ids` out of the people each popup of `doc` names. One that names nobody is for everyone: the last id stays,
/// and names nobody.
fn unnamed(doc: &mut serde_json::Value, ids: &[Uuid]) -> bool {
    let them = |p: &serde_json::Value| ids.iter().any(|id| *p == serde_json::json!(id));
    let popups = doc.get_mut("popups").and_then(|p| p.as_array_mut());
    let mut found = false;
    for p in popups.into_iter().flatten() {
        let Some(people) = p.get_mut("people").and_then(|p| p.as_array_mut()) else {
            continue;
        };
        if people.iter().any(them) && !people.iter().all(them) {
            people.retain(|p| !them(p));
            found = true;
        }
    }
    found
}

async fn not_yet(
    s: &Session,
    ctx: &RequestCtx,
    person: Uuid,
    why: &Reason,
    now: DateTime<Utc>,
) -> Result<usize, KernelError> {
    let params = vec![
        Param::Uuid(ctx.tenant.0),
        Param::Uuid(person),
        Param::Text(why.code.to_string()),
        Param::Time(now),
    ];
    rows(s, NOT_YET, params).await
}
