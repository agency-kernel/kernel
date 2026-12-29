//! Form rules (ADR 033): when a field of an entity is shown, required or read-only, declared once in the blueprint
//! (`form_rules`), enforced by the kernel on every write and served to forms by the entity metadata.
//!
//! This module holds the declaration, its load checks, the resolution of the rules for one role set (each property
//! of a field is a slot of ADR 011) and the order in which fields are decided. It evaluates nothing.
use std::collections::{BTreeMap, BTreeSet};

use cel_parser::ast::{Expr, IdedExpr};
use cel_parser::reference::Val;
use kernel_api::ConfigKey;
use serde::{Deserialize, Serialize};

use crate::cel;
use crate::model::{Blueprint, Field, FieldType, Manifest, RelationDecl, RelationRead, Scope};
use crate::targets::{self, AppliesWhen, Audiences, Dimension, Entry, Targets};
use crate::tenant_fields::PREFIX;

/// What a write does with the value of a field its rule hides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WhenHidden {
    /// The write stores the field's empty value: null, or its default when it is not nullable.
    #[default]
    Clear,
    /// The stored value stays; a write that changes it is refused.
    Keep,
    /// A write that would leave the field hidden with a value is refused.
    Refuse,
}

/// One entry of a blueprint's `form_rules`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormRule {
    pub id: String,
    pub fields: Vec<String>,
    /// The caller's roles only (`audience`): every other target is the client's word.
    #[serde(default)]
    pub applies_when: AppliesWhen,
    pub visible: Option<String>,
    pub required: Option<String>,
    pub read_only: Option<String>,
    /// With `visible` only.
    pub when_hidden: Option<WhenHidden>,
    /// Settings of the tenant the conditions read as `settings.<name>`: a name to a declared key (see [`settings_ty`]).
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
}

/// The conditions of one field for one role set, as the entity metadata serves them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct FieldForm {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only: Option<String>,
    /// Read-only too while it holds, but only once the stored value is filled: an agency's lock on a field that is
    /// asked for (decision 15).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only_once_filled: Option<String>,
    pub when_hidden: WhenHidden,
}

impl FieldForm {
    pub fn exprs(&self) -> impl Iterator<Item = &str> {
        [
            &self.visible,
            &self.required,
            &self.read_only,
            &self.read_only_once_filled,
        ]
        .into_iter()
        .filter_map(|e| e.as_deref())
    }
}

pub(crate) type Get = fn(&FormRule) -> Option<&String>;
pub(crate) const PROPERTIES: [(&str, Get); 3] = [
    ("visible", |r| r.visible.as_ref()),
    ("required", |r| r.required.as_ref()),
    ("read_only", |r| r.read_only.as_ref()),
];

pub(crate) fn slot<'a>(rules: &'a [FormRule], field: &str, get: Get) -> Vec<Entry<'a, String>> {
    rules
        .iter()
        .filter(|r| r.fields.iter().any(|f| f == field))
        .filter_map(|r| {
            get(r).map(|value| Entry {
                when: &r.applies_when,
                value,
            })
        })
        .collect()
}

pub(crate) fn covered(rules: &[FormRule]) -> BTreeSet<&str> {
    rules
        .iter()
        .flat_map(|r| r.fields.iter().map(String::as_str))
        .collect()
}

/// What the write does with `field` when hidden (one answer for every role, checked at load).
pub(crate) fn hidden_policy(rules: &[FormRule], field: &str) -> WhenHidden {
    rules
        .iter()
        .filter(|r| r.visible.is_some() && r.fields.iter().any(|f| f == field))
        .find_map(|r| r.when_hidden)
        .unwrap_or_default()
}

/// The conditions of each covered field for a principal holding `roles`. `Err` when two equally specific rules give
/// one property different values (refused at load; again here, never decided by order).
pub fn resolve(
    rules: &[FormRule],
    roles: &BTreeSet<String>,
) -> Result<BTreeMap<String, FieldForm>, String> {
    let t = Targets {
        audience: roles.clone(),
        ..Default::default()
    };
    let mut out = BTreeMap::new();
    for f in covered(rules) {
        let mut one = [None, None, None];
        for (i, (_, get)) in PROPERTIES.iter().enumerate() {
            one[i] = targets::resolve(&slot(rules, f, *get), &t)?.cloned();
        }
        let [visible, required, read_only] = one;
        if visible.is_some() || required.is_some() || read_only.is_some() {
            out.insert(
                f.to_string(),
                FieldForm {
                    visible,
                    required,
                    read_only,
                    read_only_once_filled: None,
                    when_hidden: hidden_policy(rules, f),
                },
            );
        }
    }
    Ok(out)
}

/// The fields of the record an expression reads: `record.<field>` (an agency's as `x.<code>`), and the record's own
/// side of each relation it reads (which record it finds follows those fields).
pub fn reads(relations: &BTreeMap<String, RelationDecl>, src: &str) -> BTreeSet<String> {
    let mut out = cel::selected(src, "record");
    if out.remove(PREFIX) {
        let own = cel::selected_paths(src, "record").into_iter();
        out.extend(
            own.filter(|(f, _)| f == PREFIX)
                .map(|(f, code)| match code {
                    Some(code) => format!("{f}.{code}"),
                    None => f,
                }),
        );
    }
    for rel in cel::selected(src, "related") {
        if let Some(r) = relations.get(&rel) {
            out.insert(r.on.clone());
            out.extend(r.also.values().cloned());
        }
    }
    out
}

/// An agency's rules one field at a time, silent on a hidden value where the pack's own word stands. `unsaid`: what
/// becomes of one when neither says it.
pub(crate) fn beside(
    pack: &[FormRule],
    agency: Vec<FormRule>,
    unsaid: WhenHidden,
) -> Vec<FormRule> {
    let hides = |f: &str| !slot(pack, f, PROPERTIES[0].1).is_empty();
    let each = agency.into_iter().flat_map(|r| {
        let fields = r.fields.clone().into_iter();
        fields.map(move |f| (f, r.clone()))
    });
    each.map(|(f, r)| FormRule {
        when_hidden: (!hides(&f)).then(|| r.when_hidden.unwrap_or(unsaid)),
        fields: vec![f],
        ..r
    })
    .collect()
}

/// The rules whose `visible` tells what a question waits for: the pack's, the agency's, and what the pack asks for
/// where the agency hides (it stays shown, `form_rules_agency::join`).
pub(crate) fn waiting(pack: &[FormRule], agency: &[FormRule]) -> Vec<FormRule> {
    let hidden = agency.iter().filter(|r| r.visible.is_some());
    let kept = hidden.flat_map(|r| r.fields.iter()).flat_map(|f| {
        let asked = slot(pack, f, PROPERTIES[1].1).into_iter();
        asked.map(|e| FormRule {
            fields: vec![f.clone()],
            visible: Some(e.value.clone()),
            ..Default::default()
        })
    });
    let kept: Vec<FormRule> = kept.collect();
    [pack, agency, &kept].concat()
}

/// [`resolve`], the agency's part joined to the pack's.
pub(crate) fn resolve_joined(
    pack: &[FormRule],
    agency: &[FormRule],
    asked: &BTreeSet<String>,
    roles: &BTreeSet<String>,
) -> Result<BTreeMap<String, FieldForm>, String> {
    let mut out = resolve(pack, roles)?;
    let own = resolve(agency, roles)?;
    let all = [pack, agency].concat();
    for (f, own) in own {
        let mut form = crate::form_rules_agency::join(out.get(&f), &own, asked.contains(&f))?;
        // One fate for every role: the pack's word stands where its own condition is for others.
        form.when_hidden = hidden_policy(&all, &f);
        out.insert(f, form);
    }
    Ok(out)
}

/// The rules of one entity as the kernel holds them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FormRules {
    pub rules: Vec<FormRule>,
    /// The covered fields, each after every field its `visible` reads.
    pub order: Vec<String>,
    /// The tenant settings the rules read, those of its commands included: `settings.<name>` to the key.
    pub settings: BTreeMap<String, String>,
    relations: BTreeMap<String, RelationDecl>,
    /// What the agency wrote beside them (ADR 033 decision 14), one field each.
    agency: Vec<FormRule>,
    /// The fields that someone is asked for: an agency's lock on one waits for its value.
    asked: BTreeSet<String>,
}

impl FormRules {
    /// Of a blueprint that passed [`check`] (an order that does not exist is refused there).
    pub fn of(b: &Blueprint) -> Self {
        FormRules {
            rules: b.form_rules.clone(),
            order: order(&b.form_rules, &b.relations).unwrap_or_default(),
            settings: every_rule(b).flat_map(|r| r.settings.clone()).collect(),
            relations: b.relations.clone(),
            ..Default::default()
        }
    }
    /// These with the rules of an agency that passed its checks.
    pub(crate) fn with_agency(
        &self,
        agency: Vec<FormRule>,
        asked: BTreeSet<String>,
    ) -> Result<Self, String> {
        let agency = beside(&self.rules, agency, WhenHidden::Keep);
        // A lock waits for a value on a field that anyone is asked for, whoever fills it.
        let asks = self.rules.iter().chain(&agency);
        let asks = asks.filter(|r| r.required.is_some());
        let asks = asks.flat_map(|r| r.fields.iter().cloned());
        Ok(FormRules {
            order: order(&waiting(&self.rules, &agency), &self.relations)?,
            asked: asked.into_iter().chain(asks).collect(),
            agency,
            ..self.clone()
        })
    }
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty() && self.agency.is_empty()
    }
    pub fn resolve(&self, roles: &BTreeSet<String>) -> Result<BTreeMap<String, FieldForm>, String> {
        resolve_joined(&self.rules, &self.agency, &self.asked, roles)
    }
    /// The fields an agency has a rule on.
    pub fn agencys(&self) -> BTreeSet<&str> {
        covered(&self.agency)
    }
    /// Does a rule of the agency say when `field` is shown?
    pub fn may_hide(&self, field: &str) -> bool {
        let mut on = self.agency.iter().filter(|r| r.visible.is_some());
        on.any(|r| r.fields.iter().any(|f| f == field))
    }
    /// Does a rule of the agency name a field it added (`x.<code>`)?
    pub fn names_own(&self) -> bool {
        let own = |f: &str| f.strip_prefix(PREFIX).is_some_and(|c| c.starts_with('.'));
        self.agency.iter().any(|r| {
            let reads = PROPERTIES.iter().filter_map(|(_, get)| get(r));
            r.fields.iter().any(|f| own(f))
                || reads.flat_map(|src| self.reads(src)).any(|f| own(&f))
        })
    }
    /// These, the agency's on the fields `binds` holds for alone (decision 17: a rule binds who can answer).
    pub fn binding(&self, binds: impl Fn(&str) -> bool) -> Self {
        let mut out = self.clone();
        out.agency.retain(|r| r.fields.iter().all(|f| binds(f)));
        out
    }
    /// These, without the agency's whose conditions read a field of `hidden`, or another record: whoever does not read
    /// it would learn from a refusal what it holds. With nothing hidden, all of them.
    pub fn without_reading(&self, hidden: &BTreeSet<&str>) -> Self {
        let mut out = self.clone();
        if hidden.is_empty() {
            return out;
        }
        out.agency.retain(|r| {
            let mut all = PROPERTIES.iter().filter_map(|(_, get)| get(r));
            all.all(|e| {
                let read = self.reads(e);
                cel::selected(e, "related").is_empty()
                    && read.iter().all(|f| !hidden.contains(f.as_str()))
            })
        });
        out
    }
    /// The pack's and the agency's, for what a write touches.
    fn all(&self) -> Vec<FormRule> {
        [self.rules.as_slice(), &self.agency].concat()
    }
    /// See [`reads`].
    pub fn reads(&self, src: &str) -> BTreeSet<String> {
        reads(&self.relations, src)
    }
    /// The fields a write of `written` may decide again, and every field their conditions read: what field masks
    /// count as touched by the write.
    pub fn touched(&self, written: &BTreeSet<&str>) -> BTreeSet<String> {
        let all = self.all();
        let decided = touched(&all, &self.relations, written);
        let read: Vec<String> = all
            .iter()
            .filter(|r| r.fields.iter().any(|f| decided.contains(f)))
            .flat_map(|r| PROPERTIES.iter().filter_map(|(_, get)| get(r)))
            .flat_map(|src| self.reads(src))
            .collect();
        decided.into_iter().chain(read).collect()
    }
    /// `written`, and every field such a write may clear.
    pub fn may_write<'a>(&'a self, written: &BTreeSet<&'a str>) -> BTreeSet<String> {
        let all = self.all();
        let mut out = touched(&all, &self.relations, written);
        out.retain(|f| {
            let hides = !slot(&all, f, PROPERTIES[0].1).is_empty();
            hides && hidden_policy(&all, f) == WhenHidden::Clear
        });
        out.extend(written.iter().map(|w| w.to_string()));
        out
    }
}

/// The covered fields a write of `written` decides again: each one it sets, and each one whose conditions read a
/// field it sets or may clear. Told from the names alone, for every role, so it says nothing of what a row holds.
pub fn touched(
    rules: &[FormRule],
    relations: &BTreeMap<String, RelationDecl>,
    written: &BTreeSet<&str>,
) -> BTreeSet<String> {
    let mut seen: BTreeSet<String> = written.iter().map(|w| w.to_string()).collect();
    let mut out = BTreeSet::new();
    let fields = covered(rules);
    loop {
        let before = out.len();
        for f in &fields {
            if out.contains(*f) {
                continue;
            }
            let hit = seen.contains(*f)
                || PROPERTIES.iter().any(|(_, get)| {
                    slot(rules, f, *get)
                        .iter()
                        .any(|e| reads(relations, e.value).iter().any(|x| seen.contains(x)))
                });
            if hit {
                out.insert(f.to_string());
                if hidden_policy(rules, f) == WhenHidden::Clear {
                    seen.insert(f.to_string());
                }
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// The covered fields in the order they are decided: a field after every field its `visible` reads. `Err` names a
/// field whose visibility depends on itself.
pub fn order(
    rules: &[FormRule],
    relations: &BTreeMap<String, RelationDecl>,
) -> Result<Vec<String>, String> {
    order_by(rules, |src| reads(relations, src))
}

/// [`order`], `reads` telling which of the covered names an expression reads.
pub(crate) fn order_by(
    rules: &[FormRule],
    reads: impl Fn(&str) -> BTreeSet<String>,
) -> Result<Vec<String>, String> {
    let needs: BTreeMap<&str, BTreeSet<String>> = covered(rules)
        .into_iter()
        .map(|f| {
            let r = slot(rules, f, PROPERTIES[0].1)
                .iter()
                .flat_map(|e| reads(e.value))
                .collect();
            (f, r)
        })
        .collect();
    let mut out: Vec<String> = vec![];
    while out.len() < needs.len() {
        let next = needs.iter().find(|(f, r)| {
            !out.iter().any(|o| o == *f)
                && r.iter()
                    .all(|x| !needs.contains_key(x.as_str()) || out.contains(x))
        });
        match next {
            Some((f, _)) => out.push(f.to_string()),
            None => {
                let stuck = needs.keys().find(|f| !out.iter().any(|o| o == *f));
                return Err(format!(
                    "the visibility of {} depends on itself",
                    stuck.copied().unwrap_or_default()
                ));
            }
        }
    }
    Ok(out)
}

/// The form rules of `b`: its fields' and its commands' inputs'.
fn every_rule(b: &Blueprint) -> impl Iterator<Item = &FormRule> {
    b.form_rules
        .iter()
        .chain(b.commands.values().flat_map(|c| &c.form_rules))
}

/// A blueprint's text without its `form_rules`, for a test that writes its own.
#[doc(hidden)]
pub fn without_rules(text: &str) -> String {
    let mut own = false;
    text.split_inclusive('\n')
        .filter(|l| {
            own = l.starts_with("form_rules:") || (own && l.starts_with([' ', '#']));
            !own
        })
        .collect()
}

/// `settings` of a rule: declared keys that hold one value for the whole tenant, of a type a condition reads. Never a
/// secret, since the form is told the value. One name means one key in the whole blueprint: a form gets one `settings`.
pub(crate) fn settings_ty(m: &Manifest, b: &Blueprint, r: &FormRule) -> Result<cel::Ty, String> {
    let read: BTreeSet<String> = PROPERTIES
        .iter()
        .filter_map(|(_, get)| get(r))
        .flat_map(|src| cel::selected(src, "settings"))
        .collect();
    let mut out = BTreeMap::new();
    for (name, key) in &r.settings {
        let at = |e: &str| format!("settings.{name}: {e}");
        let d = m
            .key(key)
            .ok_or_else(|| at(&format!("{key} is no declared key")))?;
        if d.secret {
            return Err(at(&format!("{key} is secret, a form would show it")));
        }
        if !d.scopes.contains(&Scope::Tenant)
            || d.scopes.contains(&Scope::OrgUnit)
            || !d.targets.is_empty()
        {
            return Err(at(&format!("{key} is not one value a tenant sets")));
        }
        let ty = cel::setting_ty(d.ty)
            .ok_or_else(|| at(&format!("{key} is no int, bool, text or text_list")))?;
        if every_rule(b).any(|o| o.settings.get(name).is_some_and(|k| k != key)) {
            return Err(at("names two keys in this blueprint"));
        }
        if !read.contains(name) {
            return Err(at("is read by no condition of the rule"));
        }
        out.insert(name.clone(), ty);
    }
    Ok(cel::Ty::Object("settings".into(), out))
}

/// Variables of a form rule: the record as the write leaves it, single relations, `now` and `today`.
pub(crate) fn env(m: &Manifest, b: &Blueprint) -> cel::Env {
    let mut e = cel::lock_env(m, b);
    e.remove("actor");
    e.remove("subject");
    e.insert("today".into(), cel::Ty::String);
    e
}

/// A value an expression reads, and the blueprint that declares it.
fn field_read<'a>(
    m: &'a Manifest,
    b: &'a Blueprint,
    e: &IdedExpr,
) -> Option<(&'a Blueprint, &'a Field, bool)> {
    let Expr::Select(s) = &e.expr else {
        return None;
    };
    match &s.operand.expr {
        Expr::Ident(n) if n == "record" => Some((b, b.field(&s.field)?, false)),
        Expr::Select(rel) => match &rel.operand.expr {
            Expr::Ident(n) if n == "record" && rel.field == PREFIX => {
                Some((b, b.field(&format!("{PREFIX}.{}", s.field))?, false))
            }
            Expr::Ident(n) if n == "related" => {
                let t = m.blueprint(&b.relations.get(&rel.field)?.entity)?;
                Some((t, t.field(&s.field)?, true))
            }
            _ => None,
        },
        _ => None,
    }
}

/// May a field of `b` change after its record is created?
fn changes(b: &Blueprint, f: &str) -> bool {
    let updates = match b.update.as_ref().and_then(|u| u.fields.as_ref()) {
        Some(list) => list.iter().any(|x| x == f),
        None => true,
    };
    updates
        || b.commands
            .values()
            .any(|c| c.fields.iter().any(|x| x == f) || c.set.contains_key(f))
}

/// The text literals of a comparison's other side.
pub(crate) fn literals(e: &IdedExpr) -> Vec<&str> {
    match &e.expr {
        Expr::Literal(Val::String(s)) => vec![s.as_str()],
        Expr::List(l) => l.elements.iter().flat_map(literals).collect(),
        _ => vec![],
    }
}

/// The declared values of a field: its states or its options.
pub(crate) fn values<'a>(b: &'a Blueprint, f: &'a Field) -> Vec<&'a str> {
    match &b.lifecycle {
        Some(lc) if lc.field == f.name => lc.states.iter().map(|s| s.id.as_str()).collect(),
        _ => f.rules.options.iter().map(String::as_str).collect(),
    }
}

/// A literal `e` compares with a field that has values, and that is none of them.
pub(crate) fn stray_value(m: &Manifest, b: &Blueprint, e: &IdedExpr) -> Option<String> {
    let Expr::Call(c) = &e.expr else {
        return None;
    };
    if let [l, r] = c.args.as_slice() {
        for (read, other) in [(l, r), (r, l)] {
            let Some((of, f, _)) = field_read(m, b, read) else {
                continue;
            };
            let known = values(of, f);
            let stray = literals(other).into_iter().find(|x| !known.contains(x));
            if let Some(x) = stray.filter(|_| !known.is_empty()) {
                return Some(format!("{x} is not a value of {}", f.name));
            }
        }
    }
    c.args.iter().find_map(|x| stray_value(m, b, x))
}

/// Decision 4: a condition compares an id or a stable code, never a label.
fn codes_only(m: &Manifest, b: &Blueprint, l: &IdedExpr, r: &IdedExpr) -> Result<(), String> {
    for (read, other) in [(l, r), (r, l)] {
        let Some((of, f, related)) = field_read(m, b, read) else {
            continue;
        };
        let lits = literals(other);
        if lits.is_empty() {
            continue;
        }
        let name = &f.name;
        if f.ty == FieldType::Uuid || f.ref_to.is_some() {
            return Err(format!(
                "{name} holds an id: compare the target's code, not a literal"
            ));
        }
        let states = values(of, f);
        if !states.is_empty() {
            if let Some(x) = lits.iter().find(|x| !states.contains(*x)) {
                return Err(format!("{x} is not a value of {name}"));
            }
        } else if related && f.ty == FieldType::Text && changes(of, name) {
            return Err(format!(
                "{name} of {} can change after creation: a label, not a code",
                of.entity
            ));
        }
    }
    Ok(())
}

/// The relation `e` names, when it is `related.<relation>` itself.
fn related_whole(e: &IdedExpr) -> Option<&str> {
    match &e.expr {
        Expr::Select(s) if matches!(&s.operand.expr, Expr::Ident(n) if n == "related") => {
            Some(&s.field)
        }
        _ => None,
    }
}

/// A value, not a condition.
fn plain(e: &IdedExpr) -> bool {
    !matches!(&e.expr, Expr::Call(c) if c.func_name != "size")
}

/// `record`, `related`, `settings` or a command's `inputs` itself.
fn is_record(e: &IdedExpr) -> bool {
    matches!(&e.expr, Expr::Ident(n) if ["record", "related", "inputs", "settings"].contains(&n.as_str()))
}

/// `settings.<name>` of a setting that holds a list. A name is one key in the whole blueprint (`settings_ty`).
fn is_setting_list(m: &Manifest, b: &Blueprint, e: &IdedExpr) -> bool {
    let Expr::Select(s) = &e.expr else {
        return false;
    };
    matches!(&s.operand.expr, Expr::Ident(n) if n == "settings")
        && every_rule(b)
            .find_map(|r| r.settings.get(&s.field))
            .and_then(|key| m.key(key))
            .is_some_and(|d| matches!(cel::setting_ty(d.ty), Some(cel::Ty::List(_))))
}

/// A file field, of the record or of a related one.
fn is_file(m: &Manifest, b: &Blueprint, e: &IdedExpr) -> bool {
    field_read(m, b, e).is_some_and(|(_, f, _)| f.ty == FieldType::File)
}

fn is_null(e: &IdedExpr) -> bool {
    matches!(&e.expr, Expr::Literal(Val::Null))
}

/// The closed list both evaluators implement alike (decision 10), and the comparisons of decision 4.
fn closed(m: &Manifest, b: &Blueprint, e: &IdedExpr) -> Result<(), String> {
    match &e.expr {
        Expr::Literal(
            Val::String(_) | Val::Boolean(_) | Val::Int(_) | Val::Double(_) | Val::Null,
        )
        | Expr::Ident(_)
            if !is_record(e) =>
        {
            Ok(())
        }
        Expr::Ident(n) => Err(format!("reads {n} whole, name a field")),
        // A form and the server need not hold a file in one shape: a condition asks only whether it is there.
        Expr::Select(s) if is_file(m, b, e) => {
            Err(format!("{} is a file, compare it with null only", s.field))
        }
        // A field of the record or of a related record; a related record itself is only compared with null (below).
        Expr::Select(s) if !s.test => match related_whole(e) {
            Some(rel) => Err(format!("reads {rel} whole, name a field")),
            None if related_whole(&s.operand).is_some() || is_record(&s.operand) => Ok(()),
            None => closed(m, b, &s.operand),
        },
        // A field in a list would pass the comparisons below unseen.
        Expr::List(l)
            if l.elements
                .iter()
                .all(|x| matches!(x.expr, Expr::Literal(_))) =>
        {
            l.elements.iter().try_for_each(|x| closed(m, b, x))
        }
        Expr::List(_) => Err("a list holds literals only".into()),
        Expr::Call(c) if c.target.is_none() => {
            match (c.func_name.as_str(), c.args.as_slice()) {
                ("_&&_" | "_||_" | "!_", _) => {}
                // The engines count a text differently: lists only.
                ("size", [a]) => {
                    let field =
                        field_read(m, b, a).is_some_and(|(_, f, _)| f.ty == FieldType::Json);
                    if !field && !is_setting_list(m, b, a) {
                        return Err("size() counts a list field or a list setting only".into());
                    }
                }
                ("_==_" | "_!=_", [l, r])
                    if [(l, r), (r, l)].iter().any(|(x, n)| {
                        is_null(n) && (related_whole(x).is_some() || is_file(m, b, x))
                    }) =>
                {
                    return Ok(());
                }
                ("_==_" | "_!=_" | "_<_" | "_<=_" | "_>_" | "_>=_" | "@in", [l, r]) => {
                    // ... and settle a failed half inside a comparison differently: plain values only.
                    if [l, r].iter().any(|x| !plain(x)) {
                        return Err("a comparison takes fields, literals and size() only".into());
                    }
                    codes_only(m, b, l, r)?;
                }
                (f, _) => return Err(format!("`{f}` is not usable in a form rule")),
            }
            c.args.iter().try_for_each(|x| closed(m, b, x))
        }
        _ => Err(
            "only fields, literals, comparisons, `&& || !`, `in` and `size()` are usable".into(),
        ),
    }
}

pub(crate) fn check_expr(
    m: &Manifest,
    b: &Blueprint,
    env: &cel::Env,
    src: &str,
) -> Result<(), String> {
    let max = m.limit(ConfigKey("forms.expression_max_length"))?;
    if src.chars().count() > max {
        return Err(format!("longer than {max} characters"));
    }
    cel::check_bool(src, env)?;
    for rel in cel::selected(src, "related") {
        let r = &b.relations[&rel]; // declared: `check_bool` refused any other
        let own_rights = matches!(r.read, RelationRead::Caller | RelationRead::Visible);
        if r.many || r.through.is_some() || !own_rights {
            return Err(format!(
                "relation {rel} is not a single record read with the caller's rights"
            ));
        }
    }
    closed(m, b, &cel::parse(src)?)
}

/// Can `visible` hide this field? Not one the entity needs or fixes.
pub(crate) fn hideable(b: &Blueprint, f: &Field, policy: WhenHidden) -> Result<(), String> {
    let name = &f.name;
    if !f.nullable && f.default.is_none() {
        return Err(format!("{name} is always required, it cannot be hidden"));
    }
    let subject = b
        .commands
        .values()
        .any(|c| c.subject_field.as_ref() == Some(name));
    let caller = b
        .create
        .as_ref()
        .is_some_and(|c| c.as_caller.contains(name));
    if subject || caller || b.fixes_variant(name) {
        return Err(format!("{name} is fixed at creation, it cannot be hidden"));
    }
    if policy != WhenHidden::Keep && b.access.iter().any(|a| a.own_only.contains(name)) {
        return Err(format!(
            "{name} is its own person's to change (access.own_only): hidden, it keeps its value"
        ));
    }
    if policy == WhenHidden::Clear && !changes(b, name) {
        return Err(format!(
            "{name} never changes after creation, `clear` would change it (use keep or refuse)"
        ));
    }
    Ok(())
}

/// Checks the `form_rules` of `b` (ADR 033 decisions 3, 4, 5 and 10). The message names what is wrong.
pub(crate) fn check(m: &Manifest, b: &Blueprint) -> Result<(), String> {
    let rules = &b.form_rules;
    if rules.is_empty() {
        return Ok(());
    }
    let max = m.limit(ConfigKey("forms.rules_max"))?;
    if rules.len() > max {
        return Err(format!("more than {max} rules"));
    }
    let mut env = env(m, b);
    let mut ids = BTreeSet::new();
    for r in rules {
        let at = |e: String| format!("{}: {e}", r.id);
        if !crate::validate::ident(&r.id) {
            return Err(at("an id is lowercase letters, digits and _".into()));
        }
        if !ids.insert(&r.id) {
            return Err(at("declared twice".into()));
        }
        if r.fields.is_empty() || PROPERTIES.iter().all(|(_, get)| get(r).is_none()) {
            return Err(at(
                "names a field and one of visible, required, read_only".into()
            ));
        }
        if r.when_hidden.is_some() && r.visible.is_none() {
            return Err(at("when_hidden goes with visible".into()));
        }
        if let Some((d, _)) = r
            .applies_when
            .conditions()
            .find(|(d, _)| *d != Dimension::Audience)
        {
            return Err(at(format!(
                "{} is the client's word, a form rule applies by audience only",
                d.as_str()
            )));
        }
        env.insert("settings".into(), settings_ty(m, b, r).map_err(at)?);
        for (what, get) in PROPERTIES {
            if let Some(src) = get(r) {
                check_expr(m, b, &env, src).map_err(|e| at(format!("{what}: {e}")))?;
            }
        }
        for f in &r.fields {
            let fd = b
                .field(f)
                .filter(|fd| {
                    f != "id"
                        && !fd.kernel_owned()
                        && fd.ty != FieldType::File
                        && b.lifecycle.as_ref().is_none_or(|l| &l.field != f)
                })
                .ok_or_else(|| at(format!("{f} is not a field a form asks")))?;
            if r.visible.is_some() {
                let policy = r.when_hidden.unwrap_or_default();
                hideable(b, fd, policy).map_err(at)?;
                if policy != hidden_policy(rules, f) {
                    return Err(at(format!(
                        "{f}: every rule hiding it says the same when_hidden"
                    )));
                }
            }
        }
    }
    for f in covered(rules) {
        let mut by_role = false;
        for (what, get) in PROPERTIES {
            let entries = slot(rules, f, get);
            by_role |= what == "visible" && entries.iter().any(|e| !e.when.is_empty());
            targets::check_slot(
                &m.targets,
                Audiences::Roles,
                &format!("{what} of {f}"),
                &entries,
            )?;
        }
        if by_role && hidden_policy(rules, f) != WhenHidden::Keep {
            return Err(format!(
                "{f} is hidden by role: only `when_hidden: keep` (who writes never erases)"
            ));
        }
    }
    order(rules, &b.relations)?;
    masks(m, b)?;
    self_edit(b)
}

/// Is `f` an internal field of `b` (ADR 004)?
pub(crate) fn internal(b: &Blueprint, f: &str) -> bool {
    b.access
        .as_ref()
        .is_some_and(|a| a.internal.iter().any(|i| i == f))
}

/// ADR 004: a condition tells what it reads to whoever sees the form. An internal field may only decide internal
/// fields, and a related record's internal field decides nothing.
fn masks(m: &Manifest, b: &Blueprint) -> Result<(), String> {
    for r in &b.form_rules {
        for src in PROPERTIES.iter().filter_map(|(_, get)| get(r)) {
            for (rel, f) in cel::selected_paths(src, "related") {
                let t = m.blueprint(&b.relations[&rel].entity);
                if let (Some(t), Some(f)) = (t, &f)
                    && internal(t, f)
                {
                    return Err(format!("{}: reads internal field {rel}.{f}", r.id));
                }
            }
            let hidden = reads(&b.relations, src)
                .into_iter()
                .find(|x| internal(b, x));
            if let Some(x) = hidden
                && let Some(f) = r.fields.iter().find(|f| !internal(b, f))
            {
                return Err(format!(
                    "{}: {f} is shown to every reader but follows internal field {x}",
                    r.id
                ));
            }
        }
    }
    Ok(())
}

/// A self edit (`access.self_update`) may only set its own fields: one that would clear another could never be saved.
/// Nor may a field outside `until` clear one of `until`'s (k-onboarding-own-answers): once those close, the edit could
/// never be saved either.
fn self_edit(b: &Blueprint) -> Result<(), String> {
    let Some(su) = b.access.as_ref().and_then(|a| a.self_update.as_ref()) else {
        return Ok(());
    };
    let closing = |x: &str| {
        su.until
            .as_ref()
            .is_some_and(|u| u.fields.iter().any(|y| y == x))
    };
    for f in &su.fields {
        let hit = touched(&b.form_rules, &b.relations, &BTreeSet::from([f.as_str()]));
        let clears = |x: &&String| {
            hidden_policy(&b.form_rules, x) == WhenHidden::Clear
                && !slot(&b.form_rules, x, PROPERTIES[0].1).is_empty()
        };
        if let Some(x) = hit.iter().find(|x| !su.fields.contains(x) && clears(x)) {
            return Err(format!(
                "a self edit of {f} would clear {x}, which is no self_update field"
            ));
        }
        if let Some(x) = (hit.iter()).find(|x| !closing(f) && closing(x) && clears(x)) {
            return Err(format!(
                "a self edit of {f} would clear {x}, which self_update.until lists while {f} is outside it"
            ));
        }
    }
    Ok(())
}
