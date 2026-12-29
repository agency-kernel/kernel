//! Who reads a record about a person (blueprint `access.readers`): the agency lists the roles, per delivery mode of
//! the person. Nothing here names an entity, a mode or a role.
//!
//! - **One door.** The condition is part of [`Kernel::residual`], which every read, filter, count, lookup, history,
//!   export and write goes through: a path that asks what the caller may do gets the narrowed answer.
//! - **Policies are the ceiling, twice.** The record's own policies hold, and each listed role must read the person on
//!   its own (`view`, or as a guardian of the person): a setting opens no person and lends no reach.
//! - **Live.** The person's modes, site and guardians are read where they are, never copied: a change counts at once.
//! - **No way in by a change.** Whoever does not read a person's records reads none of them after changing that person
//!   ([`Kernel::check_still_unread`]): the write is refused, whether there is a record to read or not.
//! - **Closed by default.** A list that was not read is empty, and an empty list reads nothing.
use std::collections::BTreeMap;

use kernel_api::{ConfigKey, Record, RecordId, RequestCtx, TenantId, Uuid, Value};

use crate::access::{Residual, both, either, has_option, lacks_option, of_parent};
use crate::catalog::{Readers, Table};
use crate::db::Param;
use crate::{Kernel, KernelError, Session, query};

/// The lists read when a session opens: each key of a blueprint's `access.readers` and `access.doers`, [`READ_SCOPES`] and [`HIDDEN`], with
/// its values.
pub(crate) type Lists = BTreeMap<String, Vec<String>>;

/// How far each role reads: `role:scope` entries of words the pack's policies know (`Role::"<role>".reads`). A role
/// reads what any of its scopes reaches; one that is not listed reads no further than its policies say without asking.
/// One key for the people, one for the pairs: no word stands in both.
const READ_SCOPES: [ConfigKey; 2] = [
    ConfigKey("people.read_scopes"),
    ConfigKey("access.read_scopes"),
];

/// The kinds of record kept from a role: `role:id` entries (`Role::"<role>".hides`). It only takes away.
const HIDDEN: ConfigKey = ConfigKey("access.hidden_types");

/// Every scope an agency may give each role under `registry` (a pack's, before it is loaded).
pub(crate) fn all_read_scopes_of(registry: &[manifest::KeyDecl]) -> BTreeMap<String, Vec<String>> {
    let allowed = |k: &ConfigKey| {
        registry
            .iter()
            .find(|d| d.key == k.0)
            .map(|d| d.allowed.clone())
    };
    let all: Lists = READ_SCOPES
        .iter()
        .map(|k| (k.0.to_string(), allowed(k).unwrap_or_default()))
        .collect();
    read_scopes(&all)
}

/// The scopes each role has in `lists`.
pub(crate) fn read_scopes(lists: &Lists) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (role, scope) in READ_SCOPES.iter().flat_map(|k| entries(lists, k.0)) {
        out.entry(role.into()).or_default().push(scope.into());
    }
    out
}

/// The kinds of record kept from each role in `lists`.
pub(crate) fn hidden(lists: &Lists) -> BTreeMap<String, Vec<Uuid>> {
    let mut out: BTreeMap<String, Vec<Uuid>> = BTreeMap::new();
    for (role, id) in entries(lists, HIDDEN.0) {
        if let Ok(id) = id.parse() {
            out.entry(role.into()).or_default().push(id);
        }
    }
    out
}

/// The `role:what` entries of a list.
pub(crate) fn entries<'a>(lists: &'a Lists, key: &str) -> impl Iterator<Item = (&'a str, &'a str)> {
    let l = lists.get(key).into_iter().flatten();
    l.filter_map(|x| x.split_once(':'))
}

pub(crate) fn words(v: &serde_json::Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect()
}

impl Readers {
    /// The roles listed for `mode`.
    fn listed(&self, lists: &Lists, mode: &str) -> Vec<String> {
        lists
            .get(&self.roles)
            .into_iter()
            .flatten()
            .filter_map(|x| x.split_once(':'))
            .filter(|(m, _)| *m == mode)
            .map(|(_, role)| role.to_string())
            .collect()
    }

    /// The people with `mode`; one with none set counts as `unset`.
    fn has(&self, mode: &str) -> Residual {
        has_option(self.by, mode, mode == self.unset)
    }
}

impl Kernel {
    /// The scopes each role has before an agency says otherwise.
    pub(crate) fn pack_read_scopes(&self) -> Result<BTreeMap<String, Vec<String>>, KernelError> {
        let own = |k: &ConfigKey| Ok((k.0.into(), words(&self.base_setting(k.0)?)));
        let own: Result<Lists, KernelError> = READ_SCOPES.iter().map(own).collect();
        Ok(read_scopes(&own?))
    }

    /// Every scope an agency may give each role: what a policy set must hold for before it is published.
    pub(crate) fn all_read_scopes(&self) -> Result<BTreeMap<String, Vec<String>>, KernelError> {
        let all = |k: &ConfigKey| Ok((k.0.into(), self.decl(k.0)?.1.allowed.clone()));
        let all: Result<Lists, KernelError> = READ_SCOPES.iter().map(all).collect();
        Ok(read_scopes(&all?))
    }

    /// Whether the caller reads this record without what the agency's list ([`READ_SCOPES`]) opens to their roles. What
    /// a record gives besides itself (a session's call) stays with who does.
    pub async fn reads_without_lists(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
    ) -> kernel_api::PortResult<bool> {
        let mut s = self.open(ctx, false).await?;
        s.principal.reads.clear();
        let r = match self.s_get_in(&s, ctx, entity, id, false).await {
            Ok(_) => Ok(true),
            Err(KernelError::NotFound) => Ok(false),
            Err(e) => Err(e),
        };
        Ok(self.finish(s, r).await?)
    }

    /// The reader lists of the tenant, in one query.
    pub(crate) async fn reader_lists(
        &self,
        tx: &crate::TenantTx,
        tenant: TenantId,
    ) -> Result<Lists, KernelError> {
        let mut out = Lists::new();
        for k in READ_SCOPES.iter().chain([&HIDDEN]) {
            out.insert(k.0.to_string(), words(&self.base_setting(k.0)?));
        }
        for r in self.catalog.tables().filter_map(|t| t.readers.as_ref()) {
            for key in [&r.roles, &r.lists] {
                out.insert(key.clone(), words(&self.base_setting(key)?));
            }
        }
        for d in self.catalog.tables().filter_map(|t| t.doers.as_ref()) {
            for key in d.keys() {
                out.insert(key.clone(), words(&self.base_setting(key)?));
            }
        }
        let t = self.internal("config_values")?;
        let mut b = query::Binder::new(tenant);
        let keys = b.bind(Param::TextArray(out.keys().cloned().collect()));
        let sql = format!(
            "SELECT key, value FROM {} WHERE {} = {} AND key = ANY({keys})",
            t.name,
            t.tenant_column,
            query::Binder::TENANT
        );
        for row in tx.query(&b.finish(sql)).await? {
            let (key, v): (String, serde_json::Value) = (row.get(0), row.get(1));
            let (_, d) = self.decl(&key)?;
            if d.scopes.contains(&manifest::Scope::Tenant) {
                let v = d.capped(v, &self.ceiling_of(&key)?);
                out.insert(key, words(&v));
            }
        }
        Ok(out)
    }

    /// The people of `t`'s records the caller reads as one of the listed roles, as a condition on the person's row.
    fn listed_people(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<Residual, KernelError> {
        let r = t.readers.as_ref().ok_or(KernelError::Forbidden)?;
        let p = self.internal(r.table)?;
        let mut out = Residual::Never;
        for mode in &r.options {
            let listed = r.listed(&s.reader_lists, mode);
            let mut who = self.residual_as(s, ctx, p, Some(&listed), "view")?;
            if let Some((by, _)) = &p.guardian_view {
                who = crate::access::guardian_or_internal(
                    p,
                    by,
                    &s.principal.all_children(),
                    who,
                    self.residual_as(s, ctx, p, Some(&listed), "view_guardian")?,
                )?;
            }
            let has = r.has(mode);
            out = either(out, both(who, has));
        }
        Ok(out)
    }

    /// `own` (what the policies permit on `t`) narrowed to the records of the people the caller reads as a listed role.
    pub(crate) fn as_reader(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        own: Residual,
    ) -> Result<Residual, KernelError> {
        let Some(r) = &t.readers else {
            return Ok(own);
        };
        if own == Residual::Never {
            return Ok(own);
        }
        let people = self.listed_people(s, ctx, t)?;
        Ok(both(own, self.of_people(r, people)?))
    }

    fn of_people(&self, r: &Readers, people: Residual) -> Result<Residual, KernelError> {
        Ok(of_parent(r.of, self.internal(r.table)?, people))
    }

    /// `view` of `t` as another record's list shows it (a lookup, a count): only the people whose every mode the
    /// agency shows on lists.
    pub(crate) fn on_lists(
        &self,
        s: &Session,
        t: &Table,
        view: Residual,
    ) -> Result<Residual, KernelError> {
        let Some(r) = &t.readers else {
            return Ok(view);
        };
        let shown = s
            .reader_lists
            .get(&r.lists)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let mut people = Residual::Always;
        for mode in r.options.iter().filter(|m| !shown.contains(m)) {
            people = both(people, lacks_option(r.by, mode, *mode == r.unset));
        }
        Ok(both(view, self.of_people(r, people)?))
    }

    /// What the access page says of `role` on `t`: `own` narrowed to the modes whose list names the role. The people
    /// the role reads are its answer on the person's own row of the page.
    pub(crate) fn explained_reader(
        &self,
        t: &Table,
        role: &str,
        own: Residual,
        lists: &Lists,
    ) -> Result<Residual, KernelError> {
        let Some(r) = &t.readers else {
            return Ok(own);
        };
        let mut people = Residual::Never;
        for mode in &r.options {
            if r.listed(lists, mode).iter().any(|x| x == role) {
                let has = r.has(mode);
                people = either(people, has);
            }
        }
        Ok(both(own, self.of_people(r, people)?))
    }

    /// Before a record about a person is made: who may not read it for that person is refused here, the same whether
    /// one exists already or not. A duplicate answered first would tell that it does.
    pub(crate) async fn check_reader_of(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        fields: &Record,
    ) -> Result<(), KernelError> {
        let Some(r) = &t.readers else {
            return Ok(());
        };
        let Some(Value::Uuid(person)) = fields.get(r.of) else {
            return Err(KernelError::Forbidden);
        };
        let p = self.internal(r.table)?;
        if !self.reads_of(s, ctx, t, p, *person).await? {
            return Err(KernelError::Forbidden);
        }
        Ok(())
    }

    /// Before a person is changed (`p`'s row `id`, locked): the tables about people whose records of this person the
    /// caller does not read. Judged by the lists and the person only, never by whether there is a record.
    pub(crate) async fn unread_of(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        p: &Table,
        id: Uuid,
    ) -> Result<Vec<&Table>, KernelError> {
        let mut out = vec![];
        for t in self.catalog.tables() {
            if t.readers.as_ref().is_some_and(|r| r.table == p.name)
                && !self.reads_of(s, ctx, t, p, id).await?
            {
                out.push(t);
            }
        }
        Ok(out)
    }

    /// After the change: nobody lets themselves in by it, through the mode, the site or anything else the lists and
    /// the policies judge a person by. Someone who reads them already makes that change.
    pub(crate) async fn check_still_unread(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        p: &Table,
        id: Uuid,
        unread: &[&Table],
    ) -> Result<(), KernelError> {
        for t in unread {
            if self.reads_of(s, ctx, t, p, id).await? {
                return Err(KernelError::Forbidden);
            }
        }
        Ok(())
    }

    /// Whether the caller is a listed reader of `t`'s records about the person `id`.
    async fn reads_of(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        p: &Table,
        id: Uuid,
    ) -> Result<bool, KernelError> {
        let people = self.listed_people(s, ctx, t)?;
        Ok(people != Residual::Never
            && !s
                .tx
                .query(&query::ids_matching(p, ctx.tenant, &[id], &people)?)
                .await?
                .is_empty())
    }
}
