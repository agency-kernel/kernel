//! The person's own record (G6 self edit, G86 "my profile"): what a person may change on the record that names them,
//! and the reads narrowed to the records that do.
//!
//! - Self edit (`access.self_update { by, fields }`): an update that sets only those fields is allowed where the
//!   caller may `edit` the row, or may `self_update` it (granted by a pack's self policies only) and is the person its
//!   `by` attribute names, acting as themself (a user cause, no `X-Acting-For`). Any other field needs `edit`, as
//!   before. The row must still be in the caller's `view` (another person's record is not found), and every other
//!   check of a plain update (version, rules, locks, read-only states, field masks) runs unchanged.
//! - "Mine" (`self`): a list or a record read narrowed to the rows whose person attribute (`self_view`'s or
//!   `self_update`'s `by`) is the caller, inside their view. Another person's record reads as not found.
//!   Acting for someone (`X-Acting-For`), the caller is still the actor (ADR 004: their policies, their person):
//!   `self` lists the actor's own rows, never the subject's; a self edit is refused outright.
use std::collections::BTreeSet;

use kernel_api::{Cause, Reason, Record, RequestCtx, Value};
use uuid::Uuid;

use crate::access::Residual;
use crate::catalog::Table;
use crate::integrity::Current;
use crate::{Kernel, KernelError, Session, query};

/// A create's caller fields (`create.as_caller`, G35): one left out (or null) is the caller's user id, any other value
/// is refused as a create the access rules refuse (403), before any read or write: a unique index on the field
/// then only ever answers for the caller's own row.
pub(crate) fn as_caller(
    t: &Table,
    ctx: &RequestCtx,
    fields: &mut Record,
) -> Result<(), KernelError> {
    for f in &t.create_as_caller {
        match fields.get(*f) {
            None | Some(Value::Null) => {
                fields.insert(f.to_string(), Value::Uuid(ctx.actor.0));
            }
            Some(Value::Uuid(u)) if *u == ctx.actor.0 => {}
            Some(_) => return Err(KernelError::Forbidden),
        }
    }
    Ok(())
}

/// A create's fields that never hold the caller (`create.not_caller`), nor whom they act for: refused as a create the
/// access rules refuse (403), before any read or write, so the answer is the same whether a record exists or not.
pub(crate) fn not_caller(t: &Table, ctx: &RequestCtx, fields: &Record) -> Result<(), KernelError> {
    let me = [ctx.actor.0, ctx.subject.0].map(Value::Uuid);
    let named = |f: &&str| fields.get(*f).is_some_and(|v| me.contains(v));
    if t.create_not_caller.iter().any(named) {
        return Err(KernelError::Forbidden);
    }
    Ok(())
}

/// Whether the caller is the person the row `cur` is about (`self_update`'s `by`), acting as themself.
pub(crate) fn is_own_person(t: &Table, ctx: &RequestCtx, cur: &Record) -> bool {
    let by = (t.self_update.as_ref())
        .and_then(|(by, _)| t.access.as_ref()?.attrs.get(by))
        .map(|a| a.column);
    let person = by.is_some_and(|by| cur.get(by) == Some(&Value::Uuid(ctx.actor.0)));
    person && ctx.cause == Cause::User && ctx.subject == ctx.actor
}

/// `access.own_only`: a new value for one of these fields comes from the row's own person, acting as themself, whatever
/// the caller may edit.
pub(crate) fn own_only(
    t: &Table,
    ctx: &RequestCtx,
    cur: Option<&Record>,
    fields: &Record,
) -> Result<(), KernelError> {
    let was = |f: &str| cur.and_then(|c| c.get(f)).unwrap_or(&Value::Null);
    let Some(f) = (t.own_only.iter()).find(|f| fields.get(**f).is_some_and(|v| v != was(f))) else {
        return Ok(());
    };
    if cur.is_some_and(|c| is_own_person(t, ctx, c)) {
        return Ok(());
    }
    Err(KernelError::Refused(
        Reason::new("field.own_person_only").with("field", *f),
    ))
}

/// `access.person_rights` (k-tutor-creates-pupil): staff give a right to someone else. The rule is judged on the row
/// as the write leaves it: where its person is the caller and a right is on, a write that changes the person, the kind
/// or that right is refused as `field.own_right`, whatever the caller may edit. So nobody gives themself a right,
/// neither by setting it on their record nor by linking to themself, or turning into a kind that carries it, a record
/// that already has it. A write that leaves all three as they were, or turns the right off, passes.
pub(crate) fn own_right(
    t: &Table,
    ctx: &RequestCtx,
    cur: Option<&Record>,
    fields: &Record,
) -> Result<(), KernelError> {
    let Some(ps) = &t.person_status else {
        return Ok(());
    };
    let before = |f: &str| cur.and_then(|c| c.get(f)).unwrap_or(&Value::Null);
    let after = |f: &str| fields.get(f).unwrap_or_else(|| before(f));
    let changes = |f: &str| cur.is_none() || after(f) != before(f);
    if after(ps.by) != &Value::Uuid(ctx.actor.0) {
        return Ok(());
    }
    let given = (ps.rights.iter()).find(|r| {
        after(r.field) == &Value::Bool(true)
            && (changes(r.field) || changes(ps.by) || changes(ps.kind))
    });
    match given {
        Some(r) => Err(KernelError::Refused(
            Reason::new("field.own_right").with("field", r.field),
        )),
        None => Ok(()),
    }
}

impl Kernel {
    /// A right on a new record (`access.person_rights`) is given by someone who may change that record: whoever only adds
    /// people hands none out, else a limit on whom they add would end with the first person they add.
    pub(crate) async fn check_right_given(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        rec: &Record,
        id: Uuid,
    ) -> Result<(), KernelError> {
        let on = |f: &str| rec.get(f) == Some(&Value::Bool(true));
        let given = (t.person_status.iter()).any(|ps| ps.rights.iter().any(|r| on(r.field)));
        if !given || ctx.cause != Cause::User {
            return Ok(());
        }
        let edit = self.residual(s, ctx, t, "edit")?;
        let rows =
            s.tx.query(&crate::query::ids_matching(t, ctx.tenant, &[id], &edit)?)
                .await?;
        if rows.is_empty() {
            return Err(KernelError::Forbidden);
        }
        Ok(())
    }
}

/// The person attribute of `t`: `self_view`'s `by`, else `self_update`'s.
pub(crate) fn person_attr(t: &Table) -> Option<&'static str> {
    t.self_view
        .as_ref()
        .or(t.self_update.as_ref())
        .map(|(by, _)| *by)
}

/// `view` narrowed to the rows whose person attribute is the caller (`self`); `list.no_self` for a table without one.
pub(crate) fn mine(t: &Table, ctx: &RequestCtx, view: Residual) -> Result<Residual, KernelError> {
    let by = person_attr(t)
        .ok_or_else(|| KernelError::Invalid(Reason::new("list.no_self").with("entity", t.name)))?;
    crate::access::own_rows(t, by, ctx.actor, view)
}

/// Whether an update of `fields` has a guardian edit's shape (`access.guardian_update`, f-guardian-child): the caller
/// acts as themself and sets those fields only.
pub(crate) fn guardian_shaped(t: &Table, ctx: &RequestCtx, fields: &Record) -> bool {
    t.guardian_update.as_ref().is_some_and(|(_, allowed)| {
        !fields.is_empty() && fields.keys().all(|f| allowed.contains(&f.as_str()))
    }) && ctx.cause == Cause::User
        && ctx.subject == ctx.actor
}

/// The fields a summary-only reader reads as null (G41): all but the id, the tenant, the summary and the
/// `guardian_view` fields (those are bound to their own children by the edit check and `own_fields_shown`).
fn summary_hidden(t: &Table) -> Vec<&'static str> {
    let guardian: &[&str] = t.guardian_view.as_ref().map_or(&[], |(_, f)| f);
    t.columns
        .iter()
        .map(|c| c.name)
        .filter(|c| {
            *c != t.id_column
                && *c != t.tenant_column
                && !t.summary.contains(c)
                && !guardian.contains(c)
        })
        .collect()
}

/// A guardian edit of a row read as a summary only sets and checks only what the guardian reads: any other field it
/// sets, or a lock, rule or form rule reads, answers `field.hidden`, whatever it holds.
pub(crate) fn refuse_unread(t: &Table, fields: &Record) -> Result<(), KernelError> {
    let touched = crate::masks::update_touches_of(t, summary_hidden(t), fields);
    crate::masks::refuse_hidden(false, touched)
}

/// Which write asks [`Kernel::update_residual`].
pub(crate) enum SelfWrite<'a> {
    /// A plain update.
    Plain {
        /// The fields of the write its form rules cleared (ADR 033): one of `until` is the person's to clear as
        /// staff's, opened by the agency or not.
        cleared: &'a [&'a str],
        /// The choices the caller sends empty because they no longer fit what this write changes
        /// ([`Kernel::outgrown`]): the person's to empty, whoever sets them otherwise.
        outgrown: &'a [&'a str],
    },
    /// A module-only command: its `module_fields` count as the person's own too (ADR 032), on no other path.
    Module,
}

impl Kernel {
    /// A person's records of one kind (`access.person_status`) close their access together: a new one would reopen
    /// what staff closed. So a create that gives a person another record of a kind they hold is kept only where the
    /// caller may `edit` every one they hold, as they could reopen those anyway; otherwise 409 `identity.kind_held`
    /// (the caller may read them, as a guardian reads their child's summary, so it is no "not found").
    pub(crate) async fn check_kind_held(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        rec: &Record,
        id: Uuid,
    ) -> Result<(), KernelError> {
        let Some(ps) = &t.person_status else {
            return Ok(());
        };
        let (Some(Value::Uuid(person)), Some(Value::Text(kind))) =
            (rec.get(ps.by), rec.get(ps.kind))
        else {
            return Ok(());
        };
        let held: Vec<Uuid> =
            s.tx.query(&query::person_kind_others(
                t, ctx.tenant, *person, kind, id,
            )?)
            .await?
            .iter()
            .map(|r| r.get::<_, Uuid>(0))
            .collect();
        if held.is_empty() {
            return Ok(());
        }
        let edit = self.residual(s, ctx, t, "edit")?;
        let editable = match &edit {
            Residual::Always => held.len(),
            Residual::Never => 0,
            r => {
                s.tx.query(&query::ids_matching(t, ctx.tenant, &held, r)?)
                    .await?
                    .len()
            }
        };
        if editable < held.len() {
            return Err(KernelError::Refused(
                Reason::new("identity.kind_held").with("entity", t.name),
            ));
        }
        Ok(())
    }

    /// The row an update locks, and whether the caller reads it as a summary only. Any update reaches the rows the
    /// caller may `view`; a guardian edit's shape ([`guardian_shaped`]) also those they read as a summary only (their
    /// children's, G41). The edit check then decides (403); [`refuse_unread`] holds every field it sets or checks to
    /// what they read, and the answer is the record as they read it.
    pub(crate) async fn current_for_update(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
        expected: Option<i64>,
        fields: &Record,
    ) -> Result<(Current, bool), KernelError> {
        if t.summary.is_empty() || !guardian_shaped(t, ctx, fields) {
            return Ok((self.current(s, ctx, t, id, expected).await?, false));
        }
        let view = self.residual(s, ctx, t, "view")?;
        let reach = self.summary_rows(s, ctx, t, view.clone())?;
        let cur = self.current_within(s, ctx, t, id, expected, &reach).await?;
        Ok((cur, !self.in_view(s, ctx, t, id, &view).await?))
    }

    async fn in_view(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
        view: &Residual,
    ) -> Result<bool, KernelError> {
        Ok(match view {
            Residual::Always => true,
            Residual::Never => false,
            v => !s
                .tx
                .query(&query::select_by_id(t, ctx.tenant, id, v)?)
                .await?
                .is_empty(),
        })
    }

    /// The fields the caller reads as null on row `id`, when they read it as a summary only.
    pub(crate) async fn unread_in_summary(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
    ) -> Result<BTreeSet<&'static str>, KernelError> {
        if t.summary.is_empty() {
            return Ok(BTreeSet::new());
        }
        let view = self.residual(s, ctx, t, "view")?;
        Ok(match self.in_view(s, ctx, t, id, &view).await? {
            true => BTreeSet::new(),
            false => summary_hidden(t).into_iter().collect(),
        })
    }

    /// The residual an update of `fields` runs under: `edit`, OR, for a caller acting as themself:
    /// - when every field is one the person may set, (`self_update` AND the row's person is the caller). The person
    ///   sets the `self_update` fields outside `until`, and those of `until` the agency opens, then only on a row
    ///   whose `until.set` column holds no value. See [`SelfWrite`] for `how`;
    /// - when every field is a `guardian_update` field, (`guardian_update` AND the row's person is one of the caller's
    ///   children, read from their live memberships), and for an `until` field only on a row whose `until.set` column
    ///   holds no value.
    pub(crate) async fn update_residual(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        fields: &Record,
        how: SelfWrite<'_>,
        edit: Residual,
    ) -> Result<Residual, KernelError> {
        let (cleared, outgrown, module) = match how {
            SelfWrite::Plain { cleared, outgrown } => (cleared, outgrown, false),
            SelfWrite::Module => (&[][..], &[][..], true),
        };
        if fields.is_empty() || ctx.cause != Cause::User || ctx.subject != ctx.actor {
            return Ok(edit);
        }
        let mut r = edit;
        if let Some((by, plain)) = &t.self_update {
            let until = t.self_update_until.as_ref();
            let closing = |f: &str| until.is_some_and(|u| u.fields.contains(&f));
            let extra: &[&str] = if module { &t.self_update_module } else { &[] };
            let answers = self.open_answers(s, ctx, t).await?;
            let allowed: Vec<&str> = (plain.iter().copied().filter(|f| !closing(f)))
                .chain(answers.iter().copied())
                .chain(extra.iter().copied())
                .collect();
            let ok = |f: &str| allowed.contains(&f) || (closing(f) && cleared.contains(&f));
            let ok = |f: &str| ok(f) || outgrown.contains(&f);
            if fields.keys().all(|f| ok(f)) {
                let mut grant = self.residual(s, ctx, t, "self_update")?;
                // A file once validated (`until.set`) is staff's again for these answers: the person's grant no
                // longer reaches the row.
                if let Some(u) = until
                    && fields.keys().any(|f| closing(f))
                {
                    grant = crate::access::both(grant, crate::access::unset(u.set));
                }
                r = crate::access::self_or_internal(t, by, ctx.actor, r, grant)?;
            }
        }
        if let Some((by, allowed)) = &t.guardian_update
            && fields.keys().all(|f| allowed.contains(&f.as_str()))
        {
            let mut grant = self.residual(s, ctx, t, "guardian_update")?;
            // As for the person: once the file is validated (`until.set`), its `until` fields are staff's again, for
            // the guardian too (k-onboarding-own-answers).
            if let Some(u) = &t.self_update_until
                && fields.keys().any(|f| u.fields.contains(&f.as_str()))
            {
                grant = crate::access::both(crate::access::unset(u.set), grant);
            }
            r = crate::access::guardian_or_internal(t, by, &s.principal.all_children(), r, grant)?;
        }
        Ok(r)
    }

    /// The `self_update.until` fields the agency opens to the person (`open`, a `text_list` key read in the write's
    /// transaction); every one without the key, none without `until`.
    pub(crate) async fn open_answers(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<Vec<&'static str>, KernelError> {
        let Some(u) = &t.self_update_until else {
            return Ok(vec![]);
        };
        let Some(key) = &u.open else {
            return Ok(u.fields.clone());
        };
        let listed = self.setting_in_str(&s.tx, ctx.tenant, key).await?;
        let listed = listed.as_array().cloned().unwrap_or_default();
        let listed: Vec<&str> = listed.iter().filter_map(|v| v.as_str()).collect();
        Ok(u.fields
            .iter()
            .copied()
            .filter(|f| listed.contains(f))
            .collect())
    }

    /// Where the caller reads `t`'s `self_view` fields (`view_internal`, or `view_self` as the row's person); None
    /// without them.
    pub(crate) fn self_mask(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<Option<Residual>, KernelError> {
        let Some((by, _)) = &t.self_view else {
            return Ok(None);
        };
        Ok(Some(crate::access::self_or_internal(
            t,
            by,
            ctx.actor,
            self.residual(s, ctx, t, "view_internal")?,
            self.residual(s, ctx, t, "view_self")?,
        )?))
    }

    /// Where the caller reads `t`'s `guardian_view` fields (`view_internal`, or `view_guardian` as a guardian of the
    /// row's person); None without them.
    pub(crate) fn guardian_mask(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<Option<Residual>, KernelError> {
        let Some((by, _)) = &t.guardian_view else {
            return Ok(None);
        };
        Ok(Some(crate::access::guardian_or_internal(
            t,
            by,
            &s.principal.all_children(),
            self.residual(s, ctx, t, "view_internal")?,
            self.residual(s, ctx, t, "view_guardian")?,
        )?))
    }

    /// The rows the caller may edit as a guardian of their person (`guardian_update` AND the `by` attribute is one of
    /// their children, acting as themself); None without the declaration or outside that shape.
    pub(crate) fn guardian_edit_mask(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<Option<Residual>, KernelError> {
        let Some((by, _)) = &t.guardian_update else {
            return Ok(None);
        };
        if ctx.cause != Cause::User || ctx.subject != ctx.actor {
            return Ok(None);
        }
        Ok(Some(crate::access::guardian_or_internal(
            t,
            by,
            &s.principal.all_children(),
            Residual::Never,
            self.residual(s, ctx, t, "guardian_update")?,
        )?))
    }

    /// Where the caller reads each internal field of `t`: the one answer the reads, a write's answer and the check of
    /// contacts others hold all use.
    pub(crate) fn internal_views(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<InternalViews, KernelError> {
        if t.internal.is_empty() {
            return Ok(InternalViews::default());
        }
        Ok(InternalViews {
            internal: Some(self.residual(s, ctx, t, "view_internal")?),
            own: self.self_mask(s, ctx, t)?,
            guardian: self.guardian_mask(s, ctx, t)?,
            contact: match t.contact_view.is_empty() {
                true => None,
                false => Some(self.residual(s, ctx, t, "view_contact")?),
            },
        })
    }

    /// Whether the internal fields `touched` of row `id` are all fields of one view the caller reads on it: the
    /// `self_view` ones as the row's own person (`view_self`, its `by` is the caller), or the `guardian_view` ones as
    /// a guardian of that person (`view_guardian`, its `by` is one of the caller's children). They write only what they
    /// read. False when no view holds them all (the plain `view_internal` check decides then).
    pub(crate) async fn own_fields_shown(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
        touched: &[&str],
    ) -> Result<bool, KernelError> {
        let all_in = |v: &Option<(&str, Vec<&str>)>| {
            v.as_ref()
                .is_some_and(|(_, fields)| touched.iter().all(|f| fields.contains(f)))
        };
        // Either view may show them all: the row's own person's, or a guardian's of that person (f-guardian-child).
        let mut own = None;
        if all_in(&t.self_view) {
            own = self.self_mask(s, ctx, t)?;
        }
        if all_in(&t.guardian_view)
            && let Some(g) = self.guardian_mask(s, ctx, t)?
        {
            own = Some(match own {
                Some(o) => crate::access::either(o, g),
                None => g,
            });
        }
        let Some(own) = own else {
            return Ok(false);
        };
        Ok(match own {
            Residual::Always => true,
            Residual::Never => false,
            r => !s
                .tx
                .query(&query::ids_matching(t, ctx.tenant, &[id], &r)?)
                .await?
                .is_empty(),
        })
    }
}

/// Where the caller reads the internal fields of a table (`Kernel::internal_views`). A row they do not read stays out of
/// their reach whatever this says.
#[derive(Default)]
pub(crate) struct InternalViews {
    /// `view_internal`: every internal field; none for a table without any.
    internal: Option<Residual>,
    /// The `self_view` fields of their own row, or `view_internal`.
    own: Option<Residual>,
    /// The `guardian_view` fields of their child's row, or `view_internal`.
    guardian: Option<Residual>,
    /// The `contact_view` fields (`view_contact`, k-read-scopes).
    contact: Option<Residual>,
}

impl InternalViews {
    /// Where the caller reads `col` of someone else's row, as staff: every row for a field that is not internal.
    pub(crate) fn as_staff(&self, t: &Table, col: &str) -> Residual {
        let Some(view) = self.internal.clone().filter(|_| t.internal.contains(&col)) else {
            return Residual::Always;
        };
        self.with_contact(t, col, view)
    }

    /// Where the caller reads `col`, their own row and their children's included. A field in several views shows under
    /// any of them.
    pub(crate) fn of(&self, t: &Table, col: &str) -> Residual {
        let Some(view) = self.internal.clone().filter(|_| t.internal.contains(&col)) else {
            return Residual::Always;
        };
        let has = |v: &Option<(&str, Vec<&str>)>| v.as_ref().is_some_and(|(_, f)| f.contains(&col));
        let own = self.own.clone().filter(|_| has(&t.self_view));
        let guardian = self.guardian.clone().filter(|_| has(&t.guardian_view));
        let view = match (own, guardian) {
            (Some(o), Some(g)) => crate::access::either(o, g),
            (Some(one), None) | (None, Some(one)) => one,
            (None, None) => view,
        };
        self.with_contact(t, col, view)
    }

    fn with_contact(&self, t: &Table, col: &str, view: Residual) -> Residual {
        match &self.contact {
            Some(c) if t.contact_view.contains(&col) => crate::access::either(view, c.clone()),
            _ => view,
        }
    }
}
