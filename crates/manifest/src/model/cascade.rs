//! Cascades over a relation (planning step 8, domain model §8 "occurrence parent/child", guard GD17): what a write
//! of one record does to the records a declared relation links it to, in the same unit of work. Generic for any
//! pair of blueprints; the kernel names no entity, field or state (`crates/kernel/src/cascade.rs`).
use super::*;

/// One cascade of a blueprint. Exactly one of six kinds:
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
/// - `assign` + `on_set`: when a write (a create included) changes one of the `on_set` fields, a field of each record of the
///   (`many`) relation is set to point at the record another relation finds (a pair's new referent becomes the follow-up
///   manager of its two people), by a plain update. Nothing is written when that relation finds none.
/// - `create`: when a record is created, one record of the (`many`) relation is created for each span of a setting
///   (a school year's terms), linked to it, as the same caller.
///
/// A command's cascade (the first two) and an `assign` may also narrow their writes, and any but `rederive` hand them over:
/// - `when`: CEL over the related record (`record`) and `now`; only the records it holds for are written.
/// - `run_as`: a declared principal of `automations.yaml`. The related records are then written as that principal,
///   with its policies only, never the caller's: the consequence is the pack's declaration, so someone who may make
///   the write needs no right of their own on what follows from it.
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
    /// With `rederive`: only the related record's `marks` are written again. Its status stays, even one its rules would
    /// no longer give (imported, or settled before a rule changed).
    #[serde(default)]
    pub marks_only: bool,
    /// Fields whose change asks for the `assign`, or for the `rederive` (none: a create, a change of state or of the
    /// relation's key).
    #[serde(default)]
    pub on_set: Vec<String>,
    /// Fixed inputs of `run`, as scalars (read as an automation's command inputs are).
    #[serde(default)]
    pub inputs: BTreeMap<String, String>,
    #[serde(default)]
    pub clear: Vec<String>,
    pub when: Option<String>,
    pub run_as: Option<String>,
    #[serde(default)]
    pub create: Option<CreateEach>,
    pub assign: Option<Assign>,
}

/// See [`CascadeDecl`]: `field` of each related record is given the id of the record `from` (a `many` relation of this
/// blueprint) finds: the first, by id, that `when` holds for (CEL over `record` and `now`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assign {
    pub field: String,
    pub from: String,
    pub when: Option<String>,
}

impl Assign {
    fn check(&self, m: &Manifest, b: &Blueprint, target: &Blueprint) -> Result<(), String> {
        let from = b.relations.get(&self.from).filter(|r| r.many);
        let from = from.ok_or_else(|| format!("assign: no many relation {}", self.from))?;
        let settable = (target.update.as_ref())
            .is_some_and(|u| u.fields.as_ref().is_none_or(|l| l.contains(&self.field)));
        let points = (target.field(&self.field))
            .is_some_and(|f| f.nullable && f.ref_to.as_deref() == Some(from.entity.as_str()));
        if !settable || !points {
            return Err(format!(
                "assign: {} is not a nullable reference to {} an update of {} may set",
                self.field, from.entity, target.entity
            ));
        }
        match (&self.when, m.blueprint(&from.entity)) {
            (Some(w), Some(x)) => holds(w, x).map_err(|e| format!("assign: when: {e}")),
            _ => Ok(()),
        }
    }
}

/// `when` is a boolean over a record of `x` and `now`.
fn holds(when: &str, x: &Blueprint) -> Result<(), String> {
    let env = crate::cel::Env::from([
        ("record".to_string(), crate::cel::record_ty("record", x)),
        ("now".to_string(), crate::cel::Ty::Timestamp),
    ]);
    crate::cel::check_bool(when, &env).map_err(|e| e.to_string())
}

/// See [`CascadeDecl`]. The spans of `setting` (type `span_set`) that meet the created record's own dates, cut to
/// them, each make one record.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateEach {
    pub setting: String,
    /// Only for a created record whose text fields equal these values.
    #[serde(default)]
    pub when: BTreeMap<String, String>,
    /// Text fields of each made record.
    #[serde(default)]
    pub set: BTreeMap<String, String>,
    /// Fields copied from the created record.
    #[serde(default)]
    pub copy: Vec<String>,
    /// The fields of both records that hold a span: its name, its first and its last day.
    pub name: String,
    pub from: String,
    pub to: String,
}

impl CreateEach {
    /// The setting is a span set, and each field exists on its side with the type it needs.
    fn check(&self, m: &Manifest, b: &Blueprint, target: &Blueprint) -> Result<(), String> {
        if m.key(&self.setting).map(|k| k.ty) != Some(KeyType::SpanSet) {
            return Err(format!("{} is not a span_set key", self.setting));
        }
        let ty = |x: &Blueprint, f: &str| x.field(f).map(|f| f.ty);
        let text = |x: &Blueprint, f: &str| ty(x, f) == Some(FieldType::Text);
        let day =
            |f: &str| ty(b, f) == Some(FieldType::Date) && ty(target, f) == Some(FieldType::Date);
        let bad = (self.when.keys().find(|f| !text(b, f)))
            .or_else(|| self.set.keys().find(|f| !text(target, f)))
            .or_else(|| {
                self.copy
                    .iter()
                    .find(|f| ty(b, f).is_none() || ty(b, f) != ty(target, f))
            })
            .or_else(|| [&self.from, &self.to].into_iter().find(|f| !day(f)))
            .or_else(|| Some(&self.name).filter(|f| !text(target, f)));
        bad.map_or(Ok(()), |f| Err(format!("create: {f} does not fit")))
    }
}

impl CascadeDecl {
    /// Does the cascade read or write records through relation `name`?
    pub(crate) fn follows(&self, name: &str) -> bool {
        self.relation == name || self.assign.as_ref().is_some_and(|a| a.from == name)
    }

    /// Its conditions, each with the relation whose records it is asked of.
    pub(crate) fn conditions(&self) -> impl Iterator<Item = (&str, &str)> {
        let own = self.when.as_deref().map(|w| (self.relation.as_str(), w));
        let from = (self.assign.as_ref()).and_then(|a| Some((a.from.as_str(), a.when.as_deref()?)));
        own.into_iter().chain(from)
    }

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
            self.create.is_some(),
            self.assign.is_some(),
        ];
        if kinds.iter().filter(|k| **k).count() != 1 {
            return Err(format!(
                "{what}: declare exactly one of command and run, command and clear, fields, rederive, create, assign"
            ));
        }
        if !self.in_states.is_empty() && self.fields.is_empty() {
            return Err(format!("{what}: `in` goes with fields"));
        }
        if self.command.is_none() && self.when.is_some() && self.assign.is_none() {
            return Err(format!("{what}: when goes with command or assign"));
        }
        if self.rederive && self.run_as.is_some() {
            return Err(format!(
                "{what}: run_as goes with command, fields or assign"
            ));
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
            holds(w, target).map_err(|e| format!("{what}: when: {e}"))?;
        }
        if !self.on_set.is_empty() && !self.rederive && self.assign.is_none() {
            return Err(format!("{what}: on_set goes with rederive or assign"));
        }
        if let Some(n) = self.on_set.iter().find(|n| b.field(n).is_none()) {
            return Err(format!("{what}: on_set: no field {n}"));
        }
        if self.marks_only && (!self.rederive || target.marks.is_empty()) {
            return Err(format!(
                "{what}: marks_only goes with rederive, on an entity with marks"
            ));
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
                "{what}: command, fields, create and assign cascades need a many relation"
            ));
        }
        if let Some(c) = &self.create {
            return c.check(m, b, target).map_err(|e| format!("{what}: {e}"));
        }
        if let Some(a) = &self.assign {
            if self.on_set.is_empty() || self.command.is_some() {
                return Err(format!("{what}: assign goes with on_set, not with command"));
            }
            return a.check(m, b, target).map_err(|e| format!("{what}: {e}"));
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
            let typed = |n: &str, ty| run.inputs.iter().any(|i| i.name == n && i.ty == ty);
            let given = |n: &str| {
                self.inputs.contains_key(n)
                    || own.inputs.iter().any(|o| o.name == n && typed(n, o.ty))
            };
            if let Some(i) = run
                .inputs
                .iter()
                .find(|i| crate::action_inputs::needed(i, given))
            {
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
