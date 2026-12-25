//! One contact, one person (blueprint `unique_contacts`): a write that gives a person a contact someone else holds.
//! Nothing here names an entity, a field or a role.
//!
//! - **Seen: refused.** Someone the writer sees, contact included, holds it: the declared reason, naming the field.
//! - **Not seen: kept, and said nowhere.** The answer is the one a free contact gets, so an address tells nobody that a
//!   person exists. Such a contact proves nothing by itself: only a code sent to it makes it count.
//! - **A family shares.** A guardian and their children, and the children of one guardian among themselves.
//! - **Only what the write changes.** A contact stored before the agency turned the setting on stays, and so does a
//!   record saved for another reason. A person who stops being the one a family shared with answers for every contact
//!   they hold; one linked for the first time only gains a family, so nothing is asked again.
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

impl Kernel {
    /// The contacts this write of `rec` (a row of `t` as stored, `before` its update) changed, or all of them when it
    /// takes the record from the person it named: none is one that another person the writer sees holds.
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
        let was = before.and_then(|b| b.get(u.on));
        let left = matches!(was, Some(Value::Uuid(_))) && was != rec.get(u.on);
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
        let on = self.setting_in_str(&s.tx, ctx.tenant, &u.setting).await?;
        let on = |f: &str| {
            on.as_array()
                .is_some_and(|l| l.iter().any(|x| x.as_str() == Some(f)))
        };
        let mut taken = vec![];
        for (field, kind, value) in changed.into_iter().filter(|(f, _, _)| on(f)) {
            let held = self
                .contact_holders(s, ctx, t, u, (field, kind, value), rec, id)
                .await?;
            if self.sees_one(s, ctx, t, &held).await? {
                taken.push(Reason::new(&u.refused).with("field", field));
            }
        }
        match Reason::gather(taken) {
            Some(r) => Err(KernelError::Refused(r)),
            None => Ok(()),
        }
    }

    /// The other people who hold this contact, the family of `rec` left out, whoever asks.
    #[allow(clippy::too_many_arguments)]
    async fn contact_holders(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        u: &UniqueContacts,
        (field, kind, value): (&'static str, ContactKind, &str),
        rec: &Record,
        id: Uuid,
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

    /// Whether the caller sees one of `ids`, its hidden fields included. It asks the same of the database when there
    /// are none, so the time an answer takes does not tell a hidden holder from a free contact.
    pub(crate) async fn sees_one(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        ids: &[Uuid],
    ) -> Result<bool, KernelError> {
        let shown: Vec<Uuid> = self
            .internal_shown_of(s, ctx, t, ids)
            .await?
            .into_iter()
            .collect();
        let view = self.residual(s, ctx, t, "view")?;
        Ok(!s
            .tx
            .query(&query::ids_matching(t, ctx.tenant, &shown, &view)?)
            .await?
            .is_empty())
    }
}
