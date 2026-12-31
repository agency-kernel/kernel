//! Lifecycle transitions and commands: related records for guards and locks, the command checks.
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use kernel_api::{Cause, Dir, Reason, Record, RecordId, RequestCtx, Value};
use manifest::{CauseName, Lifecycle};

use crate::access::Residual;
use crate::agency_fields::OwnWrite;
use crate::agency_rules::Sends;
use crate::catalog::{Table, VariantRun};
use crate::error::refused;
use crate::records::{invalid_all, keep, subjects_fixed};
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError, Session, automations, command, db, integrity, query, text_of};

pub(crate) fn cause_name(c: Cause) -> CauseName {
    match c {
        Cause::User => CauseName::User,
        Cause::Timer => CauseName::Timer,
        Cause::Webhook => CauseName::Webhook,
        Cause::Flow => CauseName::Flow,
    }
}

/// The fields that choose a record's lifecycle variant are fixed at creation (ADR 018): a plain update or the
/// `fields` of a command that names one is refused, whatever the value, before the record is read. Changing one
/// would move a record into another lifecycle with a state that lifecycle may never reach.
pub(crate) fn variants_fixed(t: &Table, fields: &Record) -> Vec<Reason> {
    let hit: std::collections::BTreeSet<&str> = t
        .variants
        .iter()
        .flat_map(|v| v.by.iter())
        .map(|(_, f, _)| *f)
        .filter(|f| fields.contains_key(*f))
        .collect();
    // Every variant field the write names, each refused (one answer, planning step 5).
    hit.into_iter()
        .map(|f| Reason::new("field.immutable").with("field", f))
        .collect()
}

impl Table {
    /// The lifecycle `rec` runs, and its variant when the table has variants (chosen by `rec`'s fixed fields, or
    /// their defaults). `None`: the table has no lifecycle. A record no variant fits is 422 `lifecycle.no_variant`
    /// (load validation makes every allowed value fit, so only a value outside the field's options gets here).
    pub(crate) fn lifecycle_of(
        &self,
        rec: &Record,
    ) -> Result<Option<(&Lifecycle, Option<&VariantRun>)>, KernelError> {
        let Some(base) = &self.lifecycle else {
            return Ok(None);
        };
        let Some(vs) = &self.variants else {
            return Ok(Some((base, None)));
        };
        let v = vs
            .of(|f| match rec.get(f) {
                Some(Value::Text(s)) => Some(s.as_str()),
                _ => None,
            })
            .ok_or_else(|| {
                KernelError::Invalid(Reason::new("lifecycle.no_variant").with("entity", self.name))
            })?;
        Ok(Some((&v.lifecycle, Some(v))))
    }
}

/// A relation as row flags see it ([`Kernel::related_seen`]).
#[derive(Clone)]
pub(crate) enum Seen {
    Value(cel_interpreter::Value),
    /// A linked record the caller does not see: checks that need it are left to the write.
    Unknown,
    /// More visible records than the declared maximum: the write is refused whatever the rest holds.
    TooMany,
}

impl Kernel {
    /// `related`: the relations `names` of `cur`, read in this transaction under the caller's view rule and
    /// locked `FOR SHARE` until commit (relations in name order, rows in id order: rule R2, see `unit!`), so the
    /// rule checked is the rule that holds when the write lands. A related record that exists but that the caller
    /// may not see refuses the write (403): a rule is never judged on a partial picture, and a hidden record never
    /// decides a 409.
    pub(crate) async fn related(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        cur: &Record,
        names: &BTreeSet<String>,
        as_kernel: bool,
    ) -> Result<cel_interpreter::Value, KernelError> {
        let mut out = HashMap::new();
        for name in names {
            let v = self.related_one(s, ctx, t, cur, name, as_kernel).await?;
            out.insert(name.clone(), v);
        }
        Ok(out.into())
    }

    /// One relation of `cur` as the caller reads it (see [`Kernel::related`]): `Forbidden` when a related record
    /// is hidden from the caller, `command.related_too_many` past the declared maximum.
    pub(crate) async fn related_one(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        cur: &Record,
        name: &String,
        as_kernel: bool,
    ) -> Result<cel_interpreter::Value, KernelError> {
        let rel = t
            .relations
            .get(name)
            .ok_or_else(|| KernelError::Config(format!("{}: no relation {name}", t.name)))?;
        let target = self.internal(rel.table)?;
        let max = if rel.many { self.limits.related } else { 1 };
        let mut rows = vec![];
        // A relation into a module's entity reads nothing for a tenant with that module off (G78, checked at load:
        // a platform entity's relation into a module is many), as a count counts nothing: its records are not there.
        if !self.relation_on(s, ctx, rel).await? {
            return Ok(cel_interpreter::Value::List(Arc::new(rows)));
        }
        // `read: visible` (record rules asking whether a visible row exists, checked at load): only the rows the
        // caller sees are read, locked and counted; a hidden row neither refuses the write nor counts, so the answer
        // never depends on it (same answer for hidden and unknown).
        if rel.visible && !as_kernel {
            let view = match &target.access {
                Some(_) => self.residual(s, ctx, target, "view")?,
                None => Residual::Never,
            };
            if let (Some(q), false) = (rel.lookup(cur), view == Residual::Never) {
                let q = q.order(target.id_column, Dir::Asc).limit(max + 1);
                let built = self.select_current(target, ctx.tenant, &q, &view)?;
                let built = if s.write {
                    query::for_share(built)
                } else {
                    built
                };
                let seen = s.tx.query(&built).await?;
                if seen.len() > max as usize {
                    return Err(KernelError::Refused(
                        refused("command.related_too_many")
                            .with("relation", name.as_str())
                            .with("max", max),
                    ));
                }
                for row in &seen {
                    rows.push(command::record_cel(target, &db::decode(target, row)?));
                }
            }
            return Ok(if rel.many {
                cel_interpreter::Value::List(Arc::new(rows))
            } else {
                rows.pop().unwrap_or(cel_interpreter::Value::Null)
            });
        }
        for q in self.relation_lookups(s, ctx, rel, cur, false).await? {
            let q = q.order(target.id_column, Dir::Asc).limit(max + 1);
            // A write locks the rows its checks read; a read-only session (row flags) reads them as they are.
            let built = self.select_current(target, ctx.tenant, &q, &Residual::Always)?;
            let built = if s.write {
                query::for_share(built)
            } else {
                built
            };
            let all = s.tx.query(&built).await?;
            // Every lookup of a relation through a list adds up (G78): one maximum for them all. A list of ids on the
            // record itself has the maximum for each id: how many it names is not how many one of them reaches.
            let before = if rel.through.is_some() { rows.len() } else { 0 };
            if before + all.len() > max as usize {
                return Err(KernelError::Refused(
                    refused("command.related_too_many")
                        .with("relation", name.as_str())
                        .with("max", max),
                ));
            }
            let view = match &target.access {
                // A dependent's rule checked again on another record's write reads as the kernel (see
                // `integrity::check_dependents`): integrity holds whoever writes.
                _ if as_kernel => Residual::Always,
                // A fixed link to a parent declared `read: kernel` (checked at load): the caller chose
                // nothing, so the child is held to its parent whoever writes it.
                _ if rel.kernel_read => Residual::Always,
                // What a rule may know of a person's record, whoever writes: the declared fields only, below.
                _ if !rel.facts.is_empty() => Residual::Always,
                Some(_) => self.residual(s, ctx, target, "view")?,
                None => Residual::Never,
            };
            let existing = all.len();
            let visible = match view {
                Residual::Never => vec![],
                Residual::Always => all,
                Residual::Conditional(_) => {
                    s.tx.query(&self.select_current(target, ctx.tenant, &q, &view)?)
                        .await?
                }
            };
            if visible.len() != existing {
                return Err(KernelError::Forbidden);
            }
            for row in &visible {
                let mut r = db::decode(target, row)?;
                if !rel.facts.is_empty() {
                    r.retain(|c, _| rel.facts.contains(&c.as_str()));
                }
                rows.push(command::record_cel(target, &r));
            }
        }
        let v = if rel.many {
            cel_interpreter::Value::List(Arc::new(rows))
        } else {
            rows.pop().unwrap_or(cel_interpreter::Value::Null)
        };
        Ok(v)
    }

    /// Are the modules of `rel`'s target and hop on for the caller's tenant ([`Kernel::module_on`])?
    pub(crate) async fn relation_on(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        rel: &crate::catalog::Relation,
    ) -> Result<bool, KernelError> {
        if !self
            .module_on(&s.tx, ctx.tenant, self.internal(rel.table)?)
            .await?
        {
            return Ok(false);
        }
        match &rel.through {
            Some(th) => {
                self.module_on(&s.tx, ctx.tenant, self.internal(th.table)?)
                    .await
            }
            None => Ok(true),
        }
    }

    /// The lookups of relation `rel` from `cur`: its one lookup ([`crate::catalog::Relation::lookup`]), or, for a
    /// relation through a list (G78), one for each key the hop gives (`to` equal to the key, and the relation's
    /// `where`). The hop's rows are read under the caller's view; one the caller cannot see refuses
    /// (`Forbidden`, as a hidden related record does), or with `visible_only` gives no key. More hop rows than the
    /// related-read maximum refuse (`command.related_too_many`).
    pub(crate) async fn relation_lookups(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        rel: &crate::catalog::Relation,
        cur: &Record,
        visible_only: bool,
    ) -> Result<Vec<kernel_api::ListQuery>, KernelError> {
        let Some(th) = &rel.through else {
            return Ok(rel.lookups(cur));
        };
        let Some(Value::Uuid(on)) = cur.get(rel.on) else {
            return Ok(vec![]);
        };
        let via = self.internal(th.table)?;
        let max = self.limits.related;
        let view = match &via.access {
            Some(_) => self.residual(s, ctx, via, "view")?,
            None => Residual::Never,
        };
        let read = |access: &Residual| query::select_hop(via, ctx.tenant, th, *on, access, max + 1);
        let seen = match view {
            Residual::Never => vec![],
            ref v => s.tx.query(&read(v)?).await?,
        };
        if !visible_only {
            let all = s.tx.query(&read(&Residual::Always)?).await?;
            if all.len() > max as usize {
                return Err(KernelError::Refused(
                    refused("command.related_too_many")
                        .with("relation", th.table)
                        .with("max", max),
                ));
            }
            if all.len() != seen.len() {
                return Err(KernelError::Forbidden);
            }
        }
        let mut keys: Vec<uuid::Uuid> = vec![];
        for row in seen.iter().take(max as usize) {
            let r = db::decode(via, row)?;
            let found: Vec<uuid::Uuid> = if th.reverse {
                match r.get(th.by) {
                    Some(Value::Uuid(u)) => vec![*u],
                    _ => vec![],
                }
            } else {
                match r.get(th.list) {
                    Some(Value::Json(serde_json::Value::Array(items))) => items
                        .iter()
                        .filter_map(|i| i.as_str().and_then(|x| x.parse().ok()))
                        .collect(),
                    _ => vec![],
                }
            };
            for k in found {
                if !keys.contains(&k) {
                    keys.push(k);
                }
            }
        }
        Ok(keys
            .into_iter()
            .map(|k| {
                rel.where_eq.iter().fold(
                    kernel_api::ListQuery::default().filter(
                        rel.to,
                        kernel_api::Op::Eq,
                        Value::Uuid(k),
                    ),
                    |q, (tc, lit)| q.filter(tc, kernel_api::Op::Eq, Value::Text(lit.clone())),
                )
            })
            .collect())
    }

    /// One relation of `cur` as the caller sees it, for row flags: only related records under the caller's own
    /// view (never the kernel's rights, never a lock), so nothing the caller cannot see changes the answer.
    /// `Unknown`: a single link whose key the caller sees but whose record they do not; `TooMany`: more visible
    /// records than the declared maximum.
    pub(crate) async fn related_seen(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        cur: &Record,
        name: &String,
    ) -> Result<Seen, KernelError> {
        let rel = t
            .relations
            .get(name)
            .ok_or_else(|| KernelError::Config(format!("{}: no relation {name}", t.name)))?;
        let target = self.internal(rel.table)?;
        let max = if rel.many { self.limits.related } else { 1 };
        let mut rows = vec![];
        if !self.relation_on(s, ctx, rel).await? {
            return Ok(Seen::Value(cel_interpreter::Value::List(Arc::new(rows))));
        }
        let lookups = self.relation_lookups(s, ctx, rel, cur, true).await?;
        let found = !lookups.is_empty();
        for q in lookups {
            let view = match &target.access {
                Some(_) => self.residual(s, ctx, target, "view")?,
                None => Residual::Never,
            };
            if view != Residual::Never {
                let q = q.order(target.id_column, Dir::Asc).limit(max + 1);
                for row in
                    s.tx.query(&self.select_current(target, ctx.tenant, &q, &view)?)
                        .await?
                        .iter()
                {
                    rows.push(command::record_cel(target, &db::decode(target, row)?));
                }
            }
        }
        if rows.len() > max as usize {
            return Ok(Seen::TooMany);
        }
        if found && !rel.many && rows.is_empty() {
            return Ok(Seen::Unknown);
        }
        Ok(Seen::Value(if rel.many {
            cel_interpreter::Value::List(Arc::new(rows))
        } else {
            rows.pop().unwrap_or(cel_interpreter::Value::Null)
        }))
    }

    /// Lifecycle check of a change of `cur` to `to` (409 with `code` when the state does not allow it).
    pub(crate) fn check_transition(
        t: &Table,
        ctx: &RequestCtx,
        cur: &Record,
        to: &str,
        allowed_from: Option<&[String]>,
        code: &str,
    ) -> Result<String, KernelError> {
        let (lc, _) = t.lifecycle_of(cur)?.ok_or(KernelError::Forbidden)?;
        let from = text_of(cur, &lc.field).unwrap_or_default();
        let ok = match allowed_from {
            Some(list) => list.contains(&from),
            None => from == to || lc.allows(&from, to, cause_name(ctx.cause)),
        };
        if !ok {
            return Err(KernelError::Refused(
                refused(code)
                    .with("entity", t.name)
                    .with("from", from.as_str())
                    .with("to", to)
                    .with("cause", ctx.cause.as_str()),
            ));
        }
        Ok(from)
    }

    /// Variables for guards and locks of `cur`, with the relations `srcs` read.
    pub(crate) async fn env<'a>(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        cur: &Record,
        srcs: impl Iterator<Item = &'a str>,
    ) -> Result<command::Env, KernelError> {
        let names = command::relations_read(srcs);
        let related = self.related(s, ctx, t, cur, &names, false).await?;
        Ok(command::Env::new(t, cur, ctx, self.clock.now(ctx.tenant)).with("related", related))
    }

    /// The setting of each instant of `t` the guards of `cmds` name, and of their pauses (`not_again`), as this
    /// transaction sees it: read once for a command, once for a page of rows. A value that is no int is left out.
    pub(crate) async fn instant_offsets<'a>(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        cmds: impl Iterator<Item = &'a manifest::CommandDecl>,
    ) -> Result<command::Offsets, KernelError> {
        let (mut named, mut keys) = (std::collections::BTreeSet::new(), vec![]);
        for c in cmds {
            let guards = c.guards.iter();
            named.extend(guards.flat_map(|g| manifest::cel::selected(&g.require, "instants")));
            keys.extend(c.not_again.iter().map(|p| (&p.within_key, &p.within_key)));
        }
        let instants = t.instants.iter().filter(|i| named.contains(&i.name));
        keys.extend(instants.map(|i| (&i.name, &i.offset_key)));
        let mut out = command::Offsets::new();
        for (name, key) in keys {
            if let Some(v) = self.setting_in_str(&s.tx, ctx.tenant, key).await?.as_i64() {
                out.insert(name.clone(), v);
            }
        }
        Ok(out)
    }

    pub(crate) async fn k_command(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        name: &str,
        inputs: Record,
        fields: Record,
    ) -> Result<Record, KernelError> {
        unit!(self, ctx, true, |s| self
            .s_command(s, ctx, entity, id, name, inputs.clone(), fields.clone())
            .await)
    }

    /// Order of checks (ADR 024): malformed inputs (422) need no record; then 404 when not visible, 409 when the
    /// state, a guard or a lock forbids it, 403 when the access rules do. Nothing is written before the last check.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn s_command(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        name: &str,
        inputs: Record,
        mut fields: Record,
    ) -> Result<Record, KernelError> {
        let t = self.exposed(entity)?;
        // An `always_runs` flow does what the pack owes with the module off too.
        if !s.owed {
            self.module_gate(&s.tx, ctx.tenant, t).await?;
        }
        let cmd = t.commands.get(name).ok_or_else(|| {
            KernelError::Invalid(
                Reason::new("command.unknown")
                    .with("entity", entity)
                    .with("command", name),
            )
        })?;
        // A command that carries fields of its own was computed from a version and must say which (GT13); a bare
        // transition is checked on the locked row (`from`, guards) and may carry one.
        let version = integrity::take_version(t, &mut fields);
        // A command that moves a state needs the lifecycle; one without `to` (module_only, checked at load) has none.
        let state_field = match (&cmd.to, &t.lifecycle) {
            (Some(_), None) => return Err(KernelError::Forbidden),
            (_, lc) => lc.as_ref().map(|lc| lc.field.as_str()),
        };
        if !cmd.by.contains(&cause_name(ctx.cause)) {
            return Err(KernelError::Refused(
                refused("command.cause_not_allowed")
                    .with("command", name)
                    .with("cause", ctx.cause.as_str()),
            ));
        }
        // ADR 004: someone acting on behalf may fill steps, never perform a subject-only one.
        if cmd.subject_only && ctx.actor != ctx.subject {
            return Err(KernelError::Refused(
                refused("command.subject_only").with("command", name),
            ));
        }
        // Every refusal of the command's fields and inputs at once (422, planning step 5), before the record is read.
        let mut bad = self.json_refusals(t, &fields);
        let (expected, typed) = match version {
            Ok(v) => (v, true),
            Err(KernelError::Invalid(r)) => {
                bad.push(r);
                (None, false)
            }
            Err(e) => return Err(e),
        };
        // The lifecycle field and the command's declared `set` fields are the kernel's to write.
        bad.extend(
            fields
                .keys()
                .filter(|f| state_field == Some(f.as_str()) || cmd.set.contains_key(*f))
                .map(|f| Reason::new("field.kernel_owned").with("field", f.as_str())),
        );
        // Nor any command's subject: `fields` of one command must not hand another to someone else.
        bad.extend(subjects_fixed(t, &fields));
        bad.extend(variants_fixed(t, &fields));
        // A command sets only the fields its blueprint declares (no update smuggled through a transition).
        bad.extend(fields.keys().filter(|f| !cmd.fields.contains(f)).map(|f| {
            Reason::new("command.field_not_allowed")
                .with("command", name)
                .with("field", f.as_str())
        }));
        bad.extend(query::field_refusals(t, &fields, false));
        let (inputs, input_bad) = command::input_refusals(name, cmd, &inputs);
        bad.extend(input_bad);
        if typed && !fields.is_empty() {
            keep(&mut bad, integrity::version_required(t, expected))?;
        }
        invalid_all(bad)?;
        self.hold_sources(s, ctx, t, id.0, &fields).await?;
        let cur = self.current(s, ctx, t, id.0, expected).await?;
        // The command's form rules on its inputs (ADR 033): what a rule hides is gone before anything reads it.
        let mut asked = cur.clone();
        asked.extend(fields.iter().map(|(k, v)| (k.clone(), v.clone())));
        let inputs = self
            .input_rules(s, ctx, t, (name, cmd), &asked, inputs)
            .await?;
        // The record's own list of an input with `choices` (G66): a value from another list is refused.
        command::check_choices(
            &command::choices_for(self, &s.tx, ctx.tenant, cmd, &cur).await?,
            &inputs,
        )?;
        // A command that sets or checks a field the caller may not see: one refusal whatever it holds, before the
        // state, subject, guards and locks read it (ADR 004 field masks).
        let mut touched = crate::masks::command_touches(t, cmd, &fields);
        touched.extend(self.dependent_reads(t, &crate::masks::command_writes(t, cmd, &fields))?);
        if !touched.is_empty() {
            crate::masks::refuse_hidden(self.internal_shown(s, ctx, t, id.0).await?, touched)?;
        }
        // Internal fields of related records its guards, `set`, locks and rules read: the same refusal, on the row
        // before and with the caller's fields, before any of them reads them.
        let mut given = cur.clone();
        given.extend(fields.iter().map(|(k, v)| (k.clone(), v.clone())));
        for row in [&*cur, &given] {
            let hidden = self
                .related_hidden(s, ctx, t, row, crate::masks::command_srcs(t, cmd))
                .await?;
            crate::masks::refuse_hidden(false, hidden)?;
        }
        let from = match &cmd.to {
            Some(to) => Some(Self::check_transition(
                t,
                ctx,
                &cur,
                to,
                Some(&cmd.from),
                cmd.refused
                    .as_deref()
                    .unwrap_or("lifecycle.transition_not_allowed"),
            )?),
            None => None,
        };
        if cmd.subject_only
            && let Some(sf) = &cmd.subject_field
            && cur.get(sf) != Some(&Value::Uuid(ctx.subject.0))
        {
            return Err(KernelError::Refused(
                refused("command.not_subject").with("command", name),
            ));
        }
        let srcs = cmd
            .guards
            .iter()
            .map(|g| g.require.as_str())
            .chain(command::only_ifs(cmd))
            .chain(cmd.set.values().map(String::as_str))
            .chain(t.locks.iter().map(|l| l.when.as_str()));
        let offsets = self.instant_offsets(s, ctx, t, [cmd].into_iter()).await?;
        let env = self
            .env(s, ctx, t, &cur, srcs)
            .await?
            .with("inputs", command::inputs_cel(cmd, &inputs))
            .with_instants(t, &offsets, &cur)
            .with(
                "settings",
                self.settings_read(s, ctx, cmd.settings.iter()).await?,
            );
        // Declared `requires` first (one refusal per empty field), then the guards.
        let mut given = cur.clone();
        given.extend(fields.iter().map(|(k, v)| (k.clone(), v.clone())));
        let mut asked = command::Asked::new();
        command::ask_fields(self, &s.tx, ctx.tenant, cmd, &mut asked).await?;
        command::check_requires(name, cmd, &asked, &given, &env)?;
        command::check_guards(name, cmd, &env)?;
        if let Some(p) = &cmd.not_again
            && !command::rested(cmd, &cur, &offsets, self.clock.now(ctx.tenant))
        {
            return Err(KernelError::Refused(
                refused(&p.refused).with("command", name),
            ));
        }
        let caller = fields.clone();
        fields.extend(command::set_fields(t, cmd, &env)?);
        // Every value written, the caller's and the command's own, points at a record the caller may see.
        self.check_refs(s, ctx, t, Some(&cur), &fields, cmd.subject_only)
            .await?;
        if let (Some(f), Some(to)) = (state_field, &cmd.to) {
            fields.insert(f.to_string(), Value::Text(to.clone()));
        }
        // Form rules (ADR 033), on the record as the command leaves it.
        let write = Sends::Command(id.0, cmd);
        let rules = self.rules_of(s, ctx, t, write).await?;
        // A command sends no field the agency added; a rule may read one.
        let own = OwnWrite::Row(id.0, &mut None);
        self.rule_write(s, ctx, (t, &rules), Some(&cur), &caller, &mut fields, own)
            .await?
            .map_or(Ok(()), Err)?;
        command::check_locks(
            t.locks.iter().filter(|l| l.binds(Some(name))),
            &command::changed(&cur, &fields),
            &command::later(&cur, &fields),
            &env,
        )?;
        // A membership a user changes by command is within their reach before and after (kernel `reach`).
        self.check_membership_write(s, ctx, t, &cur).await?;
        let mut after = cur.clone();
        after.extend(fields.iter().map(|(k, v)| (k.clone(), v.clone())));
        self.check_children_count(t, &after)?;
        crate::identity::ends_at_unchanged(t, &cur, &after)?;
        self.check_membership_write(s, ctx, t, &after).await?;
        let edit = self.edit_residual(s, ctx, t, crate::doers::Act::Command(name), &cur)?;
        // A module-only command that sets only the row's own person's fields (its `self_update` and `module_fields`,
        // as this call sets them, `set` included) runs under the self edit's grant too (ADR 032); any other, `edit`.
        let edit = if cmd.module_only {
            let mut sent = fields.clone();
            sent.retain(|k, _| caller.contains_key(k) || !crate::follows::copies(t, k));
            let fields = sent;
            self.update_residual(
                s,
                ctx,
                t,
                &fields,
                crate::self_edit::SelfWrite::Module,
                edit,
            )
            .await?
        } else {
            edit
        };
        // The agency's own lists of who runs it on this kind of record, and on this record.
        let by = t.doers.iter().flat_map(|d| d.commands.get(name)).collect();
        let edit = self.done_by_listed(s, ctx, t, ("edit", &by), &cur, edit)?;
        let edit = self.edit_by_listed(s, ctx, t, cmd, &asked, edit)?;
        self.may_edit(s, ctx, t, id.0, &edit).await?;
        // Read after the right to run it: only who may run the command learns of the person's choice.
        if let Some(h) = &cmd.honours
            && self
                .asks_not_to_be_told(&s.tx, ctx.tenant, (t, name), cur.get(&h.who))
                .await?
        {
            return Err(KernelError::Refused(
                refused(&h.refused).with("command", name),
            ));
        }
        // The module checks the command declares (ADR 047), in this session, on the change as it would be written.
        self.run_checks(s, ctx, (entity, name, cmd), &cur, &after)
            .await?;
        let gone = crate::files::cleared(cmd);
        let rec = self
            .apply(s, ctx, t, &cur, &fields, &gone, false, &edit)
            .await?;
        self.drop_files(s, ctx, t, id, &gone).await?;
        // A `ref_covers` reference the command writes, or the unit it moves, stays in its target's branch (after the
        // edit right and the write's reach check, as an update).
        self.check_ref_covers(s, ctx, t, &rec, &fields).await?;
        self.trail_change(
            &s.tx,
            ctx,
            t,
            id.0,
            name,
            from.clone(),
            cmd.to.clone(),
            Some(&inputs),
            Some((&cur, &rec)),
        )
        .await?;
        let ev = automations::WriteEvent {
            created: false,
            fields: crate::files::touched(t, &fields, &gone)
                .into_iter()
                .chain(crate::clears::emptied(t, &cur, &rec))
                .collect(),
            to: cmd.to.clone().filter(|to| from.as_ref() != Some(to)),
            from,
            command: Some(name.to_string()),
        };
        self.plan_on_write(s, ctx, t, &ev, &rec).await?;
        let w = crate::cascade::Trigger {
            command: Some((name, &inputs)),
            ev: &ev,
            before: Some(&cur),
            rec: &rec,
        };
        self.cascade(s, ctx, t, w).await?;
        self.mask_answer(s, ctx, t, rec).await
    }
}
