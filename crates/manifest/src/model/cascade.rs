//! Cascades over a relation (planning step 8, domain model §8 "occurrence parent/child", guard GD17): what a write
//! of one record does to the records a declared relation links it to, in the same unit of work. Generic for any
//! pair of blueprints; the kernel names no entity, field or state (`crates/kernel/src/cascade.rs`).
use super::*;

/// One cascade of a blueprint. Exactly one of three kinds:
/// - `command` + `run`: when `command` runs on a record, `run` runs on each record of the (`many`) relation that is
///   in one of `run`'s `from` states, with the inputs `run` declares, as the same caller. Records in other states
///   are left alone, so a replay changes nothing.
/// - `fields`: when a write (plain update or command) sets one of these fields, the new values are written to each
///   record of the (`many`) relation in one of the `in` states (all when empty), by a plain update.
/// - `rederive`: when the record is created or its lifecycle state changes, the record of the (one) relation has its
///   derived status computed again now (a derive job, like the ones its own instants plan).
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
}

impl CascadeDecl {
    /// Load checks: the relation exists with the right arity, the commands and fields exist on both sides with the
    /// same types, the `in` states are the target's, and every required input of `run` is an input of `command`.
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
            self.command.is_some() || self.run.is_some(),
            !self.fields.is_empty(),
            self.rederive,
        ];
        if kinds.iter().filter(|k| **k).count() != 1 {
            return Err(format!(
                "{what}: declare exactly one of command and run, fields, rederive"
            ));
        }
        if !self.in_states.is_empty() && self.fields.is_empty() {
            return Err(format!("{what}: `in` goes with fields"));
        }
        if self.rederive {
            if rel.many {
                return Err(format!("{what}: rederive needs a one relation"));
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
            if let Some(i) = run.inputs.iter().find(|i| {
                i.required && !own.inputs.iter().any(|o| o.name == i.name && o.ty == i.ty)
            }) {
                return Err(format!(
                    "{what}: {r} requires input {} that {c} lacks",
                    i.name
                ));
            }
            return Ok(());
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
