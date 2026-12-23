//! Cascades over a relation (planning step 8, domain model §8 "occurrence parent/child", guard GD17): what a write
//! of one record does to the records a declared relation links it to, in the same unit of work. Generic for any
//! pair of blueprints; the kernel names no entity, field or state (`crates/kernel/src/cascade.rs`).
use super::*;

/// One cascade of a blueprint. Exactly one of four kinds:
/// - `command` + `run`: when `command` runs on a record, `run` runs on each record of the (`many`) relation that is
///   in one of `run`'s `from` states, with the inputs `run` declares, as the same caller. Records in other states
///   are left alone, so a replay changes nothing. `inputs` gives `run` fixed values (an ended pair's sessions are
///   cancelled with one declared reason), which win over an input of the same name `command` was given.
/// - `command` + `clear`: when `command` runs on a record, these nullable fields of each record of the (`many`)
///   relation that has one of them set are emptied, by a plain update.
/// - `fields`: when a write (plain update or command) sets one of these fields, the new values are written to each
///   record of the (`many`) relation in one of the `in` states (all when empty), by a plain update.
/// - `rederive`: when the record is created or its lifecycle state changes, the record of the (one) relation has its
///   derived status computed again now (a derive job, like the ones its own instants plan). With `on_set`, only when
///   a write changes one of these fields (a session's outcome follows the attendance recorded for it).
///
/// A command's cascade (the first two) may also narrow and hand over its writes:
/// - `when`: CEL over the related record (`record`) and `now`; only the records it holds for are written.
/// - `run_as`: a declared principal of `automations.yaml`. The related records are then written as that principal,
///   with its policies only, never the caller's: the consequence is the pack's declaration, so someone who may run
///   the command needs no right of their own on what follows from it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CascadeDecl {
    /// A relation of this blueprint.
    pub relation: String,
    pub command: Option<String>,
    pub run: Option<String>,
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default, rename = "in")]
    pub in_states: Vec<String>,
    #[serde(default)]
    pub rederive: bool,
    /// Fields whose change asks for the `rederive` (none: a create, a change of state or of the relation's key).
    #[serde(default)]
    pub on_set: Vec<String>,
    /// Fixed inputs of `run`, as scalars (read as an automation's command inputs are).
    #[serde(default)]
    pub inputs: BTreeMap<String, String>,
    #[serde(default)]
    pub clear: Vec<String>,
    pub when: Option<String>,
    pub run_as: Option<String>,
}

impl CascadeDecl {
    /// Load checks: the relation exists with the right arity, the commands and fields exist on both sides with the
    /// same types, the `in` states are the target's, and every required input of `run` is an input of `command` or
    /// a fixed one.
    pub fn check(&self, m: &Manifest, b: &Blueprint) -> Result<(), String> {
        let what = format!("cascade over {}", self.relation);
        let rel = b
            .relations
            .get(&self.relation)
            .ok_or_else(|| format!("{what}: no such relation"))?;
        let target = m
            .blueprint(&rel.entity)
            .ok_or_else(|| format!("{what}: unknown entity {}", rel.entity))?;
        let kinds = [
            self.run.is_some() || (self.command.is_some() && self.clear.is_empty()),
            !self.clear.is_empty(),
            !self.fields.is_empty(),
            self.rederive,
        ];
        if kinds.iter().filter(|k| **k).count() != 1 {
            return Err(format!(
                "{what}: declare exactly one of command and run, command and clear, fields, rederive"
            ));
        }
        if !self.in_states.is_empty() && self.fields.is_empty() {
            return Err(format!("{what}: `in` goes with fields"));
        }
        if self.command.is_none() && (self.when.is_some() || self.run_as.is_some()) {
            return Err(format!("{what}: when and run_as go with command"));
        }
        if self.run.is_none() && !self.inputs.is_empty() {
            return Err(format!("{what}: inputs go with run"));
        }
        if let Some(p) = &self.run_as
            && m.principal(p).is_none()
        {
            return Err(format!("{what}: run_as {p} is not a declared principal"));
        }
        if let Some(w) = &self.when {
            let env = crate::cel::Env::from([
                (
                    "record".to_string(),
                    crate::cel::record_ty("record", target),
                ),
                ("now".to_string(), crate::cel::Ty::Timestamp),
            ]);
            crate::cel::check_bool(w, &env).map_err(|e| format!("{what}: when: {e}"))?;
        }
        if !self.on_set.is_empty() && !self.rederive {
            return Err(format!("{what}: on_set goes with rederive"));
        }
        if self.rederive {
            if rel.many {
                return Err(format!("{what}: rederive needs a one relation"));
            }
            if let Some(n) = self.on_set.iter().find(|n| b.field(n).is_none()) {
                return Err(format!("{what}: on_set: no field {n}"));
            }
            let derives = target.derived.is_some()
                || target
                    .variants
                    .iter()
                    .flat_map(|v| &v.list)
                    .any(|v| v.derived.is_some());
            return if derives {
                Ok(())
            } else {
                Err(format!("{what}: {} derives no status", rel.entity))
            };
        }
        if !rel.many {
            return Err(format!(
                "{what}: command and fields cascades need a many relation"
            ));
        }
        if let (Some(c), Some(r)) = (&self.command, &self.run) {
            let own = b
                .commands
                .get(c)
                .ok_or_else(|| format!("{what}: no command {c}"))?;
            let run = target
                .commands
                .get(r)
                .ok_or_else(|| format!("{what}: {} has no command {r}", rel.entity))?;
            crate::action_inputs::check_given(run, &self.inputs)
                .map_err(|e| format!("{what}: {r}: {e}"))?;
            // The writes of a declared principal are a flow's: the command must allow that cause.
            if self.run_as.is_some() && !run.by.contains(&CauseName::Flow) {
                return Err(format!("{what}: {r} cannot be run by a flow"));
            }
            if let Some(i) = run.inputs.iter().find(|i| {
                i.required
                    && !self.inputs.contains_key(&i.name)
                    && !own.inputs.iter().any(|o| o.name == i.name && o.ty == i.ty)
            }) {
                return Err(format!(
                    "{what}: {r} requires input {} that {c} lacks",
                    i.name
                ));
            }
            return Ok(());
        }
        if !self.clear.is_empty() {
            let Some(c) = &self.command else {
                return Err(format!("{what}: clear goes with command"));
            };
            if !b.commands.contains_key(c) {
                return Err(format!("{what}: no command {c}"));
            }
            // A plain update empties them, so each must be one a plain update may set.
            let closed = target.update.as_ref().and_then(|u| u.fields.as_ref());
            let settable = |n: &String| closed.is_none_or(|l| l.contains(n));
            return match self.clear.iter().find(|n| {
                **n == rel.to || !settable(n) || !target.field(n).is_some_and(|f| f.nullable)
            }) {
                Some(n) => Err(format!(
                    "{what}: {n} is not a nullable field an update of {} may set",
                    rel.entity
                )),
                None => Ok(()),
            };
        }
        if self.command.is_some() != self.run.is_some() {
            return Err(format!("{what}: command and run go together"));
        }
        let lifecycle = |x: &Blueprint| x.lifecycle.as_ref().map(|l| l.field.clone());
        for name in &self.fields {
            let (Some(a), Some(z)) = (b.field(name), target.field(name)) else {
                return Err(format!("{what}: {name} is not a field of both"));
            };
            if a.ty != z.ty
                || name == "id"
                || Some(name) == lifecycle(b).as_ref()
                || Some(name) == lifecycle(target).as_ref()
                || *name == rel.to
            {
                return Err(format!("{what}: {name} cannot be copied"));
            }
        }
        let states = target.lifecycle.as_ref();
        match self
            .in_states
            .iter()
            .find(|s| !states.is_some_and(|l| l.has_state(s)))
        {
            Some(s) => Err(format!("{what}: {s} is not a state of {}", rel.entity)),
            None => Ok(()),
        }
    }
}
