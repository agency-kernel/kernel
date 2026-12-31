//! A person the caller brings in (k-tutor-creates-pupil, `Write::Person`): a tutor adds a pupil met at a session.
//!
//! The record is created as the caller with no account, so the pack's access rules and rules judge it as any create
//! of someone without one (a tutor's `tutor-adds-pupil`, which refuses `resource has actor`). Then, in the same unit
//! of work, the kernel's own writes mint the person's id, give it a membership in the one role the record's kind
//! carries (`person_status.roles`) at the record's unit, and make it the record's person. The record's unit is the one
//! the write names, where the caller must hold a role: the membership and the record are at the same place by
//! construction. Acting for someone, nobody brings anyone in. A record of that kind the caller sees with the same
//! `same_person` values (trimmed, without case) refuses it as `identity.same_person`; one at the record's own unit that
//! they do not see, as `identity.same_name_here`, which says no more than that; one they do not see at another unit is
//! never told of. Any refusal rolls everything back.
use kernel_api::{ActorId, Cause, Reason, Record, RequestCtx, Value};
use uuid::Uuid;

use super::children::INSERT_CHILD;
use super::refusal;
use crate::catalog::Table;
use crate::db::Param;
use crate::principal::MEMBERSHIPS;
use crate::query::{self, Built};
use crate::{Kernel, KernelError, Session};

impl Kernel {
    /// [`kernel_api::Write::Person`]: the record as written and the person's minted id.
    pub(crate) async fn s_person(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        entity: &str,
        mut fields: Record,
        unit: Uuid,
    ) -> Result<(Record, ActorId), KernelError> {
        if ctx.cause != Cause::User || ctx.actor != ctx.subject {
            return Err(KernelError::Forbidden);
        }
        let t = self.exposed(entity)?;
        let not_person =
            || KernelError::Invalid(Reason::new("identity.not_a_person").with("entity", entity));
        let ps = t.person_status.as_ref().ok_or_else(not_person)?;
        // As a plain create from a client (`client_create`): the agency's own fields it asks for, and no chosen id
        // (one would tell a record the caller does not see from none, GA17); nor a chosen person.
        crate::tenant_fields::asked(t, &mut fields);
        for f in [t.id_column, ps.by] {
            if fields.contains_key(f) {
                return Err(KernelError::Invalid(
                    Reason::new("field.not_creatable").with("field", f),
                ));
            }
        }
        let kind = match fields.get(ps.kind) {
            Some(Value::Text(k)) => k.clone(),
            _ => {
                return Err(KernelError::Invalid(
                    Reason::new("field.missing").with("field", ps.kind),
                ));
            }
        };
        let role = match ps
            .roles
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, r)| r.as_slice())
        {
            Some([role]) => role.clone(),
            _ => {
                return Err(KernelError::Invalid(
                    Reason::new("identity.person_role").with("kind", kind),
                ));
            }
        };
        // Where the record sits: its org-unit attribute, set to the unit the caller holds a role at.
        let at = place(t).ok_or_else(not_person)?;
        match fields.get(at) {
            None | Some(Value::Null) => {
                fields.insert(at.to_string(), Value::Uuid(unit));
            }
            Some(Value::Uuid(u)) if *u == unit => {}
            Some(_) => {
                return Err(KernelError::Invalid(
                    Reason::new("identity.person_unit").with("field", at),
                ));
            }
        }
        let p = &s.principal;
        if !p.roles.iter().any(|r| p.units_of(r).contains(&unit)) {
            return Err(KernelError::Forbidden);
        }
        self.check_same_person(s, ctx, t, &kind, &fields).await?;
        let typed = fields.clone();
        let record = self.s_create(s, ctx, entity, fields).await?;
        let id = match record.get(t.id_column) {
            Some(Value::Uuid(id)) => *id,
            _ => {
                return Err(KernelError::Config(format!(
                    "{entity}: a record without an id"
                )));
            }
        };
        // Once the create is allowed: whoever may bring no one in here is not told who is. As typed and as stored: an
        // agency may keep names short (`shorten`), and one stored before that is still whole.
        for name in [&typed, &record] {
            self.check_name_here(s, ctx, t, &kind, name, (at, unit, id))
                .await?;
        }
        let person = Uuid::now_v7();
        let m = self
            .catalog
            .table(MEMBERSHIPS)
            .ok_or_else(|| KernelError::Config("the role table is not declared".into()))?;
        let membership = Uuid::new_v4();
        s.tx.query(&Built {
            sql: INSERT_CHILD.to_string(),
            params: vec![
                Param::Uuid(ctx.tenant.0),
                Param::Uuid(membership),
                Param::Uuid(person),
                Param::Uuid(unit),
                Param::Text(role),
            ],
        })
        .await?;
        self.trail(&s.tx, ctx, m, membership, "create", None, None, None)
            .await?;
        s.tx.query(&query::set_person(t, ctx.tenant, id, ps.by, person))
            .await?;
        self.trail(&s.tx, ctx, t, id, "update", None, None, None)
            .await?;
        let mut record = record;
        record.insert(ps.by.to_string(), Value::Uuid(person));
        Ok((record, ActorId(person)))
    }

    /// `identity.same_person`: a record of `kind` the caller reads (its view or summary, as a record read) holds the same `same_person` values, trimmed and
    /// without case. A row that leaves one of them empty compares nothing.
    async fn check_same_person(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        kind: &str,
        fields: &Record,
    ) -> Result<(), KernelError> {
        let Some((kind_col, values)) = named(t, fields) else {
            return Ok(());
        };
        // Seen as a record read sees it: its view, or its summary (a guardian's child).
        let view = self.residual(s, ctx, t, "view")?;
        let sight = self.summary_rows(s, ctx, t, view)?;
        if sight == crate::access::Residual::Never {
            return Ok(());
        }
        let q = query::same_person(t, ctx.tenant, (kind_col, kind), &values, None, &sight)?;
        match s.tx.query(&q).await?.is_empty() {
            false => Err(refusal("identity.same_person")),
            true => Ok(()),
        }
    }

    /// `identity.same_name_here`: another record of `kind` at the unit of the one just written, `(column, unit, id)`,
    /// holds the same `same_person` values, whether the caller reads it or not (ADR 006, a bounded exception to lesson
    /// ia-1). It names no one, and says nothing of another unit.
    async fn check_name_here(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        kind: &str,
        record: &Record,
        here: (&'static str, Uuid, Uuid),
    ) -> Result<(), KernelError> {
        let Some((kind_col, values)) = named(t, record) else {
            return Ok(());
        };
        let all = crate::access::Residual::Always;
        let q = query::same_person(t, ctx.tenant, (kind_col, kind), &values, Some(here), &all)?;
        match s.tx.query(&q).await?.is_empty() {
            false => Err(refusal("identity.same_name_here")),
            true => Ok(()),
        }
    }
}

/// The kind column and the `same_person` values of `fields`, trimmed and without case; none when one of them is empty.
fn named(t: &Table, fields: &Record) -> Option<(&'static str, Vec<(&'static str, String)>)> {
    let ps = t.person_status.as_ref()?;
    let value = |f: &&'static str| match fields.get(*f) {
        Some(Value::Text(v)) if !v.trim().is_empty() => Some((*f, v.trim().to_lowercase())),
        _ => None,
    };
    let values: Vec<_> = ps.same.iter().map(value).collect::<Option<_>>()?;
    (!values.is_empty()).then_some((ps.kind, values))
}

/// Puts each minted id in place of the name the batch gave the person (`Write::Person`'s `actor`), in a later write's
/// fields and inputs.
pub(crate) fn name_people(w: &mut kernel_api::Write, people: &[(Uuid, Uuid)]) {
    use kernel_api::Write;
    if people.is_empty() {
        return;
    }
    let swap = |r: &mut Record| {
        for v in r.values_mut() {
            if let Value::Uuid(u) = v
                && let Some((_, minted)) = people.iter().find(|(name, _)| name == u)
            {
                *u = *minted;
            }
        }
    };
    match w {
        Write::Create { fields, .. }
        | Write::Update { fields, .. }
        | Write::Person { fields, .. } => swap(fields),
        Write::Command { inputs, fields, .. } => {
            swap(inputs);
            swap(fields);
        }
        Write::Deliver(_) | Write::Timer(_) | Write::File { .. } => {}
    }
}

/// The column of `t`'s org-unit attribute that says where a record sits (its closure on org units), when it has one.
fn place(t: &Table) -> Option<&'static str> {
    let a = t.access.as_ref()?;
    let mut units = a
        .closures
        .iter()
        .filter(|c| c.above_type == Some(crate::access::ORG_UNIT));
    match (units.next(), units.next()) {
        (Some(c), None) => Some(c.column),
        _ => None,
    }
}
