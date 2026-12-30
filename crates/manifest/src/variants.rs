//! Load-time checks of lifecycle variants, derived instants and derived statuses (ADR 018, planning step 9).
//! Everything that decides which lifecycle a record runs is settled here, so the kernel never meets a record
//! without a lifecycle or with two.
use std::collections::{BTreeSet, VecDeque};

use crate::model::*;
use crate::targets::{Audiences, Dimension, Targets};
use crate::{ManifestError, err};

/// Variable names derived rules already give; an instant may not take one.
const DERIVED_VARS: [&str; 4] = ["now", "related", crate::cel::PARTICIPATIONS_VAR, "deadline"];

fn ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Instants: identifier names that are no field or variable, a timestamp field, a declared int key.
pub(crate) fn instants(m: &Manifest, b: &Blueprint) -> Result<(), ManifestError> {
    let f = b.entity.as_str();
    let mut seen = BTreeSet::new();
    for i in &b.instants {
        if !ident(&i.name)
            || !seen.insert(i.name.as_str())
            || b.field(&i.name).is_some()
            || DERIVED_VARS.contains(&i.name.as_str())
        {
            return Err(err(
                f,
                format!(
                    "instant {}: malformed, repeated, or the name of a field or variable",
                    i.name
                ),
            ));
        }
        if b.field(&i.field).map(|x| x.ty) != Some(FieldType::Timestamp) {
            return Err(err(
                f,
                format!("instant {}: {} is not a timestamp field", i.name, i.field),
            ));
        }
        if m.key(&i.offset_key).map(|k| k.ty) != Some(KeyType::Int) {
            return Err(err(
                f,
                format!(
                    "instant {}: {} is not a declared int key",
                    i.name, i.offset_key
                ),
            ));
        }
    }
    Ok(())
}

/// Every derived status (the blueprint's and each variant's): known states, instants that are timestamp fields
/// or declared instants, rules that type-check against the runner's variables.
pub(crate) fn derived(
    m: &Manifest,
    b: &Blueprint,
    states: &BTreeSet<&str>,
) -> Result<(), ManifestError> {
    let f = b.entity.as_str();
    let env = crate::cel::derived_env(m, b, false);
    for d in b.all_derived() {
        if b.lifecycle.is_none() {
            return Err(err(f, "a derived status needs a lifecycle"));
        }
        for s in d
            .applies_in
            .iter()
            .chain(d.rules.iter().map(|r| &r.state))
            .chain(d.on_enter.iter().flat_map(|o| o.states.iter()))
        {
            if !states.contains(s.as_str()) {
                return Err(err(f, format!("derived: unknown state {s}")));
            }
        }
        for o in &d.on_enter {
            let states = o
                .states_key
                .iter()
                .flat_map(|k| o.states.iter().map(move |s| (k, s)));
            let asked = states.chain(o.listed.iter().map(|l| (&l.key, &l.value)));
            for (key, value) in asked {
                let fits = |k: &KeyDecl| k.ty == KeyType::TextList && k.allowed.contains(value);
                if !m.key(key).is_some_and(fits) {
                    return Err(err(
                        f,
                        format!("on_enter: {key} is no text_list key that may list {value}"),
                    ));
                }
            }
        }
        for o in &d.on_enter {
            let fits = |k: &KeyDecl, v: &String| k.ty == KeyType::Text && k.allowed.contains(v);
            if let Some(s) = &o.setting
                && !m.key(&s.key).is_some_and(|k| fits(k, &s.value))
            {
                let (key, value) = (&s.key, &s.value);
                return Err(err(
                    f,
                    format!("on_enter: {key} is no text key that may hold {value}"),
                ));
            }
        }
        for a in &d.at {
            let field = b.field(a).is_some_and(|x| x.ty == FieldType::Timestamp);
            if !field && !b.instants.iter().any(|i| &i.name == a) {
                return Err(err(
                    f,
                    format!("derived.at: {a} is neither a timestamp field nor a declared instant"),
                ));
            }
        }
        for r in &d.rules {
            crate::cel::check_bool(&r.when, &env)
                .map_err(|e| err(f, format!("derived rule {}: {e}", r.state)))?;
        }
    }
    let asked = b.timers.iter().filter_map(|t| t.listed.as_ref());
    for l in asked.chain(b.marks.iter().filter_map(|k| k.listed.as_ref())) {
        let fits = |k: &KeyDecl| k.ty == KeyType::TextList && k.allowed.contains(&l.value);
        if !m.key(&l.key).is_some_and(fits) {
            let e = format!("{} is no text_list key that may list {}", l.key, l.value);
            return Err(err(f, e));
        }
    }
    for k in &b.marks {
        mark(b, k, &env).map_err(|e| err(f, format!("mark {}: {e}", k.field)))?;
    }
    Ok(())
}

fn mark(b: &Blueprint, k: &Mark, env: &crate::cel::Env) -> Result<(), String> {
    let field = b
        .field(&k.field)
        .filter(|x| x.ty == FieldType::Text && x.nullable)
        .ok_or("not a nullable text field")?;
    if b.all_derived().next().is_none() {
        return Err("the blueprint derives no status".into());
    }
    let lists = [&b.create, &b.update];
    let mut set = lists.iter().filter_map(|l| l.as_ref()?.fields.as_ref());
    if set.any(|l| l.contains(&k.field))
        || b.commands.values().any(|c| c.set.contains_key(&k.field))
    {
        return Err("a create, an update or a command sets it".into());
    }
    let reads = |src: &str| {
        ["record", "before"]
            .iter()
            .any(|r| crate::cel::selected(src, r).contains(&k.field))
            || crate::cel::idents(src).contains(&k.field)
    };
    let rules = b.rules.iter().flat_map(|r| {
        std::iter::once(&r.require)
            .chain(&r.when)
            .map(|s| ("a record rule".to_string(), s.as_str()))
    });
    if let Some((place, _)) = (crate::visible::other_expressions(b)
        .into_iter()
        .chain(rules))
    .find(|(_, src)| reads(src))
    {
        return Err(format!("{place} reads it"));
    }
    for r in &k.rules {
        if !field.rules.options.contains(&r.value) {
            return Err(format!("{} is not one of its options", r.value));
        }
        for x in r.expressions() {
            crate::cel::check_bool(x, env).map_err(|e| format!("{}: {e}", r.value))?;
        }
    }
    Ok(())
}

/// What the derived statuses open ([`OnEnter::OPEN`]), once every blueprint is known to be sound.
pub(crate) fn opens(m: &Manifest) -> Result<(), ManifestError> {
    for b in &m.blueprints {
        let f = b.entity.as_str();
        for o in b.all_derived().flat_map(|d| &d.on_enter) {
            match &o.opens {
                // Opened by the entity's own module, whose code runs the job.
                Some(e)
                    if OnEnter::BEFORE_OTHERS.contains(&o.effect.as_str())
                        && opened_by_module(m, b, e) => {}
                Some(e) => {
                    if o.effect != OnEnter::OPEN || opened_by(m, b, e).is_none() {
                        return Err(err(
                            f,
                            format!(
                                "on_enter: {e} needs the effect {}, and a {e} that names one {f}, takes every other field it must have from its create, and is unique per {f}",
                                OnEnter::OPEN
                            ),
                        ));
                    }
                }
                None if o.effect == OnEnter::OPEN => {
                    return Err(err(f, format!("on_enter: {} needs its entity", o.effect)));
                }
                None => {}
            }
        }
        // The other way round: a module that declares such a job is the one it is planned for.
        for md in &m.modules {
            for o in &m.blueprints {
                let job = b.open_job(&o.entity);
                let planned = |x: &OnEnter| {
                    x.effect != OnEnter::OPEN && x.opens.as_deref() == Some(o.entity.as_str())
                };
                if md.provides.jobs.contains(&job)
                    && !b.all_derived().flat_map(|d| &d.on_enter).any(planned)
                {
                    return Err(err(
                        &md.id,
                        format!("jobs: {job}: no on_enter of {f} leaves it to a module"),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Does the module that provides `entity` declare the job that opens its records for `b`?
fn opened_by_module(m: &Manifest, b: &Blueprint, entity: &str) -> bool {
    let job = b.open_job(entity);
    m.module_of_job(&job).is_some_and(|x| {
        x.provides.jobs.contains(&job) && x.provides.entities.iter().any(|e| e == entity)
    })
}

/// The blueprint of `entity` and its field that names a record of `b`, when that alone creates one, once: the only
/// field that names one, every other field it must have filled by its create, and a unique index over it.
pub fn opened_by<'m>(
    m: &'m Manifest,
    b: &Blueprint,
    entity: &str,
) -> Option<(&'m Blueprint, &'m str)> {
    let o = m.blueprint(entity)?;
    let mut refs = o
        .fields
        .iter()
        .filter(|x| x.ref_to.as_deref() == Some(b.entity.as_str()));
    let (Some(by), None) = (refs.next(), refs.next()) else {
        return None;
    };
    // What the create copies from that record, by the relation its reference makes: a field it always has, or one a
    // record rule there asks for (a session names its pupil, unless it is of a kind that has none).
    let given = |src: &str| {
        let named = format!("record.{src} != null");
        b.field(src).is_some_and(|x| !x.nullable)
            || b.rules.iter().any(|r| r.require.contains(&named))
    };
    let (from, _) = o.relations.iter().find(|(_, r)| r.on == by.name)?;
    let copied = |field: &str| {
        let copy = o.create.as_ref().and_then(|c| c.copy.get(field));
        copy.and_then(|c| c.split_once('.'))
            .is_some_and(|(r, src)| r == from && given(src))
    };
    let state = o.lifecycle.as_ref().map(|lc| lc.field.as_str());
    let filled = o.fields.iter().all(|x| {
        x.nullable
            || x.default.is_some()
            || x.name == "id"
            || x.name == by.name
            || Some(x.name.as_str()) == state
            || copied(&x.name)
    });
    let once = o.indexes.iter().any(|i| {
        i.unique
            && i.where_eq.is_empty()
            && i.columns
                .iter()
                .all(|c| *c == "tenant_id" || *c == by.name || copied(c))
            && i.columns.contains(&by.name)
    });
    (filled && once).then_some((o, by.name.as_str()))
}

/// States reachable from `lc.initial` by its transitions and the blueprint's commands.
fn reachable<'a>(b: &'a Blueprint, lc: &'a Lifecycle) -> BTreeSet<&'a str> {
    let mut seen = BTreeSet::from([lc.initial.as_str()]);
    let mut q = VecDeque::from([lc.initial.as_str()]);
    while let Some(s) = q.pop_front() {
        let next = lc
            .transitions
            .iter()
            .filter(|t| t.from == s)
            .map(|t| t.to.as_str())
            .chain(
                b.commands
                    .values()
                    .filter(|c| c.from.iter().any(|x| x == s))
                    .filter_map(|c| c.to.as_deref()),
            );
        for n in next {
            if seen.insert(n) {
                q.push_back(n);
            }
        }
    }
    seen
}

/// No unreachable state: without variants, every state is reachable from the initial one; with variants, every
/// state is reachable in some variant, and no variant declares a transition out of a state it never reaches.
pub(crate) fn reachability(b: &Blueprint, states: &BTreeSet<&str>) -> Result<(), ManifestError> {
    let f = b.entity.as_str();
    let Some(base) = &b.lifecycle else {
        return Ok(());
    };
    let Some(vs) = &b.variants else {
        let seen = reachable(b, base);
        if let Some(s) = states.iter().find(|s| !seen.contains(*s)) {
            return Err(err(
                f,
                format!("state {s} is unreachable from {}", base.initial),
            ));
        }
        return Ok(());
    };
    let mut any = BTreeSet::new();
    for v in &vs.list {
        let t = targets_of(v);
        let c = b
            .variant_for(&t)
            .map_err(|e| err(f, e))?
            .ok_or_else(|| err(f, "variants need a lifecycle"))?;
        let seen = reachable(b, &c.lifecycle);
        if let Some(t) = v
            .transitions
            .iter()
            .find(|t| !seen.contains(t.from.as_str()))
        {
            return Err(err(
                f,
                format!(
                    "variant {}: transition {} -> {} leaves a state the variant never reaches",
                    v.applies_when.describe(),
                    t.from,
                    t.to
                ),
            ));
        }
        any.extend(seen.into_iter().map(str::to_string));
    }
    if let Some(s) = states.iter().find(|s| !any.contains(**s)) {
        return Err(err(f, format!("state {s} is unreachable in every variant")));
    }
    Ok(())
}

/// The targets a variant's own condition names (the context it was written for).
fn targets_of(v: &LifecycleVariant) -> Targets {
    let mut t = Targets::default();
    for (d, x) in v.applies_when.conditions() {
        t.set(d, x);
    }
    t
}

/// The variants of one blueprint: the fields that choose them, each variant's own declarations, one variant for
/// every value the fields allow, and the fields kept out of every later write.
pub(crate) fn variants(
    m: &Manifest,
    b: &Blueprint,
    states: &BTreeSet<&str>,
) -> Result<(), ManifestError> {
    let f = b.entity.as_str();
    let Some(vs) = &b.variants else {
        return Ok(());
    };
    let Some(lc) = &b.lifecycle else {
        return Err(err(f, "variants need a lifecycle"));
    };
    if vs.by.is_empty() || vs.list.is_empty() {
        return Err(err(f, "variants: `by` and `list` must not be empty"));
    }
    // The fields that choose: text, never null, a closed option list every value of which the vocabulary knows.
    let mut options: Vec<(Dimension, Vec<String>)> = vec![];
    let mut used = BTreeSet::new();
    for (dim, field) in &vs.by {
        let d = Dimension::parse(dim)
            .filter(|d| *d != Dimension::Audience && *d != Dimension::Platform)
            .ok_or_else(|| {
                err(
                    f,
                    format!(
                        "variants.by: {dim} is not a record dimension of the vocabulary ({})",
                        crate::targets::UNKNOWN_TARGET
                    ),
                )
            })?;
        let fd = b
            .field(field)
            .filter(|x| x.ty == FieldType::Text && !x.nullable && !x.rules.options.is_empty())
            .ok_or_else(|| {
                err(
                    f,
                    format!("variants.by: {field} is not a non-null text field with options"),
                )
            })?;
        if !used.insert(field.as_str()) || field == &lc.field {
            return Err(err(
                f,
                format!("variants.by: {field} is repeated or the lifecycle field"),
            ));
        }
        if let Some(o) = fd.rules.options.iter().find(|o| !m.targets.allows(d, o)) {
            return Err(err(
                f,
                format!(
                    "variants.by: {field} allows {o}, which is not a {dim} value of targets.yaml ({})",
                    crate::targets::UNKNOWN_TARGET
                ),
            ));
        }
        // Fixed at creation: a create can give it (or its default does), nothing after can change it.
        let creatable = b
            .create
            .as_ref()
            .is_none_or(|c| c.fields.as_ref().is_none_or(|f| f.contains(field)));
        if !creatable && fd.default.is_none() {
            return Err(err(
                f,
                format!("variants.by: {field} can neither be created nor defaults"),
            ));
        }
        if b.update
            .as_ref()
            .is_some_and(|u| u.fields.as_ref().is_some_and(|f| f.contains(field)))
        {
            return Err(err(
                f,
                format!("variants.by: {field} is fixed at creation; remove it from update.fields"),
            ));
        }
        if let Some((n, _)) = b
            .commands
            .iter()
            .find(|(_, c)| c.fields.contains(field) || c.set.contains_key(field))
        {
            return Err(err(
                f,
                format!("variants.by: {field} is fixed at creation; command {n} sets it"),
            ));
        }
        options.push((d, fd.rules.options.clone()));
    }
    let dims: BTreeSet<Dimension> = options.iter().map(|(d, _)| *d).collect();
    for v in &vs.list {
        let what = format!("variant {}", v.applies_when.describe());
        m.targets
            .check(&v.applies_when, Audiences::Roles)
            .map_err(|e| err(f, format!("{what}: {e}")))?;
        if let Some((d, _)) = v.applies_when.conditions().find(|(d, _)| !dims.contains(d)) {
            return Err(err(
                f,
                format!("{what}: {} is not one of variants.by", d.as_str()),
            ));
        }
        for s in v
            .initial
            .iter()
            .chain(&v.read_only)
            .chain(v.transitions.iter().flat_map(|t| [&t.from, &t.to]))
        {
            if !states.contains(s.as_str()) {
                return Err(err(f, format!("{what}: unknown state {s}")));
            }
        }
        if v.transitions.iter().any(|t| t.by.is_empty()) {
            return Err(err(f, format!("{what}: a transition has no cause")));
        }
    }
    // Every combination of the fields' values finds exactly one variant: no record without a lifecycle, and none
    // decided by order (`config.ambiguous_target`).
    // The fields' option lists are the pack's own closed lists, so the walk is as long as the pack makes it.
    let total = options
        .iter()
        .try_fold(1usize, |n, (_, o)| n.checked_mul(o.len()))
        .ok_or_else(|| err(f, "variants: too many value combinations"))?;
    for i in 0..total {
        let mut t = Targets::default();
        let mut rest = i;
        for (d, o) in &options {
            t.set(*d, &o[rest % o.len()]);
            rest /= o.len();
        }
        if let Err(e) = b.variant_for(&t) {
            return Err(err(
                f,
                format!("variants: {} -> {e}", crate::targets::describe_targets(&t)),
            ));
        }
    }
    Ok(())
}
