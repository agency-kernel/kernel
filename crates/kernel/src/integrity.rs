//! Record rules and optimistic concurrency (planning steps 3b and 3c), applied in the kernel's create, update and
//! command paths, so every writer through `Records` (routes, modules, batches, dry runs, flows, timers) passes
//! them. Nothing here names an entity, a field or a state.
//!
//! - **Record rules** (blueprint `rules`): CEL predicates over the row as written (defaults and `set` fields
//!   included) and its relations, read under the caller's view rule. True-only: an error refuses the write.
//! - **Versions** (GT13): every record has a kernel-owned `version`, 1 at create and one more on every update and
//!   command. A plain update must carry the version it was computed from, and so must a command that carries
//!   fields of its own; a command without fields may carry one. A version that is not the stored one refuses the
//!   write with 409 `record.stale` (checked on the row locked `FOR UPDATE`, so two writers holding the same version
//!   give one success and one refusal).
use std::collections::BTreeSet;

use kernel_api::{Dir, ListQuery, Op, Reason, Record, RequestCtx, Value};
use uuid::Uuid;

use crate::access::Residual;
use crate::catalog::{RecordRule, Table};
use crate::error::refused;
use crate::{Kernel, KernelError, Session, command, db, query};

/// Every rule that does not hold, as one refusal (planning step 5): each with its declared code and no
/// parameters (a dependent's refusal never names the dependent row), the 422 ones first (ADR 024: a write that is
/// malformed is answered before one the state forbids), so the answer's status is that of its first refusal.
fn refusal(failed: &[&RecordRule]) -> Result<(), KernelError> {
    let (invalid, conflict): (Vec<&&RecordRule>, Vec<&&RecordRule>) =
        failed.iter().partition(|r| !r.conflict);
    let all = invalid
        .iter()
        .chain(conflict.iter())
        .map(|r| Reason::new(&r.refused));
    match Reason::gather(all) {
        None => Ok(()),
        Some(r) if invalid.is_empty() => Err(KernelError::Refused(r)),
        Some(r) => Err(KernelError::Invalid(r)),
    }
}

/// Proof that a blueprint row is written by the record paths (lesson cw-1, review F2 of this branch): the record
/// builders (`query::insert_with`, `query::update_with`) take one, and only this module makes one, in
/// [`Kernel::insert_record`] and [`Kernel::apply`], which check the record rules on the row they write (and `apply`
/// takes the version-checked [`Current`]). Any other code that tries to write a blueprint row through the builders
/// does not compile; the plain builders refuse blueprint tables at run time.
pub(crate) struct RecordWrite(());

#[cfg(test)]
impl RecordWrite {
    /// For builder tests that inspect the SQL without running it.
    pub(crate) fn for_tests() -> Self {
        RecordWrite(())
    }
}

/// The locked row of a record whose write was computed from the version it carries (GT13). Only
/// [`Kernel::current`] makes one (the field is private to this module), and [`Kernel::apply`], the one update of a
/// blueprint record, takes one: an update cannot skip the version check (lesson cw-1).
pub(crate) struct Current(Record);

impl std::ops::Deref for Current {
    type Target = Record;
    fn deref(&self) -> &Record {
        &self.0
    }
}

/// The version a write was computed from, taken out of its fields (`version` is the kernel's column, never
/// written by callers). Must be an integer.
pub(crate) fn take_version(t: &Table, fields: &mut Record) -> Result<Option<i64>, KernelError> {
    if t.column(manifest::VERSION).is_none_or(|c| !c.kernel_owned) {
        return Ok(None);
    }
    match fields.remove(manifest::VERSION) {
        None => Ok(None),
        Some(Value::Int(v)) => Ok(Some(v)),
        Some(Value::Json(serde_json::Value::Number(n))) if n.as_i64().is_some() => Ok(n.as_i64()),
        Some(_) => Err(KernelError::Invalid(
            Reason::new("field.wrong_type")
                .with("field", manifest::VERSION)
                .with("expected", "int"),
        )),
    }
}

/// A write that must say which version it was computed from and does not: 422 `record.version_required`.
pub(crate) fn version_required(t: &Table, given: Option<i64>) -> Result<(), KernelError> {
    match given {
        None if t.column(manifest::VERSION).is_some_and(|c| c.kernel_owned) => Err(
            KernelError::Invalid(Reason::new("record.version_required").with("entity", t.name)),
        ),
        _ => Ok(()),
    }
}

/// `expected` against the locked row's version: 409 `record.stale` when another write came in between.
pub(crate) fn check_version(
    t: &Table,
    cur: &Record,
    expected: Option<i64>,
) -> Result<(), KernelError> {
    let Some(expected) = expected else {
        return Ok(());
    };
    let current = match cur.get(manifest::VERSION) {
        Some(Value::Int(v)) => *v,
        _ => {
            return Err(KernelError::Config(format!(
                "{}: row without a version",
                t.name
            )));
        }
    };
    if current == expected {
        Ok(())
    } else {
        Err(KernelError::Refused(
            refused("record.stale")
                .with("entity", t.name)
                .with("expected", expected)
                .with("current", current),
        ))
    }
}

impl Kernel {
    /// Reads and locks a record the caller can see (404 otherwise) and checks the version the write was computed
    /// from against it (409 `record.stale`).
    pub(crate) async fn current(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: uuid::Uuid,
        expected: Option<i64>,
    ) -> Result<Current, KernelError> {
        let cur = self.locked(s, ctx, t, id).await?;
        check_version(t, &cur, expected)?;
        Ok(Current(cur))
    }

    /// [`Kernel::current`] over the rows `reach` allows (a guardian edit's, `self_edit::current_for_update`); 404
    /// outside them.
    pub(crate) async fn current_within(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: uuid::Uuid,
        expected: Option<i64>,
        reach: &Residual,
    ) -> Result<Current, KernelError> {
        if *reach == Residual::Never {
            return Err(KernelError::NotFound);
        }
        let rows =
            s.tx.query(&query::select_by_id_for_update(t, ctx.tenant, id, reach)?)
                .await?;
        let cur = db::decode(t, rows.first().ok_or(KernelError::NotFound)?)?;
        check_version(t, &cur, expected).map(|()| Current(cur))
    }

    /// The one insert of a blueprint record (every create, for every writer): the row, the create condition
    /// (`create`: a conditional residual the new row must satisfy, otherwise nothing is kept, 403) and the record
    /// rules on the row as stored (defaults included). It makes the [`RecordWrite`] the record builder needs, so no
    /// other code can insert a blueprint row through the builders (lesson cw-1).
    pub(crate) async fn insert_record(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        fields: &Record,
        create: &Residual,
    ) -> Result<(Record, Uuid), KernelError> {
        let fields = &*crate::trim::trimmed(t, fields);
        // Fields the tenant keeps short are cut before anything is written (kernel `shorten`).
        let fields = &*self.shortened(s, ctx, t, None, fields).await?;
        // A code its number says is read, never typed otherwise (kernel `coded`).
        let fields = &*self.with_codes(s, ctx, t, None, fields).await?;
        // A place no one gave is the last one (kernel `placed`).
        let fields = &*self.placed_last(s, ctx, t, fields).await?;
        let mut derived = self.labels_for(s, ctx, t, fields).await?;
        // A `default: now` timestamp is the request's time (the tenant's clock), as a command's `set: now` (G33).
        let now = self.clock.now(ctx.tenant);
        for c in t.columns.iter().filter(|c| c.stamped_now()) {
            derived.insert(c.name.to_string(), Value::Time(now));
        }
        let masks = self.write_masks(s, ctx, t)?;
        let (built, id) =
            query::insert_with(t, ctx.tenant, fields, &derived, &masks, &RecordWrite(()))?;
        // ADR 004 field masks: a create that sets or checks an internal field is answered from the inserted row
        // only, by the caller's `view_internal` on it. A unique index naming the field would answer from other rows
        // first (a duplicate tells what a hidden field holds there): for a caller without `view_internal` on every
        // row it answers `field.hidden`, like the row itself would.
        let touched = crate::masks::create_touches(t, fields);
        // A create writes every column (defaults included): a unique index naming an internal field is refused
        // before the statement for a caller who may not `view_internal` every row, duplicate or not.
        self.refuse_unique_internal(s, ctx, t, t.columns.iter().map(|c| c.name))?;
        let rows = s.tx.write(&built, t).await?;
        // A node of a closure gets its closure rows before the create condition judges it (kernel `tree`).
        crate::tree::add_node(s, ctx, t, id, fields).await?;
        if matches!(create, Residual::Conditional(_))
            && s.tx
                .query(&query::exists_by_id(t, ctx.tenant, id, create)?)
                .await?
                .is_empty()
        {
            return Err(KernelError::Forbidden);
        }
        // Otherwise decided on the new row: one refusal, before any rule reads the stored values. A caller writes the
        // `self_view` or `guardian_view` fields they read on that row (G6, f-guardian-child); anything else needs
        // `view_internal`.
        let list: Vec<&str> = touched.iter().copied().collect();
        if !touched.is_empty() && !self.own_fields_shown(s, ctx, t, id, &list).await? {
            crate::masks::refuse_hidden(self.internal_shown(s, ctx, t, id).await?, touched)?;
        }
        let rec = rows
            .first()
            .map(|row| db::decode(t, row))
            .ok_or(KernelError::Db("insert returned nothing".into()))??;
        // Internal fields of related records its rules read: the same refusal, before they read them.
        let hidden = self
            .related_hidden(s, ctx, t, &rec, crate::masks::create_srcs(t))
            .await?;
        crate::masks::refuse_hidden(false, hidden)?;
        // Each choice fits its declared source on the row as stored (ADR 035).
        self.check_sources(s, ctx, t, None, &rec).await?;
        self.check_definition_count(s, ctx, t, None, &rec).await?;
        self.check_at_most(s, ctx, t, None, &rec).await?;
        // Overlap rules (step 4) on the same row, in the same transaction (an inverted range is left to the rules).
        self.check_conflicts(s, ctx, t, &rec, None, None).await?;
        self.check_roster(s, ctx, t, None, &rec).await?;
        // Someone else's contact, on the row as stored (kernel `contacts`).
        self.check_contacts(s, ctx, t, None, &rec, id).await?;
        self.check_right_given(s, ctx, t, &rec, id).await?;
        self.check_nothing_ahead(s, ctx, t, None, &rec).await?;
        // A create sets every field: each rule is checked, `on_set` ones included.
        self.check_record_rules(s, ctx, t, None, &rec, None).await?;
        // The modules' write checks, on the row as stored (kernel `write_checks`), last: the kernel's own refusals,
        // which tell nothing of a row out of the writer's sight, answer before a module's rules do.
        self.check_writes(s, ctx, t, None, &rec).await?;
        self.check_not_erased(s, ctx.tenant, t, None, &rec).await?;
        Ok((rec, id))
    }

    /// The one update of a blueprint record (plain updates and commands, for every writer): after the caller's
    /// checks, on the row `current` locked and checked against the write's version; the new state must stay
    /// visible to the editor, and the record rules (its own and its dependents') must hold on the row as written.
    /// `port` holds the values a port writes in a column no caller may name (a file's metadata).
    /// `beside`: the write changes a tenant's fields, kept in a table of their own, so with no field of its own the
    /// record still takes a new version.
    /// It makes the [`RecordWrite`] the record builder needs, so no other code can update a blueprint row through
    /// the builders (lesson cw-1).
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn apply(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        cur: &Current,
        fields: &Record,
        port: &Record,
        beside: bool,
        edit: &Residual,
    ) -> Result<Record, KernelError> {
        if fields.is_empty() && port.is_empty() && !beside {
            return Err(KernelError::Invalid(Reason::new(
                "record.nothing_to_change",
            )));
        }
        let id = match cur.get(t.id_column) {
            Some(Value::Uuid(id)) => *id,
            _ => {
                return Err(KernelError::Config(format!(
                    "{}: row without an id",
                    t.name
                )));
            }
        };
        let fields = &*crate::trim::trimmed(t, fields);
        // As on a create: what the tenant keeps short is cut before anything is written (kernel `shorten`).
        let fields = &*self.shortened(s, ctx, t, Some(cur), fields).await?;
        let fields = &*self.with_codes(s, ctx, t, Some(cur), fields).await?;
        // Where this change ends (kernel `clears`), before anything is judged on the written row.
        let fields = &*self.with_lands(s, ctx, t, cur, fields).await?;
        // What this change empties, whatever was sent for it (kernel `clears`).
        let fields = &*self.with_clears(ctx, t, cur, fields);
        let view = self.residual(s, ctx, t, "view")?;
        // A guardian edit's reach is also the rows they read as a summary (their children's, `self_edit`): its fields
        // are never an access attribute's (checked at load), so it moves no record anywhere.
        let view = if crate::self_edit::guardian_shaped(t, ctx, fields) {
            self.summary_rows(s, ctx, t, view)?
        } else {
            view
        };
        let mut derived = self.labels_for(s, ctx, t, fields).await?;
        // Values only a port writes (a file's metadata, kernel `files`): kernel-set, after the caller's checks.
        derived.extend(port.iter().map(|(k, v)| (k.clone(), v.clone())));
        derived.extend(crate::files::stamps(t, port, self.clock.now(ctx.tenant)));
        // A changed contact is to be proved again (kernel `contacts`).
        derived.extend(crate::contacts::unproved(t, cur, fields));
        derived.extend(self.unproved_on_return(s, ctx, t, cur, fields).await?);
        // A change is stamped with the request's time, as its create was: `updated_at` never goes before
        // `created_at` when the tenant's clock is not the database's (G33).
        if let Some(c) = t.column("updated_at").filter(|c| c.stamped_now()) {
            derived.insert(c.name.to_string(), Value::Time(self.clock.now(ctx.tenant)));
        }
        // ADR 004 field masks: as on a create, a write of a column of a unique index naming an internal field is
        // refused before the statement for a caller who may not `view_internal` every row, duplicate or not.
        self.refuse_unique_internal(s, ctx, t, fields.keys().map(String::as_str))?;
        // A node's parent is fixed once created, for every writer (kernel `tree`).
        crate::tree::parent_fixed(t, cur, fields)?;
        // Records about this person the caller does not read before the change (kernel `readers`).
        let unread = self.unread_of(s, ctx, t, id).await?;
        let update = query::update_with(
            t,
            ctx.tenant,
            id,
            fields,
            &derived,
            edit,
            &self.write_masks(s, ctx, t)?,
            &RecordWrite(()),
        )?;
        let rows = s.tx.write(&update, t).await?;
        if rows.is_empty() {
            return Err(KernelError::Forbidden);
        }
        // Nobody moves a record out of their own reach.
        let still_visible = match &view {
            Residual::Always => true,
            Residual::Never => false,
            Residual::Conditional(_) => !s
                .tx
                .query(&query::exists_by_id(t, ctx.tenant, id, &view)?)
                .await?
                .is_empty(),
        };
        if !still_visible {
            return Err(KernelError::Forbidden);
        }
        let rec = db::decode(t, &rows[0])?;
        // Who changes a birth date is noted (kernel `assisted`).
        self.note_birth_date(s, ctx, t, id, cur, &rec).await?;
        // A changed kind is one the caller may create (kernel `creators`).
        self.check_new_kind(s, ctx, t, id, cur, &rec).await?;
        self.check_still_unread(s, ctx, t, id, &unread).await?;
        self.cascade_labels(s, ctx, t, id, &rec, fields).await?;
        // Each choice, and each one kept under a parent this write changes, fits its declared source (ADR 035).
        self.check_sources(s, ctx, t, Some(cur), &rec).await?;
        self.check_definition_count(s, ctx, t, Some(cur), &rec)
            .await?;
        self.check_at_most(s, ctx, t, Some(cur), &rec).await?;
        // Record rules hold on the row as stored, whichever path wrote it (GD15, steps 3b and 4).
        // The fields this write sets (the caller's, a command's `set` ones and its lifecycle field, a port's file).
        let written: BTreeSet<String> = fields.keys().chain(port.keys()).cloned().collect();
        // `on_set` rules judge the moment a value is set: they run when this write changes one of their fields
        // (the stored value before and after differ), not when a form sends back the value already there. What
        // they checked then is not an invariant (a dependent's change never re-checks them either).
        let changed: BTreeSet<String> = written
            .iter()
            .filter(|f| cur.get(f.as_str()) != rec.get(f.as_str()))
            .cloned()
            .collect();
        self.check_record_rules(s, ctx, t, Some(cur), &rec, Some(&changed))
            .await?;
        // Overlap rules (step 4) on the same row, in the same transaction.
        self.check_conflicts(s, ctx, t, &rec, Some(cur), Some(&written))
            .await?;
        self.check_roster(s, ctx, t, Some(cur), &rec).await?;
        self.check_contacts(s, ctx, t, Some(cur), &rec, id).await?;
        self.check_nothing_ahead(s, ctx, t, Some(cur), &rec).await?;
        // The modules' write checks, on the row as stored (kernel `write_checks`).
        self.check_writes(s, ctx, t, Some(cur), &rec).await?;
        self.check_not_erased(s, ctx.tenant, t, Some(cur), &rec)
            .await?;
        self.erase_tell_linked(s, ctx.tenant, t, cur, &rec).await?;
        Ok(rec)
    }

    /// Reads and locks a record that follows another (ADR 046), as the kernel.
    pub(crate) async fn follower(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
    ) -> Result<Option<Current>, KernelError> {
        let q = query::select_by_id_for_update(t, ctx.tenant, id, &Residual::Always)?;
        let rows = s.tx.query(&q).await?;
        let row = rows.first().map(|r| db::decode(t, r)).transpose()?;
        Ok(row.map(Current))
    }

    /// The kernel's own write of the values a record follows (ADR 046), on the row [`Kernel::follower`] locked: no
    /// caller's right is asked, and no rule, since load lets a field follow only where none can refuse it.
    pub(crate) async fn write_follower(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        cur: &Current,
        fields: &Record,
    ) -> Result<Record, KernelError> {
        let Some(Value::Uuid(id)) = cur.get(t.id_column).cloned() else {
            return Err(KernelError::Config(format!(
                "{}: row without an id",
                t.name
            )));
        };
        let at = Value::Time(self.clock.now(ctx.tenant));
        let stamp = t.column("updated_at").filter(|c| c.stamped_now());
        let derived: Record = stamp
            .map(|c| (c.name.to_string(), at))
            .into_iter()
            .collect();
        let built = query::update_with(
            t,
            ctx.tenant,
            id,
            fields,
            &derived,
            &Residual::Always,
            &[],
            &RecordWrite(()),
        )?;
        let rows = s.tx.write(&built, t).await?;
        let row = (rows.first()).ok_or(KernelError::Db("a followed record is gone".into()))?;
        let after = db::decode(t, row)?;
        self.cascade_labels(s, ctx, t, id, &after, fields).await?;
        Ok(after)
    }

    /// The blueprint's record rules on the row as written (`rec`), in the write's transaction, and the rules of the
    /// records that read this row through a relation (`dependent_failures`). Every rule that does not hold, own and
    /// dependents', refuses the write in one answer, each with its declared code (409 or 422), and the unit of work
    /// keeps nothing.
    pub(crate) async fn check_record_rules(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        before: Option<&Record>,
        rec: &Record,
        written: Option<&BTreeSet<String>>,
    ) -> Result<(), KernelError> {
        // `written`: the fields this write changed (`None` for a create). A rule with `on_set` is checked only when
        // one of its fields is among them.
        let mut own: Vec<&RecordRule> = t
            .record_rules
            .iter()
            .filter(|r| r.applies(written))
            .collect();
        let mut failed: Vec<&RecordRule> = vec![];
        if !own.is_empty() {
            // `before` (G78): the record before this write, the record itself on a create.
            let env = self
                .env(s, ctx, t, rec, own.iter().map(|r| r.require.as_str()))
                .await?
                .with("before", command::record_cel(t, before.unwrap_or(rec)))
                .with(
                    "settings",
                    self.settings_read(s, ctx, own.iter().flat_map(|r| &r.settings))
                        .await?,
                );
            own.retain(|r| r.when.as_deref().is_none_or(|w| env.holds(w)));
            // What a rule with a `when` reads is hidden from this writer: the same refusal whatever it holds, before the
            // rule answers. On a create the row holds what the caller gave (`create_touches`).
            let hidden: BTreeSet<&str> = own
                .iter()
                .filter(|r| r.when.is_some() && before.is_some())
                .flat_map(|r| crate::masks::rule_reads(t, r))
                .collect();
            if let Some(Value::Uuid(id)) = rec.get(t.id_column)
                && !hidden.is_empty()
            {
                let shown = self.internal_shown(s, ctx, t, *id).await?;
                crate::masks::refuse_hidden(shown, hidden)?;
            }
            let (some, own): (Vec<_>, Vec<_>) = own.into_iter().partition(|r| r.when.is_some());
            failed.extend(own.iter().filter(|r| !env.holds(&r.require)));
            // A rule with a `when` asks for what those rows need: a blank text is no value to it, as to a command's
            // `requires`.
            if !some.is_empty() {
                let mut said = rec.clone();
                said.retain(|_, v| command::present(Some(v)));
                let env = env.with("record", command::record_cel(t, &said));
                failed.extend(some.into_iter().filter(|r| !env.holds(&r.require)));
            }
            // One judged on the record this one follows is not asked again of the copy (ADR 046).
            for r in std::mem::take(&mut failed) {
                if !self.judged_on_source(s, ctx, t, rec, &r.require).await? {
                    failed.push(r);
                }
            }
        }
        failed.extend(self.dependent_failures(s, ctx, t, before, rec).await?);
        refusal(&failed)
    }

    /// What refuses the erase of the record of a person (ADR 048 point 9), asked on the record as it will be: the rules
    /// of the moment its status is set, whatever it holds now. Not the invariants: a record
    /// that was never quite right can still be erased.
    pub(crate) async fn check_erase(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        ps: &crate::catalog::PersonStatusDecl,
        before: &Record,
    ) -> Result<(), KernelError> {
        let mut rec = before.clone();
        rec.insert(ps.field.to_string(), Value::Text(ps.erase_to.clone()));
        let of_status = |r: &&RecordRule| r.on_set.iter().any(|f| f == ps.field);
        let rules = t.record_rules.iter().filter(of_status);
        let mut own: Vec<&RecordRule> = rules.collect();
        let env = self
            .env(s, ctx, t, &rec, own.iter().map(|r| r.require.as_str()))
            .await?
            .with("before", command::record_cel(t, before))
            .with(
                "settings",
                self.settings_read(s, ctx, own.iter().flat_map(|r| &r.settings))
                    .await?,
            );
        own.retain(|r| r.when.as_deref().is_none_or(|w| env.holds(w)));
        let failed: Vec<&RecordRule> = own.into_iter().filter(|r| !env.holds(&r.require)).collect();
        refusal(&failed)
    }

    /// The tenant's values the rules of this write, or a command's `set`, read as `settings.<name>`: read in the write's transaction, so a
    /// value just saved counts at once.
    pub(crate) async fn settings_read<'a>(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        names: impl Iterator<Item = (&'a String, &'a String)>,
    ) -> Result<cel_interpreter::Value, KernelError> {
        let mut out = serde_json::Map::new();
        for (name, key) in names {
            if !out.contains_key(name) {
                let v = self.setting_in_str(&s.tx, ctx.tenant, key).await?;
                out.insert(name.clone(), v);
            }
        }
        Ok(command::json_cel(&serde_json::Value::Object(out)))
    }

    /// A cross-record rule holds whichever side is written (review F1 of branch `feat/guards-concurrency`): when
    /// `rec` (a row of `t`) is written, every row whose rules read `t` through a relation and that points at `rec`,
    /// by its new key or by its old one (`before`), has those rules checked again. Dependents and their relations are
    /// read as the kernel and share-locked until commit (integrity does not depend on what the writer sees); every
    /// rule that fails on any dependent is returned, and a refusal carries the rule's code only, never the
    /// dependent's id (C33). More dependents than the related-read limit refuse the write.
    async fn dependent_failures(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        before: Option<&Record>,
        rec: &Record,
    ) -> Result<Vec<&RecordRule>, KernelError> {
        let mut failed: Vec<&RecordRule> = vec![];
        for d in &t.rule_dependents {
            let dt = self.internal(d.table)?;
            // The invariants that read this relation, of every row pointing here; then each rule with `on_set` that names
            // a field this write changed (`also_on`), of the rows it is about.
            let invariants: Vec<&RecordRule> = dt
                .record_rules
                .iter()
                .filter(|r| r.invariant())
                .filter(|r| {
                    command::relations_read(std::iter::once(r.require.as_str()))
                        .contains(&d.relation)
                })
                .collect();
            let changed = |f: &String| before.is_some_and(|b| b.get(f) != rec.get(f));
            let again = dt.record_rules.iter().filter_map(|r| {
                let a = r.also_on.get(&d.relation)?;
                let asked = a.fields.iter().any(changed);
                asked.then_some((vec![r], a.where_eq.as_slice()))
            });
            for (rules, only) in std::iter::once((invariants, [].as_slice())).chain(again) {
                self.dependents_hold(s, ctx, (dt, d), &rules, only, (before, rec), &mut failed)
                    .await?;
            }
        }
        Ok(failed)
    }

    /// Checks `rules` on the rows of `dt` that point at the written record through `d` and hold the values `only`
    /// names, adding those that fail (see [`Kernel::dependent_failures`]).
    #[allow(clippy::too_many_arguments)]
    async fn dependents_hold<'a>(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        (dt, d): (&Table, &crate::catalog::RuleDependent),
        rules: &[&'a RecordRule],
        only: &[(&'static str, String)],
        (before, rec): (Option<&Record>, &Record),
        failed: &mut Vec<&'a RecordRule>,
    ) -> Result<(), KernelError> {
        if rules.is_empty() {
            return Ok(());
        }
        let max = self.limits.related;
        let settings = self
            .settings_read(s, ctx, rules.iter().flat_map(|r| &r.settings))
            .await?;
        let names = command::relations_read(rules.iter().map(|r| r.require.as_str()));
        let mut keys = vec![rec.get(d.to).cloned().unwrap_or(Value::Null)];
        if let Some(b) = before.and_then(|b| b.get(d.to))
            && !keys.contains(b)
        {
            keys.push(b.clone());
        }
        for key in keys.into_iter().filter(|k| *k != Value::Null) {
            let mut q = ListQuery::default().filter(d.on, Op::Eq, key);
            for (c, lit) in only {
                q = q.filter(c, Op::Eq, Value::Text(lit.clone()));
            }
            let q = q.order(dt.id_column, Dir::Asc).limit(max + 1);
            let rows =
                s.tx.query(&query::for_share(query::select_list(
                    dt,
                    ctx.tenant,
                    &q,
                    &Residual::Always,
                    self.limits.list,
                )?))
                .await?;
            if rows.len() > max as usize {
                return Err(KernelError::Refused(
                    refused("command.related_too_many")
                        .with("relation", d.relation.as_str())
                        .with("max", max),
                ));
            }
            for row in &rows {
                let r = db::decode(dt, row)?;
                let related = self.related(s, ctx, dt, &r, &names, true).await?;
                let env = command::Env::new(dt, &r, ctx, self.clock.now(ctx.tenant))
                    .with("related", related)
                    .with("settings", settings.clone());
                for x in rules.iter().copied().filter(|x| !env.holds(&x.require)) {
                    if !failed.contains(&x) {
                        failed.push(x);
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Table {
        crate::Catalog::from_manifest(manifest::tutoring())
            .table("occurrences")
            .unwrap()
            .clone()
    }

    #[test]
    fn versions_are_taken_typed_and_compared() {
        let t = table();
        let mut f = Record::from([
            ("title".into(), Value::Text("x".into())),
            ("version".into(), Value::Int(3)),
        ]);
        assert_eq!(take_version(&t, &mut f), Ok(Some(3)));
        assert!(
            !f.contains_key("version"),
            "the version is not a field to write"
        );
        let mut j = Record::from([("version".into(), Value::Json(serde_json::json!(4)))]);
        assert_eq!(take_version(&t, &mut j), Ok(Some(4)));
        let mut bad = Record::from([("version".into(), Value::Text("4".into()))]);
        assert!(
            matches!(take_version(&t, &mut bad), Err(KernelError::Invalid(r)) if r.code == "field.wrong_type")
        );
        assert!(
            matches!(version_required(&t, None), Err(KernelError::Invalid(r)) if r.code == "record.version_required")
        );
        assert_eq!(version_required(&t, Some(1)), Ok(()));
        let cur = Record::from([("version".into(), Value::Int(3))]);
        assert_eq!(check_version(&t, &cur, Some(3)), Ok(()));
        assert_eq!(check_version(&t, &cur, None), Ok(()));
        match check_version(&t, &cur, Some(2)) {
            Err(KernelError::Refused(r)) => {
                assert_eq!(r.code, "record.stale");
                assert_eq!(serde_json::json!(r.params)["current"], serde_json::json!(3));
            }
            other => panic!("{other:?}"),
        }
    }
}
