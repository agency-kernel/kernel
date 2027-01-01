//! Field masks (ADR 004 amendment): a blueprint's internal fields (`access.internal`) are shown only where Cedar
//! permits `view_internal` on the record. Reads mask them in SQL (`query::label_expr`, through
//! [`Kernel::label_masks`]); this module holds the rest: a write's answer, the write refusal and the fields a write
//! touches. One rule throughout: an answer never varies with data the caller cannot see. A caller who may not see
//! a record's internal fields learns nothing of what they hold, from a read, a flag, a refusal or a preview.
use std::collections::BTreeSet;

use kernel_api::{Reason, Record, RequestCtx, Value};
use manifest::CommandDecl;
use uuid::Uuid;

use crate::access::Residual;
use crate::catalog::{RecordRule, Table};
use crate::{Kernel, KernelError, Session, query};

/// Every field of `t` the expression `src` reads, internal or not: as `record.<field>` or `before.<field>`, or as the
/// key of a relation it reads (`related.<rel>` follows the field).
fn fields_read(t: &Table, src: &str) -> BTreeSet<String> {
    let mut read: BTreeSet<String> = BTreeSet::new();
    read.extend(manifest::cel::selected(src, "record"));
    // `before` (G78, record rules): the same record before the write.
    read.extend(manifest::cel::selected(src, "before"));
    for rel in manifest::cel::selected(src, "related") {
        if let Some(r) = t.relations.get(&rel) {
            read.insert(r.on.to_string());
            read.extend(r.also.iter().map(|(_, own)| own.to_string()));
        }
    }
    read
}

/// The internal fields of `t` that the expressions read: as `record.<field>` (or `before.<field>`), or as the key of a relation they
/// read (`related.<rel>` follows the field: which record it finds tells what the field holds).
fn record_reads<'a>(t: &Table, srcs: impl Iterator<Item = &'a str>) -> BTreeSet<&'static str> {
    let mut read: BTreeSet<String> = BTreeSet::new();
    for src in srcs {
        read.extend(fields_read(t, src));
    }
    t.internal
        .iter()
        .copied()
        .filter(|f| read.contains(*f))
        .collect()
}

/// The internal fields of `t` that rule `r` reads.
pub(crate) fn rule_reads(t: &Table, r: &crate::catalog::RecordRule) -> BTreeSet<&'static str> {
    record_reads(t, std::iter::once(r.require.as_str()))
}

/// The internal fields among `keys`.
fn among<'a>(t: &Table, keys: impl Iterator<Item = &'a str>) -> BTreeSet<&'static str> {
    let keys: BTreeSet<&str> = keys.collect();
    t.internal
        .iter()
        .copied()
        .filter(|f| keys.contains(f))
        .collect()
}

/// `written`, and every field such a write may change with them: the copies of a choice it makes or clears (ADR 035),
/// what a form rule may clear (ADR 033) and what the change empties (kernel `clears`), each of which may bring the
/// other. Told from the names alone.
fn may_change(t: &Table, written: &BTreeSet<&str>) -> BTreeSet<String> {
    changes(t, written, true)
}

/// [`may_change`]; without `emptied`, what `clears` empties is left out.
fn changes(t: &Table, written: &BTreeSet<&str>, emptied: bool) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = written.iter().map(|w| w.to_string()).collect();
    loop {
        let before = out.len();
        let chosen = t.sources.iter().filter(|(f, _)| out.contains(**f));
        let copies = chosen.flat_map(|(_, src)| src.fill.iter().flat_map(|d| d.to()));
        let copies: Vec<String> = copies.map(str::to_string).collect();
        out.extend(copies);
        let named = out.iter().map(String::as_str).collect();
        let cleared = t.form.rules.may_write(&named);
        out.extend(cleared);
        let gone: Vec<String> = (t.clears.iter())
            .filter(|_| emptied)
            .flat_map(|c| c.emptied_by(|f| out.contains(f)))
            .cloned()
            .collect();
        out.extend(gone);
        if out.len() == before {
            return out;
        }
    }
}

/// The internal fields a write of `written` decides by a form rule, or that such a rule reads (ADR 033 decision 8).
fn form_touches(t: &Table, written: &BTreeSet<&str>) -> BTreeSet<&'static str> {
    if t.form.rules.is_empty() {
        return BTreeSet::new();
    }
    let all = may_change(t, written);
    let all = (t.form.rules).touched(&all.iter().map(String::as_str).collect());
    among(t, all.iter().map(String::as_str))
}

/// The internal choices a write of `written` has checked again, because they follow a field it may change (ADR 035):
/// `field.choice_outdated` would tell that the hidden choice is there and does not fit.
fn choice_touches(t: &Table, written: &BTreeSet<&str>) -> BTreeSet<&'static str> {
    let moved = may_change(t, written);
    let again = t.sources.iter();
    let again = again.filter(|(_, src)| src.parents().any(|on| moved.contains(on)));
    among(t, again.map(|(f, _)| *f))
}

/// What a write of `t` checks on the row: its record rules and its overlap rule. `written` is what the write names
/// (`None` for a create, which sets every field): a rule with `on_set` runs only when the write changes one of its
/// fields (`RecordRule::applies`), so it reads nothing on a write that names none of them. Decided on the fields
/// named and those the write may change with them (`may_change`), never on the stored values: the same answer whatever
/// the row holds.
fn row_checks(t: &Table, written: Option<&BTreeSet<&str>>) -> BTreeSet<&'static str> {
    let kept = written.map(|w| changes(t, w, false));
    let written = written.map(|w| may_change(t, w));
    let asked = |r: &RecordRule, w: &Option<BTreeSet<String>>| match w {
        Some(w) if !r.on_set.is_empty() => r.on_set.iter().any(|f| w.contains(f.as_str())),
        _ => true,
    };
    // A rule only an emptied field brings in is asked of a row where that field is empty, as whoever wrote knows: it
    // reads nothing hidden there. Its value before the write does. Every change that brings the rule in empties it.
    let emptied = |r: &RecordRule, f: &str| {
        !asked(r, &kept)
            && !manifest::cel::selected(&r.require, "before").contains(f)
            && (t.clears.iter())
                .filter(|c| c.fields.iter().any(|x| r.on_set.contains(x)))
                .all(|c| c.fields.iter().any(|x| x == f))
    };
    let rules = t.record_rules.iter().filter(|r| asked(r, &written));
    // A rule with a `when` is asked on the row as written (`check_record_rules`): which rows it reads is not known here.
    let rules = rules.filter(|r| r.when.is_none());
    let mut out: BTreeSet<&'static str> = rules
        .flat_map(|r| rule_reads(t, r).into_iter().filter(|f| !emptied(r, f)))
        .collect();
    if let Some(c) = &t.conflicts {
        out.extend(among(
            t,
            [c.starts, c.ends].into_iter().chain(c.over.iter().copied()),
        ));
    }
    out
}

/// The internal fields a create of `fields` sets or checks: those it names (the caller's, and those stamped from
/// settings or copied from a parent before the insert) and, of what its record rules read, on the row or as a
/// relation's key, those the row may get unasked: every column with a default, and every one the kernel alone
/// writes. Any other is empty on the new row, as the caller knows, so a rule that reads it tells nothing
/// (k-person-rules, f-guardian-child, k-tutor-adds-pupil); a choice never copies onto an internal field (checked at
/// load). Every rule still runs, and the related reads after the insert are checked for every rule (`create_srcs`).
pub(crate) fn create_touches(t: &Table, fields: &Record) -> BTreeSet<&'static str> {
    if t.internal.is_empty() {
        return BTreeSet::new();
    }
    let mut out = among(t, fields.keys().map(String::as_str));
    let mut read = record_reads(t, t.record_rules.iter().map(|r| r.require.as_str()));
    read.retain(|f| {
        t.columns
            .iter()
            .any(|c| c.name == *f && (c.default.is_some() || c.kernel_owned))
    });
    out.extend(read);
    if let Some(c) = &t.conflicts {
        out.extend(among(
            t,
            [c.starts, c.ends].into_iter().chain(c.over.iter().copied()),
        ));
    }
    out.extend(form_touches(
        t,
        &fields.keys().map(String::as_str).collect(),
    ));
    out
}

/// The internal fields a plain update of `fields` sets or checks (its locks and the row's rules). With no field
/// given, what any plain update checks (the `edit` flag).
pub(crate) fn update_touches(t: &Table, fields: &Record) -> BTreeSet<&'static str> {
    if t.internal.is_empty() {
        return BTreeSet::new();
    }
    let written: BTreeSet<&str> = fields.keys().map(String::as_str).collect();
    let mut out = among(t, written.iter().copied());
    out.extend(record_reads(t, t.locks.iter().map(|l| l.when.as_str())));
    out.extend(choice_touches(t, &written));
    out.extend(row_checks(t, Some(&written)));
    out.extend(form_touches(t, &written));
    out
}

/// The fields among `hidden` that an update of `fields` sets or checks: [`update_touches`] for a reader to whom
/// `hidden` reads as null (a summary-only reader's, `self_edit::summary_hidden`). Only the locks the write can hit
/// count: a whole-record lock, or one over a field it may change (`command::check_locks` reads no other's `when`).
pub(crate) fn update_touches_of(
    t: &Table,
    hidden: Vec<&'static str>,
    fields: &Record,
) -> BTreeSet<&'static str> {
    let written: BTreeSet<&str> = fields.keys().map(String::as_str).collect();
    let may = t.form.rules.may_write(&written);
    let mut v = t.clone();
    v.internal = hidden;
    v.locks
        .retain(|l| l.fields.is_empty() || l.fields.iter().any(|f| may.contains(f.as_str())));
    update_touches(&v, fields)
}

/// The internal fields a command sets (the caller's `fields`, its declared `set`) or checks (its subject field,
/// guards, `set` expressions, the locks and the row's rules).
pub(crate) fn command_touches(
    t: &Table,
    c: &CommandDecl,
    fields: &Record,
) -> BTreeSet<&'static str> {
    if t.internal.is_empty() {
        return BTreeSet::new();
    }
    let mut out = update_touches(t, fields);
    // The rules a command's own writes (its `set`, its lifecycle field) bring in.
    out.extend(row_checks(t, Some(&command_writes(t, c, fields))));
    out.extend(form_touches(t, &command_writes(t, c, fields)));
    out.extend(choice_touches(t, &command_writes(t, c, fields)));
    out.extend(among(t, c.set.keys().map(String::as_str)));
    // A required field is read (whether it holds a value).
    out.extend(among(t, c.requires.iter().map(String::as_str)));
    // ... and so are a conditional requirement's fields and the fields its condition reads.
    out.extend(among(
        t,
        c.requires_when
            .iter()
            .flat_map(|w| w.fields.iter().chain(w.when_in.keys()))
            .chain(c.given_by.values())
            .map(String::as_str),
    ));
    out.extend(among(t, c.subject_field.iter().map(String::as_str)));
    out.extend(among(t, c.honours.iter().map(|h| h.who.as_str())));
    out.extend(record_reads(
        t,
        c.guards
            .iter()
            .map(|g| g.require.as_str())
            .chain(crate::command::only_ifs(c))
            .chain(c.set.values().map(String::as_str)),
    ));
    out
}

/// The trail actions that may set an internal field of `t`: each command whose `set` or caller `fields` name one, and
/// `update` when
/// the update list names one (or is open: `None`). A reader without `view_internal` sees none of their history entries.
pub(crate) fn actions_setting_internal(t: &Table) -> BTreeSet<&str> {
    let mut out = BTreeSet::new();
    if t.internal.is_empty() {
        return out;
    }
    for (name, c) in &t.commands {
        let sets = c.set.keys().chain(c.fields.iter()).map(String::as_str);
        // ... and the fields the write may change with them.
        let sets = may_change(
            t,
            &sets
                .chain(t.lifecycle.iter().map(|l| l.field.as_str()))
                .collect(),
        );
        if !among(t, sets.iter().map(String::as_str)).is_empty() {
            out.insert(name.as_str());
        }
    }
    // A follower's own entry (ADR 046) tells when an internal copy moved.
    if (t.follows.iter()).any(|e| !among(t, e.decl.fields.keys().map(String::as_str)).is_empty()) {
        out.insert(crate::follows::FOLLOW);
    }
    let update_sets = match &t.update_fields {
        Some(fs) => {
            let sets = fs.iter().map(String::as_str).collect();
            let sets = may_change(t, &sets);
            !among(t, sets.iter().map(String::as_str)).is_empty()
        }
        None => true,
    };
    if update_sets {
        out.insert("update");
    }
    out
}

/// The fields a command writes: the caller's `fields`, its `set`, the files it empties and the lifecycle field.
pub(crate) fn command_writes<'a>(
    t: &'a Table,
    c: &'a CommandDecl,
    fields: &'a Record,
) -> BTreeSet<&'a str> {
    fields
        .keys()
        .chain(c.set.keys())
        .chain(&c.clears_files)
        .map(String::as_str)
        .chain(t.lifecycle.as_ref().map(|l| l.field.as_str()))
        .collect()
}

/// The fields a plain update may write: its declared list, or every column.
pub(crate) fn update_writes(t: &Table) -> BTreeSet<&str> {
    match &t.update_fields {
        Some(fs) => fs.iter().map(String::as_str).collect(),
        None => t.columns.iter().map(|c| c.name).collect(),
    }
}

/// The expressions a plain update checks: its locks and the row's rules.
pub(crate) fn update_srcs(t: &Table) -> Vec<&str> {
    t.locks
        .iter()
        .map(|l| l.when.as_str())
        .chain(t.record_rules.iter().map(|r| r.require.as_str()))
        .collect()
}

/// The expressions a command checks: its guards and `set` expressions, the locks and the row's rules.
pub(crate) fn command_srcs<'a>(t: &'a Table, c: &'a CommandDecl) -> Vec<&'a str> {
    let mut out = update_srcs(t);
    out.extend(c.guards.iter().map(|g| g.require.as_str()));
    out.extend(crate::command::only_ifs(c));
    out.extend(c.set.values().map(String::as_str));
    out
}

/// The expressions a create checks: the row's rules, every one (each runs on a create, `RecordRule::applies`).
pub(crate) fn create_srcs(t: &Table) -> Vec<&str> {
    t.record_rules.iter().map(|r| r.require.as_str()).collect()
}

/// The internal fields of unique indexes that name one of `written` and an internal field: a duplicate on such an
/// index tells what the internal field holds on another row.
pub(crate) fn unique_internal<'a>(
    t: &Table,
    written: impl Iterator<Item = &'a str>,
) -> BTreeSet<&'static str> {
    let written: BTreeSet<&str> = written.collect();
    let mut out = BTreeSet::new();
    for ix in t.indexes.iter().filter(|ix| ix.unique) {
        let cols: Vec<&str> = ix
            .columns
            .iter()
            .map(|c| c.trim_end_matches(" DESC"))
            .collect();
        let internal: Vec<&'static str> = t
            .internal
            .iter()
            .copied()
            .filter(|f| cols.contains(f))
            .collect();
        if !internal.is_empty() && cols.iter().any(|c| written.contains(c)) {
            out.extend(internal);
        }
    }
    out
}

/// The columns of unique indexes that name an internal field (the tenant column aside): whether a write of one meets
/// a duplicate tells what the internal field holds on another row.
pub(crate) fn unique_internal_columns(t: &Table) -> BTreeSet<&'static str> {
    let mut out = BTreeSet::new();
    for ix in t.indexes.iter().filter(|ix| ix.unique) {
        let cols: Vec<&'static str> = ix
            .columns
            .iter()
            .map(|c| c.trim_end_matches(" DESC"))
            .collect();
        if cols.iter().any(|c| t.internal.contains(c)) {
            out.extend(cols.into_iter().filter(|c| *c != "tenant_id"));
        }
    }
    out
}

/// The internal fields of `t` that the invariant rules of its dependents read through their relation to it, where
/// the write sets a field those rules read there (or the relation's key): such a write has the rules checked again
/// on the dependents' rows, answering from the internal fields. A write that changes none of what they read leaves
/// them holding, whatever the fields hold. `written`: the fields the write sets; those it may change with them count
/// too (`may_change`).
pub(crate) fn dependent_reads(
    cat: &crate::catalog::Catalog,
    t: &Table,
    written: &BTreeSet<&str>,
) -> Result<BTreeSet<&'static str>, KernelError> {
    let mut out = BTreeSet::new();
    if t.internal.is_empty() {
        return Ok(out);
    }
    let written = may_change(t, written);
    for d in &t.rule_dependents {
        let dt = cat
            .table(d.table)
            .ok_or_else(|| KernelError::Config(format!("no table {}", d.table)))?;
        for r in dt
            .record_rules
            .iter()
            .filter(|r| r.asked_through(&d.relation))
        {
            let mut read: BTreeSet<&str> = BTreeSet::from([d.to]);
            let mut whole = false;
            let paths = manifest::cel::selected_paths(&r.require, "related");
            for (name, field) in &paths {
                if *name != d.relation {
                    continue;
                }
                match field {
                    Some(f) => {
                        read.insert(f.as_str());
                    }
                    None => whole = true,
                }
            }
            if !(whole || written.iter().any(|w| read.contains(w.as_str()))) {
                continue;
            }
            out.extend(
                t.internal
                    .iter()
                    .copied()
                    .filter(|i| whole || read.contains(i)),
            );
        }
    }
    Ok(out)
}

/// A write by a caller who may not see the record's internal fields (`shown` false) is refused (`field.hidden`,
/// 403) when it sets one of them or one of its checks reads one: the same answer whatever they hold, given before
/// any check that reads them (no lock, guard or rule answers from a hidden value).
pub(crate) fn refuse_hidden<S: Into<String>>(
    shown: bool,
    touched: impl IntoIterator<Item = S>,
) -> Result<(), KernelError> {
    if shown {
        return Ok(());
    }
    match Reason::gather(
        touched
            .into_iter()
            .map(|f| Reason::new("field.hidden").with("field", f.into()))
            .collect::<Vec<_>>(),
    ) {
        Some(r) => Err(KernelError::Refused(r)),
        None => Ok(()),
    }
}

impl Kernel {
    /// May the caller see the internal fields of record `id` (`view_internal` on it)? Always, for a table without
    /// any. One answer per record: it never depends on what the fields hold.
    pub(crate) async fn internal_shown(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
    ) -> Result<bool, KernelError> {
        Ok(self
            .internal_shown_of(s, ctx, t, &[id])
            .await?
            .contains(&id))
    }

    /// The records among `ids` whose internal fields the caller may see (all of them for a table without any).
    pub(crate) async fn internal_shown_of(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        ids: &[Uuid],
    ) -> Result<BTreeSet<Uuid>, KernelError> {
        if t.internal.is_empty() {
            return Ok(ids.iter().copied().collect());
        }
        Ok(match self.residual(s, ctx, t, "view_internal")? {
            Residual::Always => ids.iter().copied().collect(),
            Residual::Never => BTreeSet::new(),
            r => {
                s.tx.query(&query::ids_matching(t, ctx.tenant, ids, &r)?)
                    .await?
                    .iter()
                    .map(|row| row.get::<_, Uuid>(0))
                    .collect()
            }
        })
    }

    /// The internal fields of related records that `srcs` read (`related.<rel>.<field>`, or a relation used whole;
    /// a relation's own key `to` is never internal, checked at load) on `row`, where the caller may not
    /// `view_internal` a record the check reads: each as `<rel>.<field>`. A write whose checks read one is refused
    /// `field.hidden` before they run, and its flag is off: the answer depends on the caller's grants, never on what
    /// the fields hold. Through a relation read with the caller's rights, a record they cannot see is "not found"
    /// here as everywhere (the relation's own read refuses it, the same as a missing one); through one read with the
    /// kernel's rights (`read: kernel`, a fixed parent link), every linked record counts (ADR 004 field masks).
    pub(crate) async fn related_hidden(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        row: &Record,
        srcs: Vec<&str>,
    ) -> Result<BTreeSet<String>, KernelError> {
        let mut out = BTreeSet::new();
        if t.relations.is_empty() {
            return Ok(out);
        }
        let mut read: std::collections::BTreeMap<String, BTreeSet<&'static str>> =
            Default::default();
        for (name, field) in srcs
            .iter()
            .flat_map(|src| manifest::cel::selected_paths(src, "related"))
        {
            let Some(rel) = t.relations.get(&name) else {
                continue;
            };
            let target = self.internal(rel.table)?;
            let fields: Vec<&'static str> = match &field {
                Some(f) => target.internal.iter().copied().filter(|i| i == f).collect(),
                None => target.internal.clone(),
            };
            if !fields.is_empty() {
                read.entry(name).or_default().extend(fields);
            }
        }
        for (name, fields) in read {
            let rel = &t.relations[&name];
            let target = self.internal(rel.table)?;
            // Which related records the checks read: under the caller's view for a relation read with the
            // caller's rights (one they cannot see is not found, and the relation's own read refuses it), every
            // record for one read with the kernel's rights (`read: kernel`): the check reads it whether the caller
            // sees it or not, so its internal fields are hidden from a caller who cannot see it either.
            let lookup = if rel.kernel_read {
                Residual::Always
            } else {
                match &target.access {
                    Some(_) => self.residual(s, ctx, target, "view")?,
                    None => Residual::Never,
                }
            };
            let shown = if lookup == Residual::Never
                || self.residual(s, ctx, target, "view_internal")? == Residual::Always
            {
                true
            } else {
                let mut ids = vec![];
                for q in self.relation_lookups(s, ctx, rel, row, true).await? {
                    let q = q.limit(self.limits.related + 1);
                    for r in
                        s.tx.query(&query::select_list(
                            target,
                            ctx.tenant,
                            &q,
                            &lookup,
                            self.limits.list,
                        )?)
                        .await?
                        .iter()
                    {
                        if let Some(Value::Uuid(id)) =
                            crate::db::decode(target, r)?.get(target.id_column)
                        {
                            ids.push(*id);
                        }
                    }
                }
                let seen = self.internal_shown_of(s, ctx, target, &ids).await?;
                ids.iter().all(|id| seen.contains(id))
            };
            if shown {
                continue;
            }
            out.extend(fields.into_iter().map(|f| format!("{name}.{f}")));
        }
        Ok(out)
    }

    /// May the caller `view_internal` every row of `t` in their tenant? Decided from the grant alone.
    pub(crate) fn internal_everywhere(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<bool, KernelError> {
        if t.internal.is_empty() {
            return Ok(true);
        }
        Ok(match self.residual(s, ctx, t, "view_internal")? {
            Residual::Always => true,
            Residual::Never => false,
            r => r.covers_tenant(&ctx.tenant.0.to_string()),
        })
    }

    /// A write of a column of a unique index that names an internal field: whether it meets a duplicate tells what
    /// that field holds on another row, so a caller who may not `view_internal` every row of `t` is refused
    /// `field.hidden` before the statement runs, duplicate or not (`written`: the columns the write sets).
    pub(crate) fn refuse_unique_internal<'a>(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        written: impl Iterator<Item = &'a str>,
    ) -> Result<(), KernelError> {
        let fields = unique_internal(t, written);
        if fields.is_empty() {
            return Ok(());
        }
        refuse_hidden(self.internal_everywhere(s, ctx, t)?, fields)
    }

    /// See [`dependent_reads`].
    pub(crate) fn dependent_reads(
        &self,
        t: &Table,
        written: &BTreeSet<&str>,
    ) -> Result<BTreeSet<&'static str>, KernelError> {
        dependent_reads(&self.catalog, t, written)
    }

    /// A write's answer as its caller may read it: each internal field null unless a read of the row as written shows it to
    /// them (create, update, command, their previews and a unit of work's results).
    pub(crate) async fn mask_answer(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        mut rec: Record,
    ) -> Result<Record, KernelError> {
        if t.internal.is_empty() {
            return Ok(rec);
        }
        let id = match rec.get(t.id_column) {
            Some(Value::Uuid(id)) => Some(*id),
            _ => None,
        };
        let views = self.internal_views(s, ctx, t)?;
        // One question for the fields read alike.
        let mut known: Vec<(Residual, bool)> = vec![];
        for f in &t.internal {
            let Some(v) = rec.get_mut(*f) else {
                continue;
            };
            let view = views.of(t, f);
            let shown = match (known.iter().find(|(r, _)| *r == view), id) {
                (Some((_, shown)), _) => *shown,
                (None, None) => false,
                (None, Some(id)) => {
                    let row = query::ids_matching(t, ctx.tenant, &[id], &view)?;
                    let shown = !s.tx.query(&row).await?.is_empty();
                    known.push((view, shown));
                    shown
                }
            };
            if !shown {
                *v = Value::Null;
            }
        }
        self.with_tenant_fields(s, ctx, t, std::slice::from_mut(&mut rec))
            .await?;
        Ok(rec)
    }
}

/// What a reader reads of `t` (G41 `access.summary`): `full`, the rows whose every field they read (`view`);
/// `summary_only`, whether some rows may be theirs to read as a summary only. Then the rows they list and read are
/// [`Kernel::summary_rows`], every field outside the summary is masked to `full`, and a filter, sort, search or group
/// on one is refused (see [`summary_terms`]), or answers from `full` alone ([`ReadView::refuses`]).
pub(crate) struct ReadView {
    pub full: Residual,
    pub summary_only: bool,
}

impl ReadView {
    /// Whether a list of `t` refuses this reader a field outside the summary. Not where the blueprint sets the summary
    /// rows aside for it (`access.summary_beside`) and the reader reads some rows in full.
    pub(crate) fn refuses(&self, t: &Table) -> bool {
        self.summary_only && !(t.summary_beside && self.full != Residual::Never)
    }
}

/// The fields of a filter tree (the first segment of each term's field).
fn filter_fields<'a>(f: &'a crate::filter::Filter, out: &mut Vec<&'a str>) {
    match f {
        crate::filter::Filter::All(xs) | crate::filter::Filter::Any(xs) => {
            xs.iter().for_each(|x| filter_fields(x, out))
        }
        crate::filter::Filter::Term(t) => out.push(t.field.split('.').next().unwrap_or("")),
    }
}

/// Whether a label of `t` (its display, or the copied `field`) shows summary fields only (G41): every placeholder of
/// the display, or the field, is in `access.summary`.
pub(crate) fn summary_shows(t: &Table, field: Option<&str>) -> bool {
    if t.summary.is_empty() {
        return false;
    }
    match field {
        Some(f) => t.summary.contains(&f),
        None => t.display.as_deref().is_some_and(|d| {
            d.split('{')
                .skip(1)
                .filter_map(|p| p.split('}').next())
                .all(|f| t.summary.contains(&f))
        }),
    }
}

/// For a reader who may read some rows of `t` as a summary only: every field a list filters, sorts, searches or
/// groups on is a summary field, else `list.summary_only` (422, before any read: the answer depends on the reader's
/// grants only, never on what the rows hold).
pub(crate) fn summary_terms<'a>(
    t: &Table,
    filters: &'a [crate::filter::Filter],
    others: impl Iterator<Item = &'a str>,
) -> Result<(), KernelError> {
    let mut fields = vec![];
    filters.iter().for_each(|f| filter_fields(f, &mut fields));
    for f in fields.into_iter().chain(others) {
        if f != t.id_column && !t.summary.contains(&f) {
            return Err(KernelError::Invalid(
                Reason::new("list.summary_only").with("field", f),
            ));
        }
    }
    Ok(())
}

impl Kernel {
    /// See [`ReadView`].
    pub(crate) fn read_view(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<ReadView, KernelError> {
        let full = self.residual(s, ctx, t, "view")?;
        let summary = if t.summary.is_empty() || full == Residual::Always {
            Residual::Never
        } else {
            self.residual(s, ctx, t, "view_summary")?
        };
        Ok(ReadView {
            summary_only: summary != Residual::Never,
            full,
        })
    }

    /// Not found unless the reader reads record `id` of `t` in full (`view`), not as a summary only (G41): for what
    /// a summary does not hold, a record's history first. Call after the record's own read.
    pub(crate) async fn read_in_full(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
    ) -> Result<(), KernelError> {
        let rv = self.read_view(s, ctx, t)?;
        if !rv.summary_only || rv.full == Residual::Always {
            return Ok(());
        }
        if rv.full == Residual::Never
            || s.tx
                .query(&query::select_by_id(t, ctx.tenant, id, &rv.full)?)
                .await?
                .is_empty()
        {
            return Err(KernelError::NotFound);
        }
        Ok(())
    }

    /// `view` widened to the rows the reader may read as a summary (G41): `view` OR `view_summary`, where `t`
    /// declares a summary; `view` otherwise.
    pub(crate) fn summary_rows(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        view: Residual,
    ) -> Result<Residual, KernelError> {
        if t.summary.is_empty() || view == Residual::Always {
            return Ok(view);
        }
        Ok(crate::access::either(
            view,
            self.residual(s, ctx, t, "view_summary")?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Catalog;

    fn written<'a>(fs: &[&'a str]) -> BTreeSet<&'a str> {
        fs.iter().copied().collect()
    }

    /// A score row's rule reads its section's report, site and author: a section write that sets one of them has
    /// the rule checked again, reading the author (internal); a write of the text does not.
    #[test]
    fn dependent_rules_count_where_the_write_changes_what_they_read() {
        let cat = Catalog::builtin();
        let t = cat.table("report_sections").unwrap();
        assert_eq!(
            dependent_reads(&cat, t, &written(&["report_id"])).unwrap(),
            BTreeSet::from(["author_id"])
        );
        assert_eq!(
            dependent_reads(&cat, t, &written(&["author_id"])).unwrap(),
            BTreeSet::from(["author_id"])
        );
        assert!(
            dependent_reads(&cat, t, &written(&["summary", "status"]))
                .unwrap()
                .is_empty()
        );
    }

    /// The pack's `text` at `path` without its own cascade onto report sections, which may not meet a rule patched there.
    fn without_roster(path: &str, text: &str) -> String {
        let cascade = |l: &str| {
            path == "packs/tutoring/blueprints/participation.yaml"
                && (l.contains("run: reopen_for_roster") || l.contains("  sections: {"))
        };
        text.split_inclusive('\n').filter(|l| !cascade(l)).collect()
    }

    /// A check reading `related.<rel>` reads which record the relation's key finds: an internal key is an
    /// internal read (a patched pack: a section's report link made internal; its rule reads `related.report`).
    #[test]
    fn a_relation_keyed_by_an_internal_field_is_an_internal_read() {
        let src = manifest::tutoring_sources();
        const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
        let files: Vec<(&str, String)> = src
            .files
            .iter()
            .map(|(p, text)| {
                let mut text = without_roster(p, text);
                if *p == SECTION {
                    text = text.replacen(
                        "  internal: [author_id, handed_in_by, returned_reason, returned_at, reminded_at, summary, progress, homework, next_steps, subject, rating_overall, rating_attention, rating_engagement, rating_participation, rating_understanding, rating_focus, rating_motivation, rating_autonomy, activities, activities_other, confidential_note, cross_curricular, coordinator_observation, subject_1_id, subject_2_id, subject_3_id, feeling, feeling_id, feeling_label, feeling_code, activity_ids, activity_labels, comment, occurrence_kind, occurrence_mode]\n",
                        "  internal: [author_id, handed_in_by, returned_reason, returned_at, reminded_at, summary, progress, homework, next_steps, subject, rating_overall, rating_attention, rating_engagement, rating_participation, rating_understanding, rating_focus, rating_motivation, rating_autonomy, activities, activities_other, confidential_note, cross_curricular, coordinator_observation, subject_1_id, subject_2_id, subject_3_id, feeling, feeling_id, feeling_label, feeling_code, activity_ids, activity_labels, comment, occurrence_kind, occurrence_mode, report_id]\n",
                        1,
                    );
                }
                (*p, text)
            })
            .collect();
        let m = manifest::Manifest::from_sources(&manifest::Sources {
            files: files.iter().map(|(p, t)| (*p, t.as_str())).collect(),
        })
        .expect("patched pack");
        let cat = Catalog::from_manifest(&m);
        let t = cat.table("report_sections").unwrap();
        assert!(
            update_touches(t, &Record::new()).contains("report_id"),
            "a lock or rule through an internal key is not counted"
        );
    }

    /// A person's exit reason follows their kind and modes: who may not read it may not change those either, whatever
    /// it holds (k-exit-reason-labels). A create that names no reason is not concerned: there is none.
    #[test]
    fn a_hidden_choice_counts_where_the_write_changes_what_it_follows() {
        let cat = Catalog::builtin();
        let t = cat.table("individuals").unwrap();
        let write = |f: &str| Record::from([(f.to_string(), Value::Null)]);
        let counted = |f: &str| update_touches(t, &write(f)).contains("exit_reason_id");
        assert!(
            counted("modes") && counted("kind"),
            "HIDDEN CHOICE: a parent's change asks it again"
        );
        assert!(!counted("first_name"));
        assert!(!create_touches(t, &write("modes")).contains("exit_reason_id"));
        // A command that sets the parent itself.
        let mut c = t.commands.values().next().unwrap().clone();
        c.set = [("modes".to_string(), "null".to_string())].into();
        assert!(
            command_touches(t, &c, &Record::new()).contains("exit_reason_id"),
            "HIDDEN CHOICE BY COMMAND: a parent a command sets asks it again"
        );
    }

    /// The condition of what a command asks (`only_if`) is a check like a guard: an internal field it reads counts.
    #[test]
    fn a_command_asking_by_an_internal_field_reads_it() {
        let cat = Catalog::builtin();
        let t = cat.table("report_sections").unwrap();
        let touched = |only_if: &str| {
            let c: CommandDecl = serde_yaml_ng::from_str(&format!(
                "label: x\nfrom: [submitted]\nto: submitted\nby: [user]\nrequires_when:\n  - {{ when: {{ status: [submitted] }}, fields: [advice_to_pupil]{only_if} }}\n"
            ))
            .unwrap();
            command_touches(t, &c, &Record::new()).contains("homework")
        };
        assert!(!touched(""));
        assert!(
            touched(", only_if: \"record.homework != 'x'\""),
            "ONLY IF reads an internal field"
        );
    }

    /// A rule asked again when a related record changes (`also_on`) reads that record's internal fields then, as an
    /// invariant does: the write of someone who may not see them is refused before the rule answers.
    #[test]
    fn a_rule_asked_again_reads_the_internal_fields_of_the_record_written() {
        let mut m = manifest::tutoring().clone();
        let b = m.blueprints.iter_mut().find(|b| b.entity == "occurrence");
        b.and_then(|b| b.access.as_mut())
            .unwrap()
            .internal
            .push("kind".into());
        let cat = Catalog::from_manifest(&m);
        let t = cat.table("occurrences").unwrap();
        let read = |f: &str| dependent_reads(&cat, t, &BTreeSet::from([f])).unwrap();
        assert!(
            read("starts_at").contains("kind"),
            "ASKED AGAIN FROM A HIDDEN FIELD"
        );
        assert!(!read("title").contains("kind"), "a write it does not read");
    }

    /// Coming back empties the exit reason and has its rule asked again, of an empty reason: whoever does not see the
    /// reason still changes a status. A rule that reads what it was, or another hidden field, counts.
    #[test]
    fn a_rule_asked_of_an_emptied_field_reads_nothing_hidden() {
        let cat = Catalog::from_manifest(manifest::tutoring());
        let t = cat.table("individuals").unwrap();
        let status = BTreeSet::from(["status"]);
        let checks = |t: &Table| row_checks(t, Some(&status));
        assert!(checks(t).is_empty(), "A STATUS READS THE EXIT REASON");
        let with = |require: &str| {
            let mut t = t.clone();
            let r = t.record_rules.iter_mut();
            let r = r
                .filter(|r| r.refused == "individual.exit_comment_missing")
                .last()
                .unwrap();
            r.require = require.into();
            t
        };
        let was = with("before.exit_reason == null || record.exit_reason_id != null");
        assert!(
            checks(&was).contains("exit_reason"),
            "WHAT IT WAS IS READ UNSEEN"
        );
        let other = with("record.exit_reason_id == null || record.notes != null");
        assert!(
            checks(&other).contains("notes"),
            "ANOTHER FIELD READ UNSEEN"
        );
    }

    /// What a change empties (`clears`) moves with the fields its condition reads: known from the names alone.
    #[test]
    fn a_change_moves_the_fields_it_empties() {
        let cat = Catalog::from_manifest(manifest::tutoring());
        let t = cat.table("individuals").unwrap();
        let moved = |f: &str| may_change(t, &BTreeSet::from([f]));
        assert!(moved("status").contains("exit_reason"), "EMPTIED UNSEEN");
        assert!(
            !moved("city").contains("exit_reason"),
            "a write that empties nothing"
        );
    }

    /// An `on_set` rule runs only on a write that changes one of its fields (`RecordRule::applies`), so it reads its
    /// internal fields only then: a write naming none of them is not refused for what the rule would read, one naming
    /// one is (a patched pack: a rule set off by `advice_to_pupil` reads it and the internal `summary`).
    #[test]
    fn an_on_set_rule_reads_only_on_the_writes_that_set_its_fields() {
        let src = manifest::tutoring_sources();
        const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
        let files: Vec<(&str, String)> = src
            .files
            .iter()
            .map(|(p, text)| {
                let mut text = without_roster(p, text);
                if *p == SECTION {
                    text = text.replacen(
                        "# Handed in or validated:",
                        "  - { require: \"record.advice_to_pupil == 'y' || record.summary != 'x'\", refused: report_section.subject_invalid, on_set: [advice_to_pupil] }\n  - { require: \"record.status == 'y' || record.homework != 'x'\", refused: report_section.subject_invalid, on_set: [status] }\n# Handed in or validated:",
                        1,
                    );
                }
                (*p, text)
            })
            .collect();
        let m = manifest::Manifest::from_sources(&manifest::Sources {
            files: files.iter().map(|(p, t)| (*p, t.as_str())).collect(),
        })
        .expect("patched pack");
        let cat = Catalog::from_manifest(&m);
        let t = cat.table("report_sections").unwrap();
        let write = |f: &str| {
            let mut r = Record::new();
            r.insert(f.into(), Value::Null);
            r
        };
        assert!(
            update_touches(t, &write("advice_to_pupil")).contains("summary"),
            "an on_set rule reads its fields when the write names one"
        );
        assert!(
            !update_touches(t, &write("message_to_pupil")).contains("summary"),
            "an on_set rule reads nothing on a write that names none of its fields"
        );
        // A create leaves the field empty unless it gives it a value: then the rule tells nothing.
        assert!(
            !create_touches(t, &write("advice_to_pupil")).contains("summary"),
            "a create reads nothing of a field it leaves empty"
        );
        // A command's own writes (its lifecycle field) bring in the rules set off by them.
        let hand_in = &t.commands["hand_in"];
        assert!(
            !update_touches(t, &Record::new()).contains("homework"),
            "a plain update names no lifecycle field"
        );
        assert!(
            command_touches(t, hand_in, &Record::new()).contains("homework"),
            "a command's lifecycle write brings in its on_set rules"
        );
    }

    /// What a create's rules read of the internal fields counts where the new row holds a value the caller may not know:
    /// a default (`gender`; `homework`, read by a rule with `on_set`), or that only the kernel writes (`phone_proven_at`). A
    /// field it leaves empty (`city`) tells nothing, whatever rule reads it (a patched pack).
    #[test]
    fn a_create_reads_only_the_fields_it_gives_a_value() {
        const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
        const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
        let src = manifest::tutoring_sources();
        let files: Vec<(&str, String)> = src
            .files
            .iter()
            .map(|(p, text)| {
                let mut text = without_roster(p, text);
                if *p == PERSON {
                    for (from, to) in [
                        ("{ name: gender, type: text, nullable: true,", "{ name: gender, type: text, default: female,"),
                        ("\nrules:\n", "\nrules:\n  - { require: \"record.gender != 'x' || record.city != 'x' || record.phone_proven_at == null\", refused: individual.birth_date_out_of_range }\n"),
                    ] {
                        assert_eq!(text.matches(from).count(), 1, "{from}");
                        text = text.replacen(from, to, 1);
                    }
                }
                if *p == SECTION {
                    for (from, to) in [
                        ("{ name: homework, type: text, nullable: true,", "{ name: homework, type: text, default: none,"),
                        ("\nrules:\n", "\nrules:\n  - { require: \"record.homework != 'x'\", refused: report_section.subject_invalid, on_set: [advice_to_pupil] }\n"),
                    ] {
                        assert_eq!(text.matches(from).count(), 1, "{from}");
                        text = text.replacen(from, to, 1);
                    }
                }
                (*p, text)
            })
            .collect();
        let m = manifest::Manifest::from_sources(&manifest::Sources {
            files: files.iter().map(|(p, t)| (*p, t.as_str())).collect(),
        })
        .expect("patched pack");
        let cat = Catalog::from_manifest(&m);
        let t = cat.table("individuals").unwrap();
        let bare = create_touches(t, &Record::from([("first_name".into(), Value::Null)]));
        assert!(
            bare.contains("gender"),
            "a create reads a default it did not send"
        );
        assert!(
            !bare.contains("city"),
            "a create reads a field it leaves empty"
        );
        assert!(
            bare.contains("phone_proven_at"),
            "a create reads what only the kernel writes"
        );
        let t = cat.table("report_sections").unwrap();
        let bare = create_touches(t, &Record::new());
        assert!(
            bare.contains("homework"),
            "a create reads a default through a rule with on_set"
        );
    }

    /// A form rule (ADR 033) that a command's own write decides again counts as read, and the internal field it may
    /// clear as written: the command is refused to who may not see it, and its history is not theirs either.
    #[test]
    fn what_a_form_rule_may_clear_counts_as_written() {
        const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
        const RULES: &str = "\nform_rules:\n  - { id: a, fields: [homework], visible: \"record.status != 'validated'\" }\n  - { id: b, fields: [next_steps], visible: \"record.advice_to_pupil != 'x'\" }\nrelations:\n";
        let files: Vec<(&str, String)> = manifest::tutoring_sources()
            .files
            .iter()
            .map(|(p, text)| match *p == SECTION {
                true => (*p, text.replacen("\nrelations:\n", RULES, 1)),
                // The rule makes validating clear a hidden field, so no automation may tell of it (refused at load).
                false => {
                    let validated =
                        "state_entered: { entity: report_section, states: [validated] }";
                    let text = without_roster(p, text)
                        .replace(validated, "record_created: { entity: report_section }");
                    (*p, text)
                }
            })
            .collect();
        let m = manifest::Manifest::from_sources(&manifest::Sources {
            files: files.iter().map(|(p, t)| (*p, t.as_str())).collect(),
        })
        .expect("patched pack");
        let (cat, plain) = (Catalog::from_manifest(&m), Catalog::builtin());
        // An update list without an internal field of its own.
        let table = |c: &Catalog| {
            let mut t = c.table("report_sections").unwrap().clone();
            t.update_fields = Some(vec!["advice_to_pupil".into()]);
            t
        };
        let (t, plain) = (table(&cat), table(&plain));
        let before = actions_setting_internal(&plain);
        assert!(!before.contains("approve") && !before.contains("update"));
        let approve = |t: &Table| command_touches(t, &t.commands["approve"], &Record::new());
        assert!(!approve(&plain).contains("homework"));
        assert!(
            approve(&t).contains("homework"),
            "FORM MASK OF A COMMAND: a rule its state decides is not counted"
        );
        let after = actions_setting_internal(&t);
        assert!(
            after.contains("approve"),
            "FORM HIDDEN COMMAND: it clears an internal field and its history tells"
        );
        assert!(
            after.contains("update"),
            "FORM HIDDEN UPDATE: it clears an internal field and its history tells"
        );
    }

    /// The checks a cleared field sets off count like those of a field the write names: a record rule's (`on_set`) and
    /// a dependent's, whichever write clears it. Without the form rule none of them runs, so none counts.
    #[test]
    fn the_checks_of_a_field_a_form_rule_clears_count() {
        const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
        const SCORE: &str = "packs/tutoring/blueprints/report_score.yaml";
        const FORM: &str = "\nform_rules:\n  - { id: a, fields: [advice_to_pupil], visible: \"record.status != 'validated' && record.message_to_pupil != 'x'\" }\nrelations:\n";
        const RULE: &str = "  - { require: \"record.homework != 'x'\", refused: report_section.subject_invalid, on_set: [advice_to_pupil] }\n# Handed in or validated:";
        const READS: &str =
            "related.section.advice_to_pupil != 'x' && related.section.site_id == record.site_id";
        let catalog = |form: bool| {
            let files: Vec<(&str, String)> = manifest::tutoring_sources()
                .files
                .iter()
                .map(|(p, text)| {
                    let mut text = without_roster(p, text);
                    if *p == SECTION {
                        text = text.replacen("# Handed in or validated:", RULE, 1);
                        if form {
                            text = text.replacen("\nrelations:\n", FORM, 1);
                        }
                    }
                    if *p == SCORE {
                        text = text.replacen("related.section.site_id == record.site_id", READS, 1);
                    }
                    (*p, text)
                })
                .collect();
            let m = manifest::Manifest::from_sources(&manifest::Sources {
                files: files.iter().map(|(p, t)| (*p, t.as_str())).collect(),
            })
            .expect("patched pack");
            Catalog::from_manifest(&m)
        };
        let write = Record::from([("message_to_pupil".to_string(), Value::Null)]);
        for form in [false, true] {
            let cat = catalog(form);
            let t = cat.table("report_sections").unwrap();
            assert_eq!(
                update_touches(t, &write).contains("homework"),
                form,
                "FORM MASK UPDATE RULE: a rule set off by a cleared field is not counted"
            );
            let approve = command_touches(t, &t.commands["approve"], &Record::new());
            assert_eq!(
                approve.contains("homework"),
                form,
                "FORM MASK COMMAND RULE: a rule set off by a command's cleared field is not counted"
            );
            let read = dependent_reads(&cat, t, &written(&["message_to_pupil"])).unwrap();
            assert_eq!(
                read.contains("author_id"),
                form,
                "FORM MASK DEPENDENT: a dependent's rule set off by a cleared field is not counted"
            );
        }
    }

    /// A grant naming the tenant only (the module's principal, a manager) covers every row of the tenant; a scoped
    /// one (a coordinator's sites) does not, nor does another tenant's.
    #[test]
    fn a_grant_naming_the_tenant_only_covers_every_row() {
        use crate::access::{AccessEngine, PrincipalInfo};
        use kernel_api::{ActorId, TenantId};
        let cat = Catalog::builtin();
        let eng = AccessEngine::builtin().unwrap();
        let t = cat.table("report_sections").unwrap();
        let tenant = TenantId(uuid::Uuid::new_v4());
        let grant = |roles: &[&str], scope: Vec<uuid::Uuid>| {
            let p = PrincipalInfo {
                roles: roles.iter().map(|s| s.to_string()).collect(),
                scopes: roles
                    .iter()
                    .map(|r| (r.to_string(), scope.clone()))
                    .collect(),
                children: Default::default(),
                units: Default::default(),
                paired: Default::default(),
                ..Default::default()
            };
            eng.residual(
                t.access.as_ref().unwrap(),
                tenant,
                ActorId(uuid::Uuid::new_v4()),
                &p,
                "view_internal",
                0,
            )
            .unwrap()
        };
        let me = tenant.0.to_string();
        for roles in [&["system_flow"][..], &["manager"][..]] {
            assert!(
                grant(roles, vec![]).covers_tenant(&me),
                "a tenant-wide grant does not cover every row: {roles:?}"
            );
        }
        let scoped = grant(&["coordinator"], vec![uuid::Uuid::new_v4()]);
        assert!(!scoped.covers_tenant(&me), "a site grant covers the tenant");
        assert!(
            !grant(&["manager"], vec![]).covers_tenant(&uuid::Uuid::new_v4().to_string()),
            "a grant covers another tenant"
        );
    }
}
