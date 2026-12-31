//! What a rule of an agency may name, read and hide (ADR 033 decisions 16 and 17).
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::ConfigKey;

use super::prove::{Proofs, TooMany, is_false};
use super::{AgencyRule, AgencyRules, Refusal, Why, condition, join};
use crate::form_rules::{
    self, FormRule, Get, PROPERTIES, WhenHidden, hidden_policy, internal, reads, resolve, slot,
};
use crate::form_rules_inputs as inputs;
use crate::model::{
    Blueprint, CauseName, CommandDecl, Field, FieldRules, FieldType, Manifest, UpdateDecl,
};
use crate::targets::{self, Audiences, Dimension};
use crate::tenant_fields::PREFIX;
use crate::{VERSION, cel};

/// A field the agency added (ADR 038), as rules see it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AgencyField {
    pub code: String,
    /// One of [`crate::tenant_fields::TYPES`].
    pub ty: String,
    /// The codes of a choice's values.
    pub options: Vec<String>,
    /// Beside whoever reads the record's internal fields.
    pub read_by: BTreeSet<String>,
    /// The record's own person answers it themself, so they read it too.
    pub by_person: bool,
}

/// The agency's fields, by entity.
pub type AgencyFields = BTreeMap<String, Vec<AgencyField>>;

impl AgencyRule {
    /// As the pack's own rules are resolved.
    pub(super) fn form(&self) -> FormRule {
        FormRule {
            id: self.id.clone(),
            fields: self.fields.clone(),
            applies_when: self.applies_when.clone(),
            visible: self.visible.clone(),
            required: self.required.clone(),
            read_only: self.read_only.clone(),
            when_hidden: self.when_hidden,
            settings: BTreeMap::new(),
        }
    }
}

/// `b` with the agency's fields among its own, named `x.<code>`: what the checks of the pack's rules read. A person may
/// write each of them.
fn with_fields(b: &Blueprint, own: &[AgencyField]) -> Blueprint {
    let mut out = b.clone();
    let label = b.label.clone();
    for f in own {
        let ty = match f.ty.as_str() {
            "int" => FieldType::Int,
            "decimal" => FieldType::Decimal,
            "date" => FieldType::Date,
            "bool" => FieldType::Bool,
            "choices" => FieldType::Json,
            _ => FieldType::Text,
        };
        let name = format!("{PREFIX}.{}", f.code);
        if let Some(l) = out.update.as_mut().and_then(|u| u.fields.as_mut()) {
            l.push(name.clone());
        }
        out.fields.push(Field {
            name,
            ty,
            nullable: true,
            label: label.clone(),
            rules: FieldRules {
                // A choice that has no value yet takes none: not a free text.
                options: match f.options.is_empty() && f.ty.starts_with("choice") {
                    true => vec![String::new()],
                    false => f.options.clone(),
                },
                multiple: f.ty == "choices",
                ..Default::default()
            },
            default: None,
            schema: None,
            ref_to: None,
            ref_edit: false,
            ref_member: false,
            ref_covers: None,
            ref_where: BTreeMap::new(),
            file: None,
            source: None,
        });
    }
    out
}

/// `record.x.<code>` beside what a pack rule reads.
fn env(m: &Manifest, b: &Blueprint, c: Option<&CommandDecl>) -> cel::Env {
    let mut out = form_rules::env(m, b);
    let nested = b.fields.iter().filter_map(|f| {
        let code = f.name.strip_prefix(PREFIX)?.strip_prefix('.')?;
        Some((code.to_string(), cel::field_ty(f.ty)))
    });
    let own = cel::Ty::Object(format!("record.{PREFIX}"), nested.collect());
    if let Some(cel::Ty::Object(_, fields)) = out.get_mut("record") {
        fields.retain(|f, _| !f.starts_with(&format!("{PREFIX}.")));
        fields.insert(PREFIX.into(), own);
    }
    if let Some(c) = c {
        out.insert("inputs".into(), cel::inputs_ty(c));
    }
    out
}

/// Who reads a field of the record: `None` whoever views it, else the readers of internal fields and these: roles, for a
/// field of the agency, and the record's own person, their guardian or who reads how to reach them. (What a summary
/// hides from its reader, the write itself asks.)
fn readers<'a>(b: &'a Blueprint, own: &'a [AgencyField], f: &str) -> Option<BTreeSet<&'a str>> {
    let code = f.strip_prefix(PREFIX).and_then(|c| c.strip_prefix('.'));
    if let Some(x) = code.and_then(|c| own.iter().find(|x| x.code == c)) {
        let own = x.by_person.then_some("$self");
        return Some(x.read_by.iter().map(String::as_str).chain(own).collect());
    }
    let a = b.access.as_ref().filter(|_| internal(b, f))?;
    let shown = [("$self", &a.self_view), ("$guardian", &a.guardian_view)];
    let shown = shown.into_iter().filter_map(|(who, v)| {
        let to = v.as_ref()?.fields.iter().any(|x| x == f);
        to.then_some(who)
    });
    let reach = a.contact_view.iter().any(|x| x == f);
    Some(shown.chain(reach.then_some("$contact")).collect())
}

/// The fields of `b` that something writes besides a person's own answer: a command's `set`, what a choice brings, a
/// copy at creation, another record's cascade. (What follows a record takes no such rule at all.)
fn written_for_them(m: &Manifest, b: &Blueprint) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = BTreeSet::new();
    out.extend(b.commands.values().flat_map(|c| c.set.keys().cloned()));
    // A timer, a call from outside or an automation answers for no one.
    let alone = |c: &&CommandDecl| c.by.iter().any(|by| *by != CauseName::User);
    let alone = b.commands.values().filter(alone);
    out.extend(alone.flat_map(|c| c.fields.iter().cloned()));
    out.extend(b.coded.iter().map(|c| c.field.clone()));
    out.extend(b.goes_last.iter().map(|g| g.field.clone()));
    // A module writes on its own what its writes and its commands take: which of it a person answered is not said here.
    let modules = b.create.iter().chain(&b.update).filter(|w| w.module_only);
    out.extend(modules.flat_map(|w| &w.fields).flatten().cloned());
    let by_module = b.commands.values().filter(|c| c.module_only);
    out.extend(by_module.flat_map(|c| c.fields.iter().cloned()));
    let names = b.fields.iter().map(|f| &f.name);
    out.extend(names.filter(|f| past_edge(b, f)).cloned());
    let made = b.create.iter();
    out.extend(made.flat_map(|c| c.copy.keys().cloned()));
    let fills = b.fields.iter().filter_map(|f| f.source.as_ref());
    let fills = fills.flat_map(|s| &s.fill).flat_map(|f| f.to());
    out.extend(fills.map(str::to_string));
    for from in &m.blueprints {
        for c in &from.cascades {
            let to = from.relations.get(&c.relation);
            if to.is_none_or(|r| r.entity != b.entity) {
                continue;
            }
            out.extend(c.fields.iter().chain(&c.clear).cloned());
            out.extend(c.assign.iter().map(|a| a.field.clone()));
            let made = c.create.iter();
            out.extend(made.flat_map(|x| {
                let each = [&x.name, &x.from, &x.to];
                x.set.keys().chain(&x.copy).chain(each).cloned()
            }));
        }
    }
    out
}

/// The fields a form of `b` keeps whatever an agency says (ADR 030 decision 5): those a create requires, and those a
/// command requires, under `requires` or any `requires_when` entry. An entry narrowed by a setting (`fields_key`)
/// counts whole: the agency may ask for any of them tomorrow.
pub fn kept_fields(b: &Blueprint) -> BTreeSet<String> {
    let mut out = required_fields(b);
    for c in b.commands.values() {
        out.extend(c.requires.iter().cloned());
        out.extend(
            c.requires_when
                .iter()
                .flat_map(|w| w.fields.iter().cloned()),
        );
    }
    out
}

/// The fields a create of `b` requires: not nullable, no default, not the id, not the lifecycle field (the rule of
/// `/v1/meta`'s `required`).
pub fn required_fields(b: &Blueprint) -> BTreeSet<String> {
    let state = |f: &Field| b.lifecycle.as_ref().is_some_and(|l| l.field == f.name);
    b.fields
        .iter()
        .filter(|f| !f.nullable && f.default.is_none() && f.name != "id" && !state(f))
        .map(|f| f.name.clone())
        .collect()
}

/// A field an update writes and the records edge takes from no one: a webhook or a flow writes it (presence, from joins).
fn past_edge(b: &Blueprint, f: &str) -> bool {
    let Some(u) = &b.update else {
        return false;
    };
    let lists = |l: &Option<Vec<String>>| l.as_ref().is_none_or(|l| l.iter().any(|x| x == f));
    u.edge_fields.is_some() && lists(&u.fields) && !lists(&u.edge_fields)
}

/// The fields a create or an update takes, where it lists them.
fn list(u: &Option<UpdateDecl>) -> Option<&Vec<String>> {
    u.as_ref()?.fields.as_ref()
}

/// An entity takes an agency's rules only where its create and its update list what they take: elsewhere a field the
/// kernel or a module writes by itself (a mark, a count) looks like a question, and a rule could ask for it.
pub(crate) fn may_open(b: &Blueprint) -> Result<(), String> {
    let lists = list(&b.create).is_some() && list(&b.update).is_some();
    if b.agency_rules.is_some() && !lists {
        return Err("its create and its update must each list their fields".into());
    }
    Ok(())
}

/// May a person write `f` of `b`: in a create, an update or with a command?
fn writable(b: &Blueprint, f: &Field) -> bool {
    let listed = |u: &Option<UpdateDecl>| list(u).is_some_and(|l| l.contains(&f.name));
    // Through a module's own form too.
    let asks = |c: &CommandDecl| c.by.contains(&CauseName::User);
    f.name != "id"
        && f.name != VERSION
        && !f.kernel_owned()
        && f.ty != FieldType::File
        && b.lifecycle.as_ref().is_none_or(|l| l.field != f.name)
        && (!past_edge(b, &f.name) && (listed(&b.create) || listed(&b.update))
            || (b.commands.values()).any(|c| asks(c) && c.fields.contains(&f.name)))
}

/// The rules of one entity, or of one of its commands, that hold together.
pub(super) struct Scope<'a> {
    pub(super) m: &'a Manifest,
    /// With the agency's fields among its own.
    pub(super) b: Blueprint,
    own: &'a [AgencyField],
    pub(super) command: Option<&'a CommandDecl>,
    env: cel::Env,
    written: BTreeSet<String>,
    kept: BTreeSet<String>,
}

impl<'a> Scope<'a> {
    fn new(
        m: &'a Manifest,
        entity: &str,
        command: Option<&str>,
        fields: &'a AgencyFields,
    ) -> Result<Self, (Why, String)> {
        let b = m
            .blueprints
            .iter()
            .find(|b| b.entity == entity)
            .ok_or_else(|| (Why::Unknown, format!("no entity {entity}")))?;
        if b.agency_rules != Some(AgencyRules::Open) {
            return Err((Why::NotOpen, format!("{entity} takes no rules")));
        }
        let command = match command {
            None => None,
            Some(c) => {
                let found = b.commands.get(c);
                Some(found.ok_or_else(|| (Why::Unknown, format!("no command {c}")))?)
            }
        };
        let own = fields.get(entity).map(Vec::as_slice).unwrap_or_default();
        let wide = with_fields(b, own);
        Ok(Scope {
            m,
            own,
            command,
            env: env(m, &wide, command),
            written: written_for_them(m, b),
            kept: kept_fields(b),
            b: wide,
        })
    }

    /// The pack's rules on the same questions.
    fn pack(&self) -> &[FormRule] {
        match self.command {
            Some(c) => &c.form_rules,
            None => &self.b.form_rules,
        }
    }

    /// The ids of the pack's rules on this entity, those of its commands included.
    fn packs_ids(&self) -> impl Iterator<Item = &String> {
        let of_commands = self.b.commands.values().flat_map(|c| &c.form_rules);
        self.b.form_rules.iter().chain(of_commands).map(|r| &r.id)
    }

    /// Rules that name as much and say different things to one person: each of them, since neither is the right one.
    fn ties(&self, f: &str, what: &str, get: Get, on: &[&AgencyRule], out: &mut Vec<Refusal>) {
        let forms: Vec<FormRule> = on.iter().map(|r| r.form()).collect();
        let name = format!("{what} of {f}");
        let told = |rules: &[FormRule]| {
            let entries = slot(rules, f, get);
            targets::check_slot(&self.m.targets, Audiences::Roles, &name, &entries).err()
        };
        if told(&forms).is_none() {
            return;
        }
        for (i, a) in forms.iter().enumerate() {
            let much = |r: &FormRule| r.applies_when.specificity();
            let more: Vec<FormRule> = (forms.iter())
                .filter(|c| much(c) > much(a))
                .cloned()
                .collect();
            let with = forms.iter().enumerate().find_map(|(j, b)| {
                let two = [a.clone(), b.clone()];
                let tied = i != j && much(a) == much(b) && told(&more).is_none();
                tied.then(|| told(&[more.as_slice(), &two].concat()))
                    .flatten()
            });
            out.extend(with.map(|e| on[i].refusal(Why::Tie, Some(f), e)));
        }
    }

    fn ways_max(&self) -> usize {
        let max = self.m.limit(ConfigKey("forms.rule_alternatives_max"));
        max.unwrap_or_default()
    }

    /// A field that is asked for, by these rules or with them, and never shown when it is, for one set of roles.
    /// Hidden from a role by the literal `false` is meant: whoever holds it is not asked.
    /// Which rules, each with the roles it is so for.
    fn unseen<'r>(
        &self,
        proofs: &Proofs,
        f: &str,
        on: &[&'r AgencyRule],
    ) -> Vec<(&'r AgencyRule, String)> {
        let mut out: Vec<(&AgencyRule, String)> = vec![];
        // On this field alone: a rule may name every field of the entity.
        let of = |rules: &[FormRule]| -> Vec<FormRule> {
            let on = rules.iter().filter(|r| r.fields.iter().any(|x| x == f));
            on.map(|r| FormRule {
                fields: vec![f.to_string()],
                ..r.clone()
            })
            .collect()
        };
        let own: Vec<FormRule> = on.iter().map(|r| r.form()).collect();
        let (pack, own) = (of(self.pack()), of(&own));
        // Who a rule binds is told by the roles it names: each such set, and each two of them together.
        let named: BTreeSet<BTreeSet<String>> = (pack.iter().chain(&own))
            .map(|r| {
                let roles = r.applies_when.conditions();
                roles.map(|(_, v)| v.to_string()).collect()
            })
            .chain([BTreeSet::new()])
            .collect();
        let two = named.iter().flat_map(|a| named.iter().map(move |b| a | b));
        for roles in two.collect::<BTreeSet<_>>() {
            // A tie is told by itself.
            let (Ok(p), Ok(a)) = (resolve(&pack, &roles), resolve(&own, &roles)) else {
                continue;
            };
            let Some(a) = a.get(f) else {
                continue;
            };
            let hidden = [
                p.get(f).and_then(|p| p.visible.as_deref()),
                a.visible.as_deref(),
            ];
            if hidden.into_iter().flatten().any(is_false) {
                continue;
            }
            let Ok(all) = join(p.get(f), a, false) else {
                continue;
            };
            let (Some(visible), Some(required)) = (all.visible, all.required) else {
                continue;
            };
            // Past a limit nothing is proven, and nothing refused.
            let never = proofs.meet(&visible, &required) == Ok(false);
            if never {
                let binds = |r: &&&AgencyRule| {
                    let mut asked = r.applies_when.conditions();
                    asked.all(|(_, v)| roles.contains(v))
                        && (r.visible.is_some() || r.required.is_some())
                };
                let one = on.iter().rfind(binds);
                if let Some(r) = one.filter(|r| out.iter().all(|(x, _)| x.id != r.id)) {
                    let who: Vec<&str> = roles.iter().map(String::as_str).collect();
                    let who = if who.is_empty() {
                        "everyone".into()
                    } else {
                        who.join(" and ")
                    };
                    out.push((r, who));
                }
            }
        }
        out
    }

    /// Questions that wait for each other, whoever they are asked: the pack's rules are in order by themselves.
    fn loops(&self, own: &[&AgencyRule], out: &mut Vec<Refusal>) {
        let read = |src: &String| match self.command {
            Some(_) => cel::selected(src, "inputs"),
            None => reads(&self.b.relations, src),
        };
        let mut needs: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
        let pack = self.pack().iter();
        for (fields, visible) in (pack.map(|r| (&r.fields, &r.visible)))
            .chain(own.iter().map(|r| (&r.fields, &r.visible)))
        {
            for f in fields {
                needs
                    .entry(f)
                    .or_default()
                    .extend(visible.iter().flat_map(read));
            }
        }
        // What the pack asks for stays shown (`join`), so an agency's condition waits for what the pack's reads.
        for f in own
            .iter()
            .filter(|r| r.visible.is_some())
            .flat_map(|r| &r.fields)
        {
            let asked = slot(self.pack(), f, PROPERTIES[1].1);
            let asked = asked.iter().flat_map(|e| read(e.value));
            needs.entry(f).or_default().extend(asked);
        }
        for r in own.iter().filter(|r| r.visible.is_some()) {
            for f in &r.fields {
                let mut in_it = waits(&needs, f);
                if !in_it.contains(f.as_str()) {
                    continue;
                }
                in_it.retain(|x| waits(&needs, x).contains(f.as_str()));
                // A rule on the field that waits for nothing in the loop has no part in it.
                let asked = slot(self.pack(), f, PROPERTIES[1].1);
                let asked = asked.iter().flat_map(|e| read(e.value));
                let mut its = r.visible.iter().flat_map(read).chain(asked);
                if !its.any(|x| in_it.contains(x.as_str())) {
                    continue;
                }
                let with = self.pack().iter().filter(|p| {
                    p.visible.is_some() && p.fields.iter().any(|x| in_it.contains(x.as_str()))
                });
                let with: Vec<&str> = with.map(|p| p.id.as_str()).collect();
                let e = format!("{f} waits for itself, rules of the pack in it: {with:?}");
                out.push(r.refusal(Why::Loop, Some(f), e));
            }
        }
    }

    /// Decision 17 and the pack rules' own list, on one condition.
    fn condition(&self, src: &str) -> Result<(), (Why, String)> {
        let parsed = condition(self.m, src)?;
        let gone = |what: &str, f: &str| (Why::Unknown, format!("no {what} {f}"));
        let stamp = |f: &str| [VERSION, "updated_at"].contains(&f);
        for f in reads_record(src) {
            if !stamp(&f) && f != PREFIX && self.b.field(&f).is_none() {
                return Err(gone("field", &f));
            }
        }
        for (r, f) in cel::selected_paths(src, "related") {
            let rel = self
                .b
                .relations
                .get(&r)
                .ok_or_else(|| gone("relation", &r))?;
            let t = self.m.blueprint(&rel.entity);
            if let Some(f) = f
                && !stamp(&f)
                && t.is_none_or(|t| t.field(&f).is_none())
            {
                return Err(gone("field", &format!("{r}.{f}")));
            }
        }
        if cel::selected_paths(src, "record").contains(&(PREFIX.into(), None)) {
            return Err((Why::Reads, format!("reads {PREFIX} whole, name a field")));
        }
        if let Some(e) = form_rules::stray_value(self.m, &self.b, &parsed) {
            return Err((Why::Unknown, e));
        }
        form_rules::check_expr(self.m, &self.b, &self.env, src).map_err(|e| (Why::Reads, e))?;
        if let Some(c) = self.command {
            inputs::codes_only(c, &parsed).map_err(|e| (Why::Unknown, e))?;
            inputs::masks(self.m, &self.b, src).map_err(|e| (Why::Reads, e))?;
        }
        Ok(())
    }

    /// Whoever is told of `f` by its form may read all that `src` reads (decision 8 for an agency's fields too).
    fn told(&self, f: Option<&str>, src: &str) -> Result<(), String> {
        let of = f.and_then(|f| readers(&self.b, self.own, f));
        for r in reads(&self.b.relations, src) {
            let Some(can) = readers(&self.b, self.own, &r) else {
                continue;
            };
            if of.as_ref().is_none_or(|of| !of.is_subset(&can)) {
                return Err(format!("{r} is read by fewer people than the question"));
            }
        }
        for (rel, f) in cel::selected_paths(src, "related") {
            let t = self.m.blueprint(&self.b.relations[&rel].entity);
            if let (Some(t), Some(f)) = (t, f)
                && internal(t, &f)
            {
                return Err(format!("reads internal field {rel}.{f}"));
            }
        }
        Ok(())
    }

    /// Everything refused of one rule, whatever the others say.
    fn one(&self, r: &AgencyRule, out: &mut Vec<Refusal>) {
        if let Some((d, _)) = r
            .applies_when
            .conditions()
            .find(|(d, _)| *d != Dimension::Audience)
        {
            let e = format!("{} is the app's word", d.as_str());
            out.push(r.refusal(Why::Reads, None, e));
            return;
        }
        if let Err(e) = self.m.targets.check(&r.applies_when, Audiences::Roles) {
            out.push(r.refusal(Why::Unknown, None, e));
            return;
        }
        let form = r.form();
        let before = out.len();
        for (what, get) in PROPERTIES {
            if let Some(src) = get(&form)
                && let Err((why, e)) = self.condition(src)
            {
                out.push(r.refusal(why, None, format!("{what}: {e}")));
            }
        }
        let max = self.ways_max();
        let proofs = Proofs::each(self, max);
        for (what, get) in PROPERTIES {
            let Some(src) = get(&form).filter(|_| out.len() == before) else {
                continue;
            };
            match proofs.alternatives(src) {
                // The literal is meant: a question nobody is asked.
                Ok(ways) if ways.is_empty() && !is_false(src) => {
                    out.push(r.refusal(
                        Why::Never,
                        None,
                        format!("{what}: no record makes it true"),
                    ));
                }
                Ok(_) => {}
                Err(TooMany) => {
                    let e = format!("{what}: more than {max} ways to hold");
                    out.push(r.refusal(Why::Limit, None, e));
                }
            }
        }
        // What follows reads the conditions.
        if out.len() > before {
            return;
        }
        let tells = |f: Option<&str>, out: &mut Vec<Refusal>| {
            // Who is asked by a command reads what everyone does, whatever an input is named.
            let of = f.filter(|_| self.command.is_none());
            for (_, get) in PROPERTIES {
                if let Some(Err(e)) = get(&form).map(|src| self.told(of, src)) {
                    out.push(r.refusal(Why::Reads, f, e));
                }
            }
        };
        // A place that goes tells everyone who sees the page (decision 18). Which places there are is not judged here.
        if r.fields.is_empty() {
            tells(None, out);
        }
        for f in &r.fields {
            if let Err((why, e)) = self.question(r, f) {
                out.push(r.refusal(why, Some(f), e));
                continue;
            }
            tells(Some(f), out);
        }
    }

    /// May `r` be on `f`?
    fn question(&self, r: &AgencyRule, f: &str) -> Result<(), (Why, String)> {
        if let Some(c) = self.command {
            let i = c.inputs.iter().find(|i| i.name == f);
            let i = i.ok_or_else(|| (Why::Unknown, format!("no input {f}")))?;
            if i.required || i.required_when.is_some() {
                return Err((Why::Blocks, format!("{f} is always asked")));
            }
            return Ok(());
        }
        let d = (self.b.field(f)).ok_or_else(|| (Why::Unknown, format!("no field {f}")))?;
        if !writable(&self.b, d) {
            return Err((Why::Reads, format!("{f} is not a field a form asks")));
        }
        let theirs = self.b.access.iter().any(|a| a.own_only.contains(&d.name));
        if theirs && r.required.is_some() {
            let e = format!("{f} is its own person's to answer, and theirs alone");
            return Err((Why::Blocks, e));
        }
        let follows = self.b.follows.iter().any(|x| x.fields.contains_key(f));
        if follows && (r.visible.is_some() || r.required.is_some()) {
            return Err((Why::Reads, format!("{f} follows another record")));
        }
        if r.visible.is_some() {
            if self.kept.contains(f) {
                return Err((Why::Blocks, format!("{f} is asked by the pack")));
            }
            let can = |fate, why| form_rules::hideable(&self.b, d, fate).map_err(|e| (why, e));
            can(WhenHidden::Keep, Why::Blocks)?;
            can(self.fate(r, f), Why::Fate)?;
        }
        Ok(())
    }

    /// What `r` says becomes of a hidden value of `f`, once joined.
    fn fate(&self, r: &AgencyRule, f: &str) -> WhenHidden {
        let none = match self.command {
            Some(_) => WhenHidden::Clear,
            None => WhenHidden::Keep,
        };
        let packs = !slot(self.pack(), f, PROPERTIES[0].1).is_empty();
        if packs {
            hidden_policy(self.pack(), f)
        } else {
            r.when_hidden.unwrap_or(none)
        }
    }

    /// Decision 16 on `f`, which `rules` hide.
    fn fates(&self, f: &str, rules: &[&AgencyRule], out: &mut Vec<Refusal>) {
        let hides = rules.iter().filter(|r| r.visible.is_some());
        let hides: Vec<&&AgencyRule> = hides.collect();
        let Some(first) = hides.first() else {
            return;
        };
        let packs = slot(self.pack(), f, PROPERTIES[0].1);
        let fate = self.fate(first, f);
        for r in &hides {
            let said = match r.when_hidden {
                None if packs.is_empty() => self.fate(r, f),
                said => said.unwrap_or(fate),
            };
            if said != fate {
                let e = format!("{f}: another rule says something else of a hidden value");
                out.push(r.refusal(Why::Fate, Some(f), e));
                return;
            }
        }
        if self.command.is_some() {
            if fate == WhenHidden::Keep {
                let e = "an input is cleared or refused: nothing is stored to keep";
                out.push(first.refusal(Why::Fate, Some(f), e));
            }
            return;
        }
        let asked = slot(self.pack(), f, PROPERTIES[1].1);
        let by_role = |x: &targets::Entry<String>| !x.when.is_empty();
        let of_role = hides.iter().find(|r| !r.applies_when.is_empty());
        let kept_because = if asked.iter().any(by_role) || of_role.is_some() {
            Some("who writes never erases")
        } else if !slot(self.pack(), f, PROPERTIES[2].1).is_empty()
            || (self.b.locks.iter()).any(|l| l.fields.is_empty() || l.fields.iter().any(|x| x == f))
        {
            Some("the pack locks it")
        } else if self.written.contains(f) {
            Some("something else than its question writes it")
        } else {
            None
        };
        if let Some(because) = kept_because
            && fate != WhenHidden::Keep
        {
            let e = format!("{f} keeps its value when hidden: {because}");
            out.push(of_role.unwrap_or(first).refusal(Why::Fate, Some(f), e));
        }
    }
}

/// Everything refused of `set` (decisions 14 to 19). What an agency should know and may still save (the pack's word
/// erases a value, a record rule reads a hidden field, a condition of the pack's joined to its own is past the limit)
/// comes with the console's own check (decision 21).
pub fn check(m: &Manifest, set: &[AgencyRule], fields: &AgencyFields) -> Vec<Refusal> {
    let mut out = vec![];
    let mut scopes: BTreeMap<(&str, Option<&str>), Vec<&AgencyRule>> = BTreeMap::new();
    for r in set {
        let at = (r.entity.as_str(), r.command.as_deref());
        scopes.entry(at).or_default().push(r);
    }
    for ((entity, command), rules) in scopes {
        let scope = match Scope::new(m, entity, command, fields) {
            Ok(s) => s,
            Err((why, e)) => {
                out.extend(rules.iter().map(|r| r.refusal(why, None, e.clone())));
                continue;
            }
        };
        let mut sound = vec![];
        for r in rules {
            let before = out.len();
            if scope.packs_ids().any(|id| *id == r.id) {
                out.push(r.refusal(Why::Format, None, "a rule of the pack has this id"));
            }
            scope.one(r, &mut out);
            if out.len() == before {
                sound.push(r);
            }
        }
        let before = out.len();
        let mut unseen = BTreeMap::new();
        let proofs = Proofs::together(&scope, scope.ways_max());
        let forms: Vec<FormRule> = sound.iter().map(|r| r.form()).collect();
        for f in form_rules::covered(&forms) {
            let on: Vec<&AgencyRule> = (sound.iter().copied())
                .filter(|r| r.fields.iter().any(|x| x == f))
                .collect();
            scope.fates(f, &on, &mut out);
            for (what, get) in PROPERTIES {
                scope.ties(f, what, get, &on, &mut out);
            }
            // Fields under the same rules are one question.
            let packs = scope.pack().iter();
            let packs = packs.filter(|r| r.fields.iter().any(|x| x == f));
            let ids = |r: &str| r.to_string();
            let under: (Vec<String>, Vec<String>) = (
                on.iter().map(|r| ids(&r.id)).collect(),
                packs.map(|r| ids(&r.id)).collect(),
            );
            let found = unseen.entry(under);
            for (r, who) in found.or_insert_with(|| scope.unseen(&proofs, f, &on)) {
                let e = format!("{f}: never shown when it is asked for, for {who}");
                out.push(r.refusal(Why::Unseen, Some(f), e));
            }
        }
        // A rule that is refused holds nobody up.
        sound.retain(|r| out[before..].iter().all(|x| x.rule != r.id));
        scope.loops(&sound, &mut out);
    }
    out
}

/// All that a question waits for, itself when it is in a loop.
fn waits<'a>(needs: &'a BTreeMap<&str, BTreeSet<String>>, f: &str) -> BTreeSet<&'a str> {
    let of = |x: &str| needs.get(x).into_iter().flatten().map(String::as_str);
    let mut all: BTreeSet<&str> = of(f).collect();
    let mut next: Vec<&str> = all.iter().copied().collect();
    while let Some(x) = next.pop() {
        next.extend(of(x).filter(|n| all.insert(n)));
    }
    all
}

/// The fields an expression reads of the record itself.
fn reads_record(src: &str) -> BTreeSet<String> {
    reads(&BTreeMap::new(), src)
}
