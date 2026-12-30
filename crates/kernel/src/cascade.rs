//! Cascades over a relation (planning step 8, domain model §8, guard GD17): the blueprint's `cascades` run in the
//! unit of work of the write that triggers them, so the triggering write and its cascade commit or fail together,
//! for every writer (routes, batches, modules, flows). Nothing here names an entity, a field or a state.
//!
//! - **Command cascades** run a command on each related record in that command's `from` states, as the same caller,
//!   through the one command path (inputs, guards, locks, record rules, access, trail, automations). A related
//!   record in another state is left alone, so replaying the triggering command changes nothing more. A related
//!   record the caller may not see or change refuses the whole write with `cascade.refused`, never naming it.
//!   The declaration may give the command fixed inputs. A choice handed on (a field with a `source`) was checked on
//!   the first record: a related record takes it even where its own fields would offer another list.
//! - **Clear cascades** empty the declared fields of each related record when the command runs, by the one update
//!   path.
//! - **Field cascades** copy the fields a write set to each related record in the declared states, by the one
//!   update path (computed from the version just read, so a concurrent edit makes the whole write stale). Only the
//!   fields whose value differs are written: a record a command cascade already moved is not written twice.
//! - **Assign** points a field of each related record at the record another relation finds, when a write sets one of the
//!   declared fields, by the one update path.
//! - **Create** makes, when a record is created, one linked record per span of a setting that meets the record's own
//!   dates (a school year's terms), as the same caller through the one create path.
//! - **Rederive** plans, in the write's transaction, a derive job now for the record a one-relation points at (by
//!   its new and its old key), so a status derived from related records follows them.
//!
//! A command's cascade (the first two) and an assign may narrow their records (`when`) and run as a declared principal (`run_as`):
//! its writes then go through the same paths under that principal's context and policies only. They are the pack's
//! consequence of the command, so the caller's own rights on the related records neither help nor hinder; a record
//! the principal may not change still refuses the whole write. It is skipped for a tenant with the related entity's
//! module off. The record events of a command's cascade say which command it was (`event.cascade`).
//!
//! Cascaded writes do not cascade again (one level): a relation that loops back can never recurse.
use std::sync::atomic::Ordering;

use kernel_api::{Dir, ListQuery, Op, Record, RecordId, RequestCtx, Value};
use manifest::{Assign, CascadeDecl, CreateEach, YearSpan};

use crate::access::Residual;
use crate::automations::WriteEvent;
use crate::catalog::{Relation, Table};
use crate::error::refused;
use crate::{Kernel, KernelError, Session, automations, command, db, query};

/// The write a cascade follows: the command that ran (with its typed inputs), the fields it set, the row before
/// and as written.
pub(crate) struct Trigger<'a> {
    pub(crate) command: Option<(&'a str, &'a Record)>,
    pub(crate) ev: &'a WriteEvent,
    pub(crate) before: Option<&'a Record>,
    pub(crate) rec: &'a Record,
}

/// Clears the session's cascading flag when the cascaded writes are done, whatever their outcome.
struct Level<'a>(&'a Session);

impl Drop for Level<'_> {
    fn drop(&mut self) {
        self.0.cascading.store(false, Ordering::SeqCst);
        if let Ok(mut of) = self.0.cascade_of.lock() {
            *of = None;
        }
        if let Ok(mut l) = self.0.cascade_lists.lock() {
            *l = Default::default();
        }
        if let Ok(mut h) = self.0.handed.lock() {
            h.clear();
        }
    }
}

/// A related record the caller may not see or change: the write is refused without naming it (C33).
fn hidden(c: &CascadeDecl, e: KernelError) -> KernelError {
    match e {
        KernelError::NotFound | KernelError::Forbidden => KernelError::Refused(
            refused("cascade.refused")
                .with("relation", c.relation.as_str())
                .with("command", c.run.as_deref().unwrap_or("update")),
        ),
        other => other,
    }
}

impl Kernel {
    /// Runs `t`'s cascades for one write. Called by the create, update and command paths after the write.
    pub(crate) async fn cascade(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        w: Trigger<'_>,
    ) -> Result<(), KernelError> {
        self.move_followers(s, ctx, t, w.before, w.rec).await?;
        if t.cascades.is_empty() {
            return Ok(());
        }
        // Cascades write: a read-only session (row flags read guards and locks there) never reaches one.
        if !s.write {
            return Err(KernelError::Config(format!(
                "{}: a cascade in a read-only session",
                t.name
            )));
        }
        for c in t.cascades.iter().filter(|c| c.rederive) {
            self.rederive(s, ctx, t, c, &w).await?;
        }
        // One level: a cascaded write runs no cascade of its own (rederive above only plans a job).
        if s.cascading.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let _level = Level(s);
        if let (Some((name, _)), Ok(mut of)) = (w.command, s.cascade_of.lock()) {
            *of = self.entity_of(t).map(|e| format!("{e}.{name}"));
        }
        if let (Some(d), Ok(mut lists)) = (&t.doers, s.cascade_lists.lock()) {
            *lists = d.asked(&w);
        }
        for c in &t.cascades {
            let rel = t.relations.get(&c.relation).ok_or_else(|| {
                KernelError::Config(format!("{}: no relation {}", t.name, c.relation))
            })?;
            let target = self.internal(rel.table)?;
            if let Some(x) = c.create.as_ref().filter(|_| w.ev.created) {
                self.create_each(s, ctx, target, rel, x, w.rec)
                    .await
                    .map_err(|e| hidden(c, e))?;
            }
            if let Some(on) = &c.command
                && w.command.is_none_or(|(name, _)| on != name)
            {
                continue;
            }
            let handed = c
                .run_as
                .as_deref()
                .map(|p| automations::principal_ctx(ctx.tenant, p));
            if handed.is_some() && !self.module_on(&s.tx, ctx.tenant, target).await? {
                continue;
            }
            let ctx = handed.as_ref().unwrap_or(ctx);
            if let Some(a) = &c.assign {
                if changed(&w, &c.on_set).next().is_some() {
                    self.assign(s, ctx, (t, target), c, a, w.rec)
                        .await
                        .map_err(|e| hidden(c, e))?;
                }
                continue;
            }
            if !c.clear.is_empty() {
                self.clear(s, ctx, target, rel, c, w.rec)
                    .await
                    .map_err(|e| hidden(c, e))?;
                continue;
            }
            if let (Some(run), Some((_, inputs))) = (&c.run, w.command) {
                let cmd = target.commands.get(run).ok_or_else(|| {
                    KernelError::Config(format!("{}: no command {run}", target.name))
                })?;
                let mut pass: Record = inputs
                    .iter()
                    .filter(|(k, _)| cmd.inputs.iter().any(|i| &i.name == *k))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                pass.extend(automations::typed_inputs(cmd, &c.inputs)?);
                if let Ok(mut h) = s.handed.lock() {
                    *h = crate::sources::choices(t, w.rec);
                }
                let rows = self
                    .linked(s, ctx, target, rel, w.rec, Some(&cmd.from))
                    .await
                    .map_err(|e| hidden(c, e))?;
                for r in self.chosen(ctx, target, c.when.as_deref(), rows)? {
                    // `linked` read only the records in the command's `from` states.
                    let id = record_id(target, &r)?;
                    Box::pin(self.s_command(
                        s,
                        ctx,
                        target.name,
                        id,
                        run,
                        pass.clone(),
                        Record::new(),
                    ))
                    .await
                    .map_err(|e| hidden(c, e))?;
                }
                if let Ok(mut h) = s.handed.lock() {
                    h.clear();
                }
            }
            let set: Record = changed(&w, &c.fields)
                .filter_map(|f| w.rec.get(f).map(|v| (f.clone(), v.clone())))
                .collect();
            if set.is_empty() {
                continue;
            }
            for r in self
                .linked(
                    s,
                    ctx,
                    target,
                    rel,
                    w.rec,
                    (!c.in_states.is_empty()).then_some(c.in_states.as_slice()),
                )
                .await
                .map_err(|e| hidden(c, e))?
            {
                // `linked` read only the records in the `in` states (all when none are declared).
                // Only what differs: a record a command cascade already brought to these values is not written again.
                let mut fields: Record = set
                    .iter()
                    .filter(|(f, v)| r.get(f.as_str()) != Some(*v))
                    .map(|(f, v)| (f.clone(), v.clone()))
                    .collect();
                if fields.is_empty() {
                    continue;
                }
                fields.insert(
                    manifest::VERSION.into(),
                    r.get(manifest::VERSION).cloned().unwrap_or(Value::Null),
                );
                let id = record_id(target, &r)?;
                Box::pin(self.s_update(s, ctx, target.name, id, fields))
                    .await
                    .map_err(|e| hidden(c, e))?;
            }
        }
        Ok(())
    }

    /// The entity a table holds (`<entity>` of `event.cascade`).
    fn entity_of(&self, t: &Table) -> Option<&str> {
        self.automation_decls()?
            .tables
            .iter()
            .find(|(_, table)| table.as_str() == t.name)
            .map(|(entity, _)| entity.as_str())
    }

    /// The related records a cascade's `when` holds for (all without one). Anything but a boolean is an error, never
    /// a silent false: a consequence left out would go unseen.
    fn chosen(
        &self,
        ctx: &RequestCtx,
        target: &Table,
        when: Option<&str>,
        rows: Vec<Record>,
    ) -> Result<Vec<Record>, KernelError> {
        let Some(when) = when else {
            return Ok(rows);
        };
        let now = self.clock.now(ctx.tenant);
        let mut out = vec![];
        for r in rows {
            let holds = command::Env::new(target, &r, ctx, now)
                .boolean(when)
                .map_err(|e| KernelError::Config(format!("cascade over {}: {e}", target.name)))?;
            if holds {
                out.push(r);
            }
        }
        Ok(out)
    }

    /// An assign cascade: `a.field` of each related record points at the first record `a.from` finds. None found:
    /// nothing is written.
    async fn assign(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        (t, target): (&Table, &Table),
        c: &CascadeDecl,
        a: &Assign,
        rec: &Record,
    ) -> Result<(), KernelError> {
        let rel = |name: &str| {
            (t.relations.get(name))
                .ok_or_else(|| KernelError::Config(format!("{}: no relation {name}", t.name)))
        };
        let (to, from) = (rel(&c.relation)?, rel(&a.from)?);
        let source = self.internal(from.table)?;
        let found = self.linked(s, ctx, source, from, rec, None).await?;
        let found = self.chosen(ctx, source, a.when.as_deref(), found)?;
        let Some(first) = found.first() else {
            return Ok(());
        };
        let value = Value::Uuid(record_id(source, first)?.0);
        let rows = self.linked(s, ctx, target, to, rec, None).await?;
        for r in self.chosen(ctx, target, c.when.as_deref(), rows)? {
            if r.get(a.field.as_str()) == Some(&value) {
                continue;
            }
            let version = r.get(manifest::VERSION).cloned().unwrap_or(Value::Null);
            let fields = Record::from([
                (a.field.clone(), value.clone()),
                (manifest::VERSION.into(), version),
            ]);
            let id = record_id(target, &r)?;
            Box::pin(self.s_update(s, ctx, target.name, id, fields)).await?;
        }
        Ok(())
    }

    /// A clear cascade: empties the declared fields of each related record that has one set.
    async fn clear(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        target: &Table,
        rel: &Relation,
        c: &CascadeDecl,
        rec: &Record,
    ) -> Result<(), KernelError> {
        let rows = self.linked(s, ctx, target, rel, rec, None).await?;
        for r in self.chosen(ctx, target, c.when.as_deref(), rows)? {
            let mut fields: Record = c
                .clear
                .iter()
                .filter(|f| r.get(f.as_str()).is_some_and(|v| *v != Value::Null))
                .map(|f| (f.clone(), Value::Null))
                .collect();
            if fields.is_empty() {
                continue;
            }
            fields.insert(
                manifest::VERSION.into(),
                r.get(manifest::VERSION).cloned().unwrap_or(Value::Null),
            );
            let id = record_id(target, &r)?;
            Box::pin(self.s_update(s, ctx, target.name, id, fields)).await?;
        }
        Ok(())
    }

    /// A create cascade: one record of `target` per span of the setting that meets the dates of `rec`.
    async fn create_each(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        target: &Table,
        rel: &Relation,
        x: &CreateEach,
        rec: &Record,
    ) -> Result<(), KernelError> {
        let is = |(f, v): (&String, &String)| rec.get(f) == Some(&Value::Text(v.clone()));
        let (Some(Value::Date(from)), Some(Value::Date(to)), Some(id)) =
            (rec.get(&x.from), rec.get(&x.to), rec.get(rel.on))
        else {
            return Ok(());
        };
        if !x.when.iter().all(is) {
            return Ok(());
        }
        let spans = self.setting_in_str(&s.tx, ctx.tenant, &x.setting).await?;
        for span in YearSpan::set_of(&spans).unwrap_or_default() {
            let Some((a, z)) = span.within(*from, *to) else {
                continue;
            };
            let mut fields = Record::from([
                (rel.to.to_string(), id.clone()),
                (x.name.clone(), Value::Text(span.name)),
                (x.from.clone(), Value::Date(a)),
                (x.to.clone(), Value::Date(z)),
            ]);
            fields.extend(
                x.set
                    .iter()
                    .map(|(f, v)| (f.clone(), Value::Text(v.clone()))),
            );
            fields.extend(
                x.copy
                    .iter()
                    .filter_map(|f| Some((f.clone(), rec.get(f)?.clone()))),
            );
            Box::pin(self.s_create(s, ctx, target.name, fields)).await?;
        }
        Ok(())
    }

    /// A rederive cascade: a derive job now for the record the relation points at, by the written row's key and,
    /// when the write moved it, by the old one. Only on a create, a change of state or a change of the key; with
    /// `on_set`, only when one of those fields changed.
    async fn rederive(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        c: &CascadeDecl,
        w: &Trigger<'_>,
    ) -> Result<(), KernelError> {
        let rel = t.relations.get(&c.relation).ok_or_else(|| {
            KernelError::Config(format!("{}: no relation {}", t.name, c.relation))
        })?;
        let moved = w.ev.fields.iter().any(|f| f == rel.on);
        let asked = if c.on_set.is_empty() {
            w.ev.created || w.ev.to.is_some() || moved
        } else {
            let null = Value::Null;
            c.on_set.iter().any(|f| {
                let was = w.before.and_then(|b| b.get(f)).unwrap_or(&null);
                w.rec.get(f).unwrap_or(&null) != was
            })
        };
        if !asked {
            return Ok(());
        }
        let target = self.internal(rel.table)?;
        let Some(kind) = self
            .automation_decls()
            .and_then(|d| d.timers.get(target.name))
            .map(|b| match c.marks_only {
                true => b.marks_job(),
                false => b.derive_job(),
            })
        else {
            return Ok(());
        };
        let mut keys = vec![w.rec.get(rel.on)];
        if moved {
            keys.push(w.before.and_then(|b| b.get(rel.on)));
        }
        // Keyed by this write, not by the instant: timer keys are per second, and a derivation that already ran
        // in this second must not swallow the one this change asks for.
        let now = self.clock.now(ctx.tenant);
        let write = uuid::Uuid::now_v7();
        for key in keys.into_iter().flatten() {
            if let Value::Uuid(id) = key {
                let job_key = format!("rd/{kind}/{id}/{write}");
                self.insert_timer_job_keyed(
                    &s.tx,
                    ctx.tenant,
                    &kind,
                    target.name,
                    *id,
                    now,
                    s.depth,
                    &job_key,
                )
                .await?;
            }
        }
        Ok(())
    }

    /// The records of a many relation of `rec` the cascade acts on, read as the kernel (a cascade never skips a
    /// record because the writer cannot see it: it refuses instead): only those in `states` (the command's `from`
    /// states, none when it has none; a field cascade's `in` states, all when it names none: `None`), one read per
    /// state in the listed order, so the cascade acts on them state by state, each state by id; records it leaves
    /// alone never count against the related-read limit. More than the limit refuse the write with
    /// `command.related_too_many` when the caller sees more than the limit, and as a hidden record otherwise. A
    /// cascade handed to a declared principal must not make its command impossible on a long-lived record, so it may
    /// read as many as one list read can tell from "more" (`kernel.list_limit_max`).
    async fn linked(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        target: &Table,
        rel: &Relation,
        rec: &Record,
        states: Option<&[String]>,
    ) -> Result<Vec<Record>, KernelError> {
        let Some(lookup) = rel.lookup(rec) else {
            return Ok(vec![]);
        };
        let max = match self.handed_over(ctx)? {
            Some(_) => self.limits.list.max.saturating_sub(1),
            None => self.limits.related,
        };
        let base = || {
            lookup
                .clone()
                .order(target.id_column, Dir::Asc)
                .limit(max + 1)
        };
        // One query per target state (the lifecycle field is the same in every variant of a blueprint).
        // `None`: every linked record (a field cascade that names no state); `Some`: those in these states only,
        // none for an empty list (a command whose `from` is empty can never run, so its cascade touches nothing).
        let queries: Vec<ListQuery> = match (states, target.lifecycle.as_ref()) {
            (None, _) => vec![base()],
            (Some([]), _) | (Some(_), None) => return Ok(vec![]),
            (Some(states), Some(lc)) => states
                .iter()
                .map(|st| base().filter(&lc.field, Op::Eq, Value::Text(st.clone())))
                .collect(),
        };
        let read = |access: Residual| {
            let queries = &queries;
            async move {
                let mut rows = vec![];
                for q in queries {
                    rows.extend(
                        s.tx.query(&query::select_list(
                            target,
                            ctx.tenant,
                            q,
                            &access,
                            self.limits.list,
                        )?)
                        .await?,
                    );
                }
                Ok::<_, KernelError>(rows)
            }
        };
        let rows = read(Residual::Always).await?;
        if rows.len() > max as usize {
            // Past the limit: counted on what the caller sees, so the answer never tells how many records they may
            // not see. Fewer visible than the limit means a hidden one is linked: refused as any hidden one is.
            let view = self.residual(s, ctx, target, "view")?;
            let visible = match &view {
                Residual::Never => 0,
                _ => read(view.clone()).await?.len(),
            };
            if visible <= max as usize {
                return Err(KernelError::Forbidden);
            }
            return Err(KernelError::Refused(
                refused("command.related_too_many")
                    .with("relation", rel.to)
                    .with("max", max),
            ));
        }
        rows.iter().map(|r| db::decode(target, r)).collect()
    }
}

/// Those of `fields` the write set to another value (a create sets them all).
fn changed<'a>(w: &'a Trigger<'_>, fields: &'a [String]) -> impl Iterator<Item = &'a String> {
    (fields.iter())
        .filter(|f| w.ev.fields.contains(f))
        .filter(|f| (w.before).is_none_or(|b| b.get(f.as_str()) != w.rec.get(f.as_str())))
}

fn record_id(t: &Table, r: &Record) -> Result<RecordId, KernelError> {
    match r.get(t.id_column) {
        Some(Value::Uuid(id)) => Ok(RecordId(*id)),
        _ => Err(KernelError::Config(format!(
            "{}: row without an id",
            t.name
        ))),
    }
}
