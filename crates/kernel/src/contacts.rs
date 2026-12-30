//! One contact, one person (blueprint `unique_contacts`): a write that gives a person a contact someone else holds.
//! Nothing here names an entity, a field or a role.
//!
//! - **Seen: refused.** Someone the writer sees, contact included, holds it: the declared reason, naming the field.
//! - **Not seen: kept, and said nowhere.** The answer is the one a free contact gets, so an address tells nobody that a
//!   person exists. Such a contact proves nothing by itself: only a code sent to it makes it count (kernel
//!   `contact_codes`).
//! - **A family shares.** A guardian and their children, and the children of one guardian among themselves.
//! - **Only what the write changes.** A contact stored before the agency turned the setting on stays, and so does a
//!   record saved for another reason. A person who stops being the one a family shared with answers for every contact
//!   they hold; one linked for the first time only gains a family, so nothing is asked again.
//! - **Who left holds none.** The contacts of a person the agency counts out (`free`: archived, say) are free for others
//!   and are not asked about. Someone who comes back answers for every contact they hold, and none is proved any more:
//!   it may have been another's since. So it is for everybody who comes back, taken or not, which tells nobody.
//! - **One at a time.** Writers of the same contact wait for each other, so two at once do not both pass.
use kernel_api::{Reason, Record, RequestCtx, Uuid, Value};
use manifest::ContactKind;

use crate::catalog::{Table, UniqueContacts};
use crate::db::Param;
use crate::{Kernel, KernelError, Session, query};

/// The SQL form two values of a contact are compared in.
fn compared(kind: ContactKind, value: &str) -> String {
    match kind {
        ContactKind::Email => format!("lower(btrim({value}))"),
        ContactKind::Phone => {
            format!("regexp_replace(regexp_replace({value}, '[^0-9+]', '', 'g'), '^00', '+')")
        }
    }
}

/// Whether `column` holds the time a contact was proved.
pub(crate) fn is_proof(t: &Table, column: &str) -> bool {
    (t.unique_contacts.iter()).any(|u| u.proven.values().any(|at| *at == column))
}

/// The proofs a write of `fields` over `cur` ends: a changed contact has not been proved yet, and when the record goes
/// to another account none has, as it was somebody else who proved them.
pub(crate) fn unproved(t: &Table, cur: &Record, fields: &Record) -> Record {
    let changed = |f: &str| fields.get(f).is_some_and(|v| Some(v) != cur.get(f));
    (t.unique_contacts.iter())
        .flat_map(|u| u.proven.iter().map(move |(f, at)| (u.on, f, at)))
        .filter(|(on, f, _)| changed(on) || changed(f))
        .map(|(_, _, at)| (at.to_string(), Value::Null))
        .collect()
}

/// What the field `f` of `rec` holds, if it is one of `freed`.
fn counted_out(rec: &Record, f: &str, freed: &[String]) -> bool {
    matches!(rec.get(f), Some(Value::Text(v)) if freed.contains(v))
}

impl Kernel {
    /// The field that says whose contacts are free for others, and its values the agency lists now.
    async fn freed_now(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        u: &UniqueContacts,
    ) -> Result<(&'static str, Vec<String>), KernelError> {
        let Some((field, setting)) = &u.free else {
            return Ok(("", vec![]));
        };
        let listed = self.setting_in_str(&s.tx, ctx.tenant, setting).await?;
        Ok((field, crate::readers::words(&listed)))
    }

    /// The proofs a write of `fields` over `cur` ends because the person comes back: their contacts were free for others.
    pub(crate) async fn unproved_on_return(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        cur: &Record,
        fields: &Record,
    ) -> Result<Record, KernelError> {
        let Some(u) = &t.unique_contacts else {
            return Ok(Record::new());
        };
        // Asked only when the field changes.
        let moved = |f: &str| fields.get(f).is_some_and(|v| Some(v) != cur.get(f));
        if !u.free.as_ref().is_some_and(|(f, _)| moved(f)) {
            return Ok(Record::new());
        }
        let (field, freed) = self.freed_now(s, ctx, u).await?;
        if !counted_out(cur, field, &freed) || counted_out(fields, field, &freed) {
            return Ok(Record::new());
        }
        Ok((u.proven.values())
            .map(|at| (at.to_string(), Value::Null))
            .collect())
    }

    /// Whether the agency keeps this contact to one person.
    pub(crate) async fn unique_now(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        u: &UniqueContacts,
        field: &str,
    ) -> Result<bool, KernelError> {
        let on = self.setting_in_str(&s.tx, ctx.tenant, &u.setting).await?;
        Ok(on
            .as_array()
            .is_some_and(|l| l.iter().any(|x| x.as_str() == Some(field))))
    }

    /// The contacts this write of `rec` (a row of `t` as stored, `before` its update) changed, or all of them when it
    /// takes the record from the person it named or brings its person back: none is one that another person the writer sees holds.
    pub(crate) async fn check_contacts(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        before: Option<&Record>,
        rec: &Record,
        id: Uuid,
    ) -> Result<(), KernelError> {
        let Some(u) = &t.unique_contacts else {
            return Ok(());
        };
        let (field, freed) = self.freed_now(s, ctx, u).await?;
        if counted_out(rec, field, &freed) {
            return Ok(());
        }
        let back = before.is_some_and(|b| counted_out(b, field, &freed));
        let was = before.and_then(|b| b.get(u.on));
        let left = back || matches!(was, Some(Value::Uuid(_))) && was != rec.get(u.on);
        let changed: Vec<(&'static str, ContactKind, &String)> = u
            .fields
            .iter()
            .filter(|(f, _)| left || before.and_then(|b| b.get(*f)) != rec.get(*f))
            .filter_map(|(f, kind)| match rec.get(*f) {
                Some(Value::Text(v)) => Some((*f, *kind, v)),
                _ => None,
            })
            .collect();
        if changed.is_empty() {
            return Ok(());
        }
        let mut taken = vec![];
        for (field, kind, value) in changed {
            if !self.unique_now(s, ctx, u, field).await? {
                continue;
            }
            let held = self
                .contact_holders(s, ctx, t, u, (field, kind, value), rec, id, false)
                .await?;
            if self.sees_one(s, ctx, t, &held, &[field]).await? {
                taken.push(Reason::new(&u.refused).with("field", field));
            }
        }
        match Reason::gather(taken) {
            Some(r) => Err(KernelError::Refused(r)),
            None => Ok(()),
        }
    }

    /// The other people who hold this contact (`proven`: and proved it), the family of `rec` and whoever is counted out
    /// left out, whoever asks.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn contact_holders(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        u: &UniqueContacts,
        (field, kind, value): (&'static str, ContactKind, &str),
        rec: &Record,
        id: Uuid,
        proven: bool,
    ) -> Result<Vec<Uuid>, KernelError> {
        let mut b = query::Binder::new(ctx.tenant);
        let name = b.bind(Param::Text(format!("{}.{field}", t.name)));
        let v = b.bind(Param::Text(value.to_string()));
        // Held until the write commits: the next writer of this contact reads what this one stored.
        let lock = format!(
            "SELECT pg_advisory_xact_lock(hashtextextended({}::uuid::text || '/contacts/' || {name}::text || '/' || {}, 0))",
            query::Binder::TENANT,
            compared(kind, &format!("{v}::text")),
        );
        s.tx.query(&b.finish(lock)).await?;

        let mut b = query::Binder::new(ctx.tenant);
        let v = b.bind(Param::Text(value.to_string()));
        let own = b.bind(Param::Uuid(id));
        let given = compared(kind, &format!("{v}::text"));
        let mut sql = format!(
            "SELECT p.{id} FROM {table} p WHERE p.{tenant} = {this} AND p.{id} <> {own} AND {given} <> '' AND {held} = {given}",
            id = t.id_column,
            table = t.name,
            tenant = t.tenant_column,
            this = query::Binder::TENANT,
            held = compared(kind, &format!("p.{field}")),
        );
        if proven && let Some(at) = u.proven.get(field) {
            sql.push_str(&format!(" AND p.{at} IS NOT NULL"));
        }
        let (out, freed) = self.freed_now(s, ctx, u).await?;
        if !freed.is_empty() {
            let freed = b.bind(Param::TextArray(freed));
            sql.push_str(&format!(" AND (p.{out} = ANY({freed})) IS NOT TRUE"));
        }
        if let Some(Value::Uuid(me)) = rec.get(u.on) {
            let links = self.internal(u.links)?;
            let me = b.bind(Param::Uuid(*me));
            let (by, list, on) = (u.by, u.list, u.on);
            let mut link = format!("g.{} = {}", links.tenant_column, query::Binder::TENANT);
            for (c, x) in &u.r#where {
                link.push_str(&format!(" AND g.{c} = {}", b.bind(Param::Text(x.clone()))));
            }
            sql.push_str(&format!(
                " AND NOT EXISTS (SELECT 1 FROM {} g WHERE {link} AND ((g.{by} = {me}::uuid AND g.{list} ? p.{on}::text) \
                 OR (g.{list} ? {me}::uuid::text AND (g.{by} = p.{on} OR g.{list} ? p.{on}::text))))",
                links.name
            ));
        }
        Ok(s.tx
            .query(&b.finish(sql))
            .await?
            .iter()
            .map(|r| r.get(0))
            .collect())
    }

    /// Whether the caller sees one of `ids` with all of `fields` of it, as the reads show them to staff: their own other
    /// record, or their child's, is nobody else's. It asks the same of the database when there are none, so the time an
    /// answer takes does not tell a hidden holder from a free contact.
    pub(crate) async fn sees_one(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        ids: &[Uuid],
        fields: &[&str],
    ) -> Result<bool, KernelError> {
        let views = self.internal_views(s, ctx, t)?;
        let mut asked = vec![self.residual(s, ctx, t, "view")?];
        for f in fields {
            let view = views.as_staff(t, f);
            if !asked.contains(&view) {
                asked.push(view);
            }
        }
        let mut seen = ids.to_vec();
        for view in asked {
            let rows = (s.tx)
                .query(&query::ids_matching(t, ctx.tenant, &seen, &view)?)
                .await?;
            seen = rows.iter().map(|r| r.get(0)).collect();
        }
        Ok(!seen.is_empty())
    }
}
