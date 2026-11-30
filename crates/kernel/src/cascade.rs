//! Cascades over a relation (planning step 8, domain model §8, guard GD17): the blueprint's `cascades` run in the
//! unit of work of the write that triggers them, so the triggering write and its cascade commit or fail together,
//! for every writer (routes, batches, modules, flows). Nothing here names an entity, a field or a state.
//!
//! - **Command cascades** run a command on each related record in that command's `from` states, as the same caller,
//!   through the one command path (inputs, guards, locks, record rules, access, trail, automations). A related
//!   record in another state is left alone, so replaying the triggering command changes nothing more. A related
//!   record the caller may not see or change refuses the whole write with `cascade.refused`, never naming it.
//! - **Field cascades** copy the fields a write set to each related record in the declared states, by the one
//!   update path (computed from the version just read, so a concurrent edit makes the whole write stale). Only the
//!   fields whose value differs are written: a record a command cascade already moved is not written twice.
//! - **Rederive** plans, in the write's transaction, a derive job now for the record a one-relation points at (by
//!   its new and its old key), so a status derived from related records follows them.
//!
//! Cascaded writes do not cascade again (one level): a relation that loops back can never recurse.
use std::sync::atomic::Ordering;

use kernel_api::{Dir, ListQuery, Op, Record, RecordId, RequestCtx, Value};
use manifest::CascadeDecl;

use crate::access::Residual;
use crate::automations::WriteEvent;
use crate::catalog::{Relation, Table};
use crate::error::refused;
use crate::{Kernel, KernelError, Session, db, query};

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
        for c in &t.cascades {
            let rel = t.relations.get(&c.relation).ok_or_else(|| {
                KernelError::Config(format!("{}: no relation {}", t.name, c.relation))
            })?;
            let target = self.internal(rel.table)?;
            if let (Some(on), Some(run), Some((name, inputs))) = (&c.command, &c.run, w.command) {
                if on != name {
                    continue;
                }
                let cmd = target.commands.get(run).ok_or_else(|| {
                    KernelError::Config(format!("{}: no command {run}", target.name))
                })?;
                let pass: Record = inputs
                    .iter()
                    .filter(|(k, _)| cmd.inputs.iter().any(|i| &i.name == *k))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                for r in self
                    .linked(s, ctx, target, rel, w.rec, Some(&cmd.from))
                    .await
                    .map_err(|e| hidden(c, e))?
                {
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
            }
            let set: Record = c
                .fields
                .iter()
                .filter(|f| w.ev.fields.contains(f))
                .filter(|f| {
                    w.before
                        .is_none_or(|b| b.get(f.as_str()) != w.rec.get(f.as_str()))
                })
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

    /// A rederive cascade: a derive job now for the record the relation points at, by the written row's key and,
    /// when the write moved it, by the old one. Only on a create, a change of state or a change of the key.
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
        if !(w.ev.created || w.ev.to.is_some() || moved) {
            return Ok(());
        }
        let target = self.internal(rel.table)?;
        let Some(kind) = self
            .automation_decls()
            .and_then(|d| d.timers.get(target.name))
            .map(|b| b.derive_job())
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
    /// `command.related_too_many` when the caller sees more than the limit, and as a hidden record otherwise.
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
        let max = self.limits.related;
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

fn record_id(t: &Table, r: &Record) -> Result<RecordId, KernelError> {
    match r.get(t.id_column) {
        Some(Value::Uuid(id)) => Ok(RecordId(*id)),
        _ => Err(KernelError::Config(format!(
            "{}: row without an id",
            t.name
        ))),
    }
}
