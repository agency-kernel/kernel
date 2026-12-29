//! CEL type checking against the shapes a pack declares (ADR 015: expressions are type-checked at publish).
//!
//! The checker walks the parsed expression (macros already expanded into comprehensions) and infers a type for
//! every node from the variables of its environment: a record's fields, a command's inputs, the blueprint's
//! relations, the clock. A select of an undeclared field or relation, an unknown variable or function, and an
//! operator applied to the wrong types are all errors. `Dyn` (JSON fields) is accepted wherever a type is expected
//! and checked when evaluated.
use std::collections::{BTreeMap, BTreeSet};

use cel_parser::ast::{EntryExpr, Expr, IdedEntryExpr, IdedExpr};
use cel_parser::reference::Val;

use crate::model::{Blueprint, CommandDecl, FieldType, KeyType, Manifest};

#[derive(Debug, Clone, PartialEq)]
pub enum Ty {
    Bool,
    Int,
    Uint,
    Double,
    String,
    Bytes,
    Timestamp,
    Duration,
    Null,
    List(Box<Ty>),
    Map(Box<Ty>),
    /// A declared shape: its name (for messages) and its fields.
    Object(String, BTreeMap<String, Ty>),
    Dyn,
}

impl Ty {
    fn name(&self) -> String {
        match self {
            Ty::List(t) => format!("list({})", t.name()),
            Ty::Map(t) => format!("map({})", t.name()),
            Ty::Object(n, _) => n.clone(),
            other => format!("{other:?}").to_lowercase(),
        }
    }
    fn numeric(&self) -> bool {
        matches!(self, Ty::Int | Ty::Uint | Ty::Double)
    }
}

/// Variables of one expression and their types.
pub type Env = BTreeMap<String, Ty>;

/// Type of a value of a blueprint field type, as the kernel hands it to CEL (uuids and dates as strings, JSON
/// as dynamic values).
pub fn field_ty(t: FieldType) -> Ty {
    match t {
        FieldType::Uuid | FieldType::Text | FieldType::Date => Ty::String,
        FieldType::Int => Ty::Int,
        // Rules compare a decimal as a double; the stored value stays exact (x-decimal-field).
        FieldType::Decimal => Ty::Double,
        FieldType::Bool => Ty::Bool,
        FieldType::Timestamp => Ty::Timestamp,
        // A file field holds its metadata object (name, type, size, digest; ADR 031).
        FieldType::Json | FieldType::File => Ty::Dyn,
    }
}

/// The record's fields as rules see them: its declared fields plus the kernel's `version` and `updated_at`.
pub(crate) fn record_fields(b: &Blueprint) -> BTreeMap<String, Ty> {
    let mut f: BTreeMap<String, Ty> = b
        .fields
        .iter()
        .map(|x| (x.name.clone(), field_ty(x.ty)))
        .collect();
    f.insert(crate::VERSION.into(), Ty::Int);
    f.insert("updated_at".into(), Ty::Timestamp);
    f
}

/// The record as guards see it.
pub fn record_ty(name: &str, b: &Blueprint) -> Ty {
    Ty::Object(name.to_string(), record_fields(b))
}

fn related_ty(m: &Manifest, b: &Blueprint) -> Ty {
    let mut f = BTreeMap::new();
    for (name, r) in &b.relations {
        let Some(target) = m.blueprint(&r.entity) else {
            continue; // refused by validation before any expression is checked
        };
        let one = record_ty(&format!("related.{name}"), target);
        f.insert(
            name.clone(),
            if r.many { Ty::List(Box::new(one)) } else { one },
        );
    }
    Ty::Object("related".into(), f)
}

/// `inputs`: every declared input of a command.
pub fn inputs_ty(c: &CommandDecl) -> Ty {
    Ty::Object(
        "inputs".into(),
        c.inputs
            .iter()
            .map(|i| (i.name.clone(), field_ty(i.ty)))
            .collect(),
    )
}

fn base_env(m: &Manifest, b: &Blueprint) -> Env {
    Env::from([
        ("record".to_string(), record_ty("record", b)),
        ("related".to_string(), related_ty(m, b)),
        ("now".to_string(), Ty::Timestamp),
        ("actor".to_string(), Ty::String),
        ("subject".to_string(), Ty::String),
    ])
}

/// Variables of a command's `set` expressions (and, with `instants`, of its guards).
pub fn command_env(m: &Manifest, b: &Blueprint, c: &CommandDecl) -> Env {
    let mut e = base_env(m, b);
    e.insert("inputs".into(), inputs_ty(c));
    e
}

/// The variable that holds a blueprint's declared instants in a guard.
const INSTANTS: &str = "instants";

/// Variables of a command's guards: also `instants`, the blueprint's declared instants (timestamps) by name.
pub fn guard_env(m: &Manifest, b: &Blueprint, c: &CommandDecl) -> Env {
    let mut e = command_env(m, b, c);
    let own = b.instants.iter().map(|i| (i.name.clone(), Ty::Timestamp));
    e.insert(INSTANTS.into(), Ty::Object(INSTANTS.into(), own.collect()));
    e
}

/// Variables of a lock's `when`.
pub fn lock_env(m: &Manifest, b: &Blueprint) -> Env {
    base_env(m, b)
}

/// Variables of a record rule: the record as written, its relations, the clock and the principals, and `before`:
/// the record before this write (G78: a transition, such as a reactivation, is `before.status` to `record.status`),
/// the record as written on a create. Both hold the code of a chosen record too (`source.code`, ADR 035), stored with
/// the choice, and the record its yes/no answers (`sources::flags`); no other copied label, which a rename would change.
pub fn rule_env(m: &Manifest, b: &Blueprint) -> Env {
    let mut e = base_env(m, b);
    for name in ["record", "before"] {
        let mut fields = record_fields(b);
        let sources = b.fields.iter().filter_map(|f| f.source.as_ref());
        fields.extend(sources.filter_map(|s| Some((s.code.clone()?, Ty::String))));
        if name == "record" {
            fields.extend(crate::sources::flags(b).map(|l| (l.name.clone(), Ty::Bool)));
        }
        e.insert(name.into(), Ty::Object(name.into(), fields));
    }
    e
}

/// The type of a setting a record rule reads (`RuleDecl::settings`); none for a kind a condition cannot use.
pub fn setting_ty(t: KeyType) -> Option<Ty> {
    match t {
        KeyType::Int => Some(Ty::Int),
        KeyType::Bool => Some(Ty::Bool),
        KeyType::Text => Some(Ty::String),
        KeyType::TextList => Some(Ty::List(Box::new(Ty::String))),
        _ => None,
    }
}

/// Name of the variable listing a record's participations in derived rules and timers.
pub const PARTICIPATIONS_VAR: &str = "participations";
/// The field of a participation that holds the attendance recorded for it.
pub const ATTENDANCE: &str = "attendance";

/// Variables of derived rules (and, with `deadline`, of timers): the record's fields by name, its declared
/// instants by name (timestamps), `now`, the record's participations as `[{role, party, joined, joined_at}]` (the
/// shape the derivation runner hands over), and `related`: the blueprint's relations, as in guards.
pub fn derived_env(m: &Manifest, b: &Blueprint, deadline: bool) -> Env {
    let mut e: Env = record_fields(b);
    for i in &b.instants {
        e.insert(i.name.clone(), Ty::Timestamp);
    }
    e.insert("now".into(), Ty::Timestamp);
    e.insert("related".into(), related_ty(m, b));
    let mut p = BTreeMap::from([
        ("role".to_string(), Ty::String),
        ("party".to_string(), Ty::String),
        ("joined".to_string(), Ty::Bool),
        ("joined_at".to_string(), Ty::Timestamp),
    ]);
    // The attendance recorded for the participant, where the pack has the field and hides it from no reader: a
    // derived state is shown to everyone who sees the record (ADR 004 field masks).
    let shown = |b: &Blueprint| {
        b.field(ATTENDANCE).is_some()
            && !b
                .access
                .as_ref()
                .is_some_and(|a| a.internal.iter().any(|f| f == ATTENDANCE))
    };
    if m.blueprints
        .iter()
        .any(|b| b.table == PARTICIPATIONS_VAR && shown(b))
    {
        p.insert(ATTENDANCE.to_string(), Ty::String);
    }
    let p = Ty::Object(format!("{PARTICIPATIONS_VAR}[]"), p);
    e.insert(PARTICIPATIONS_VAR.into(), Ty::List(Box::new(p)));
    if deadline {
        e.insert("deadline".into(), Ty::Timestamp);
    }
    e
}

/// Variables of an input's `required_when`: the other inputs only.
pub fn inputs_env(c: &CommandDecl) -> Env {
    Env::from([("inputs".to_string(), inputs_ty(c))])
}

/// Parses a CEL expression. The parser can panic on truncated input (`now <`): a panic is a parse error, never a
/// crash of the loader (lesson C41).
///
/// An expression that parses is kept by source text: the expressions of the packs and of the settings are few, and
/// each write reads them again (an import parses the same rules for every row; parsing is most of what such a write
/// costs). A refusal is never kept: its error text can be far larger than its source, and anyone who may save an
/// expression can make one. Past [`PARSED_MAX`] sources the map starts over, so expressions written by agencies cannot
/// make it grow without end; the lock is held only to copy a pointer, never to parse or to copy an expression.
pub fn parse(src: &str) -> Result<IdedExpr, String> {
    let kept = || {
        PARSED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    };
    let hit = kept().get(src).cloned();
    if let Some(hit) = hit {
        return Ok((*hit).clone());
    }
    let got = parse_anew(src)?;
    let mut m = kept();
    if m.len() >= PARSED_MAX {
        m.clear();
    }
    m.insert(src.to_owned(), std::sync::Arc::new(got.clone()));
    Ok(got)
}

/// How many parsed sources [`parse`] keeps before it starts over.
pub const PARSED_MAX: usize = 4096;

type Parsed = std::collections::HashMap<String, std::sync::Arc<IdedExpr>>;
static PARSED: std::sync::LazyLock<std::sync::Mutex<Parsed>> =
    std::sync::LazyLock::new(Default::default);

fn parse_anew(src: &str) -> Result<IdedExpr, String> {
    let src = src.to_string();
    std::panic::catch_unwind(move || {
        cel_parser::Parser::default()
            .parse(&src)
            .map_err(|e| e.to_string())
    })
    .unwrap_or_else(|_| Err("the expression does not parse".into()))
}

/// Type of `src` in `env`.
pub fn check(src: &str, env: &Env) -> Result<Ty, String> {
    ty(&parse(src)?, env)
}

/// `src` must give a boolean (or a dynamic value, checked when evaluated).
pub fn check_bool(src: &str, env: &Env) -> Result<(), String> {
    match check(src, env)? {
        Ty::Bool | Ty::Dyn => Ok(()),
        t => Err(format!("gives {}, not a boolean", t.name())),
    }
}

/// Fields selected directly on the variable `root` (for example the relations `related.x` names).
pub fn selected(src: &str, root: &str) -> BTreeSet<String> {
    fn walk(e: &IdedExpr, root: &str, out: &mut BTreeSet<String>) {
        match &e.expr {
            Expr::Select(s) => {
                if let Expr::Ident(n) = &s.operand.expr
                    && n == root
                {
                    out.insert(s.field.clone());
                }
                walk(&s.operand, root, out);
            }
            Expr::Call(c) => {
                if let Some(t) = &c.target {
                    walk(t, root, out);
                }
                for a in &c.args {
                    walk(a, root, out);
                }
            }
            Expr::Comprehension(c) => {
                for x in [
                    &c.iter_range,
                    &c.accu_init,
                    &c.loop_cond,
                    &c.loop_step,
                    &c.result,
                ] {
                    walk(x, root, out);
                }
            }
            Expr::List(l) => l.elements.iter().for_each(|x| walk(x, root, out)),
            Expr::Map(m) => {
                for en in &m.entries {
                    if let EntryExpr::MapEntry(me) = &en.expr {
                        walk(&me.key, root, out);
                        walk(&me.value, root, out);
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    if let Ok(e) = parse(src) {
        walk(&e, root, &mut out);
    }
    out
}

/// The most weight [`bounded`] lets an expression have: 25 brackets, or a chain of 100. On a stack of 2 MiB (a worker
/// thread) a release build parses, checks and drops 257 nested brackets and a chain of 1341 before it overflows. A debug
/// build overflows from 14 nested brackets on: the bound is for release builds.
const WEIGHT_MAX: usize = 100;

/// Refuses an expression a tenant may write before anything parses it: longer than `chars`, or able to nest too deep.
/// The parser recurses at every bracket and at every link of a chain (`1+1+1`, `a.b.c`, `a ? b : c ? d : e`), and a
/// stack overflow aborts the process: no `catch_unwind` holds it. What can nest is counted without reading the
/// expression, inside a text too: an opening bracket weighs 4, an operator 1. `&&` and `||` weigh nothing, since the
/// parser balances a chain of them.
pub fn bounded(src: &str, chars: usize) -> Result<(), String> {
    if src.chars().count() > chars {
        return Err(format!("longer than {chars} characters"));
    }
    let weight: usize = src
        .chars()
        .map(|c| match c {
            '(' | '[' | '{' => 4,
            '.' | '?' | '<' | '>' | '=' | '!' | '+' | '-' | '*' | '/' | '%' => 1,
            _ => 0,
        })
        .sum();
    if weight + src.matches("in").count() > WEIGHT_MAX {
        return Err("too many brackets and operators".into());
    }
    Ok(())
}

/// The expressions directly inside `e`.
fn inside(e: &IdedExpr) -> Vec<&IdedExpr> {
    fn entry(en: &IdedEntryExpr) -> Vec<&IdedExpr> {
        match &en.expr {
            EntryExpr::MapEntry(me) => vec![&me.key, &me.value],
            EntryExpr::StructField(f) => vec![&f.value],
        }
    }
    match &e.expr {
        Expr::Select(s) => vec![&s.operand],
        Expr::Call(c) => c.target.as_deref().into_iter().chain(&c.args).collect(),
        Expr::List(l) => l.elements.iter().collect(),
        Expr::Map(m) => m.entries.iter().flat_map(entry).collect(),
        Expr::Struct(s) => s.entries.iter().flat_map(entry).collect(),
        Expr::Comprehension(c) => vec![
            &c.iter_range,
            &c.accu_init,
            &c.loop_cond,
            &c.loop_step,
            &c.result,
        ],
        _ => vec![],
    }
}

/// Whether the expression walks a list (`all`, `exists`, `exists_one`, `map`, `filter`), or does not parse.
pub fn walks_a_list(src: &str) -> bool {
    fn walks(e: &IdedExpr) -> bool {
        matches!(&e.expr, Expr::Comprehension(_) | Expr::Struct(_))
            || inside(e).into_iter().any(walks)
    }
    parse(src).map_or(true, |e| walks(&e))
}

/// Whether the expression uses the variable `root` other than as `root.<field>` (`root['x']`, `[root]`), so that
/// [`selected`] does not name what it reads; or does not parse.
pub fn used_whole(src: &str, root: &str) -> bool {
    fn whole(e: &IdedExpr, root: &str) -> bool {
        match &e.expr {
            Expr::Ident(n) => n == root,
            Expr::Select(s) if matches!(&s.operand.expr, Expr::Ident(n) if n == root) => false,
            _ => inside(e).into_iter().any(|x| whole(x, root)),
        }
    }
    parse(src).map_or(true, |e| whole(&e, root))
}

/// Variables the expression reads by bare name (`field`, an instant, `related`), comprehension variables
/// included (an over-approximation: a name shadowed by a comprehension variable still counts).
pub fn idents(src: &str) -> BTreeSet<String> {
    fn walk(e: &IdedExpr, out: &mut BTreeSet<String>) {
        match &e.expr {
            Expr::Ident(n) => {
                out.insert(n.clone());
            }
            Expr::Select(s) => walk(&s.operand, out),
            Expr::Call(c) => {
                if let Some(t) = &c.target {
                    walk(t, out);
                }
                c.args.iter().for_each(|a| walk(a, out));
            }
            Expr::Comprehension(c) => {
                for x in [
                    &c.iter_range,
                    &c.accu_init,
                    &c.loop_cond,
                    &c.loop_step,
                    &c.result,
                ] {
                    walk(x, out);
                }
            }
            Expr::List(l) => l.elements.iter().for_each(|x| walk(x, out)),
            Expr::Map(m) => {
                for en in &m.entries {
                    if let EntryExpr::MapEntry(me) = &en.expr {
                        walk(&me.key, out);
                        walk(&me.value, out);
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    if let Ok(e) = parse(src) {
        walk(&e, &mut out);
    }
    out
}

/// The expressions inside a map or struct literal's entries (keys and values).
fn entry_parts(entries: &[IdedEntryExpr]) -> impl Iterator<Item = &IdedExpr> {
    entries.iter().flat_map(|en| match &en.expr {
        EntryExpr::MapEntry(me) => vec![&me.key, &me.value],
        EntryExpr::StructField(sf) => vec![&sf.value],
    })
}

/// The fields of variable `var` (a loop's, or a root for [`fields_of`]) the expression selects (`var.f`), `None` where `var` is used whole. Every
/// kind of expression is matched by name (no catch-all): one this function does not know reads as `None`, the
/// whole element, so a new case can only over-count (lesson rsp-8: walkers fail closed).
fn var_fields(e: &IdedExpr, var: &str, out: &mut BTreeSet<Option<String>>) {
    match &e.expr {
        Expr::Ident(n) => {
            if n == var {
                out.insert(None);
            }
        }
        Expr::Literal(_) => {}
        Expr::Unspecified => {
            out.insert(None);
        }
        Expr::Select(s) => match &s.operand.expr {
            Expr::Ident(n) if n == var => {
                out.insert(Some(s.field.clone()));
            }
            _ => var_fields(&s.operand, var, out),
        },
        Expr::Call(c) => {
            if let Some(t) = &c.target {
                var_fields(t, var, out);
            }
            for a in &c.args {
                var_fields(a, var, out);
            }
        }
        Expr::Comprehension(c) => {
            // The range and the initial value see `var`; where the inner comprehension binds the same name, its
            // loop and result read the inner element, not `var`.
            var_fields(&c.iter_range, var, out);
            var_fields(&c.accu_init, var, out);
            let shadows =
                c.iter_var == var || c.iter_var2.as_deref() == Some(var) || c.accu_var == var;
            if !shadows {
                for x in [&c.loop_cond, &c.loop_step, &c.result] {
                    var_fields(x, var, out);
                }
            }
        }
        Expr::List(l) => l.elements.iter().for_each(|x| var_fields(x, var, out)),
        Expr::Map(m) => entry_parts(&m.entries).for_each(|x| var_fields(x, var, out)),
        Expr::Struct(st) => entry_parts(&st.entries).for_each(|x| var_fields(x, var, out)),
    }
}

/// The fields of the variable `var` the expression reads: `Some(f)` for each `var.f`, `None` where `var` is used whole
/// (`var['f']`, `[var].exists(...)`, an argument), so any of its fields may be read. A source that does not parse
/// reads as `None` too.
pub fn fields_of(src: &str, var: &str) -> BTreeSet<Option<String>> {
    let mut out = BTreeSet::new();
    match parse(src) {
        Ok(e) => var_fields(&e, var, &mut out),
        Err(_) => {
            out.insert(None);
        }
    }
    out
}

/// What the expression reads through the variable `root`, one level down: `(x, Some(f))` for each `root.x.f` (and for
/// each `v.f` of a comprehension `root.x.exists(v, ...)`), and `(x, None)` where `root.x` (or `v`) is used whole (a
/// comparison, an argument), so every field of `x` may be read (ADR 004 field masks count the internal fields read
/// through a relation). Counting the records (`root.x.size()`) reads none of their fields.
pub fn selected_paths(src: &str, root: &str) -> BTreeSet<(String, Option<String>)> {
    fn is_root(e: &IdedExpr, root: &str) -> Option<String> {
        match &e.expr {
            Expr::Select(s) => match &s.operand.expr {
                Expr::Ident(n) if n == root => Some(s.field.clone()),
                _ => None,
            },
            _ => None,
        }
    }
    fn walk(e: &IdedExpr, root: &str, out: &mut BTreeSet<(String, Option<String>)>) {
        if let Some(x) = is_root(e, root) {
            out.insert((x, None));
            return;
        }
        match &e.expr {
            Expr::Select(s) => {
                if let Some(x) = is_root(&s.operand, root) {
                    out.insert((x, Some(s.field.clone())));
                } else {
                    walk(&s.operand, root, out);
                }
            }
            // `root.x.size()` and `size(root.x)` count the records, reading none of their fields.
            Expr::Call(c)
                if c.func_name == "size"
                    && match (&c.target, c.args.as_slice()) {
                        (Some(t), []) => is_root(t, root).is_some(),
                        (None, [a]) => is_root(a, root).is_some(),
                        _ => false,
                    } => {}
            Expr::Call(c) => {
                if let Some(t) = &c.target {
                    walk(t, root, out);
                }
                for a in &c.args {
                    walk(a, root, out);
                }
            }
            Expr::Comprehension(c) => {
                // A comprehension over `root.x` (`root.x.exists(p, p.f == 1)`) reads, of each element, only the fields
                // its loop variable selects; the variable used whole (or a second variable) reads every field.
                let over = match (is_root(&c.iter_range, root), &c.iter_var2) {
                    (Some(x), None) => Some(x),
                    _ => None,
                };
                match over {
                    Some(x) => {
                        let mut fields = BTreeSet::new();
                        for part in [&c.loop_cond, &c.loop_step, &c.result] {
                            var_fields(part, &c.iter_var, &mut fields);
                        }
                        for f in fields {
                            out.insert((x.clone(), f));
                        }
                    }
                    None => walk(&c.iter_range, root, out),
                }
                for x in [&c.accu_init, &c.loop_cond, &c.loop_step, &c.result] {
                    walk(x, root, out);
                }
            }
            Expr::List(l) => l.elements.iter().for_each(|x| walk(x, root, out)),
            Expr::Map(m) => entry_parts(&m.entries).for_each(|x| walk(x, root, out)),
            Expr::Struct(st) => entry_parts(&st.entries).for_each(|x| walk(x, root, out)),
            // No relation is read by a bare name or a literal (`root` alone has no relation to name).
            Expr::Ident(_) | Expr::Literal(_) | Expr::Unspecified => {}
        }
    }
    let mut out = BTreeSet::new();
    if let Ok(e) = parse(src) {
        walk(&e, root, &mut out);
    }
    out
}

/// Can values of these two types be compared for equality?
fn comparable(a: &Ty, b: &Ty) -> bool {
    match (a, b) {
        (Ty::Dyn, _) | (_, Ty::Dyn) | (Ty::Null, _) | (_, Ty::Null) => true,
        (x, y) if x.numeric() && y.numeric() => true,
        (Ty::List(x), Ty::List(y)) | (Ty::Map(x), Ty::Map(y)) => comparable(x, y),
        (Ty::Object(..), Ty::Object(..) | Ty::Map(_)) | (Ty::Map(_), Ty::Object(..)) => true,
        (x, y) => x == y,
    }
}

fn ordered(a: &Ty, b: &Ty) -> bool {
    match (a, b) {
        (Ty::Dyn, _) | (_, Ty::Dyn) => true,
        (x, y) if x.numeric() && y.numeric() => true,
        (x, y) => {
            x == y
                && matches!(
                    x,
                    Ty::String | Ty::Timestamp | Ty::Duration | Ty::Bool | Ty::Bytes
                )
        }
    }
}

fn unify(a: Ty, b: Ty) -> Ty {
    match (a, b) {
        (x, y) if x == y => x,
        (Ty::Null, y) | (Ty::Dyn, y) if y != Ty::Dyn => y,
        (x, Ty::Null) => x,
        _ => Ty::Dyn,
    }
}

fn bool_like(t: &Ty) -> bool {
    matches!(t, Ty::Bool | Ty::Dyn)
}

fn ty(e: &IdedExpr, env: &Env) -> Result<Ty, String> {
    match &e.expr {
        Expr::Literal(v) => Ok(match v {
            Val::String(_) => Ty::String,
            Val::Boolean(_) => Ty::Bool,
            Val::Int(_) => Ty::Int,
            Val::UInt(_) => Ty::Uint,
            Val::Double(_) => Ty::Double,
            Val::Bytes(_) => Ty::Bytes,
            Val::Null => Ty::Null,
        }),
        Expr::Ident(n) => env
            .get(n)
            .cloned()
            .ok_or_else(|| format!("unknown variable `{n}`")),
        Expr::Select(s) => {
            let t = ty(&s.operand, env)?;
            let field = match &t {
                Ty::Object(name, f) => f
                    .get(&s.field)
                    .cloned()
                    .ok_or_else(|| format!("{name} has no field `{}`", s.field))?,
                Ty::Map(v) => (**v).clone(),
                Ty::Dyn => Ty::Dyn,
                other => {
                    return Err(format!(
                        "`.{}` on {}, which has no fields",
                        s.field,
                        other.name()
                    ));
                }
            };
            Ok(if s.test { Ty::Bool } else { field })
        }
        Expr::List(l) => {
            let mut el = None;
            for x in &l.elements {
                let t = ty(x, env)?;
                el = Some(match el {
                    None => t,
                    Some(p) => unify(p, t),
                });
            }
            Ok(Ty::List(Box::new(el.unwrap_or(Ty::Dyn))))
        }
        Expr::Map(m) => {
            let mut val = None;
            for en in &m.entries {
                let EntryExpr::MapEntry(me) = &en.expr else {
                    return Err("struct entries are not supported".into());
                };
                ty(&me.key, env)?;
                let t = ty(&me.value, env)?;
                val = Some(match val {
                    None => t,
                    Some(p) => unify(p, t),
                });
            }
            Ok(Ty::Map(Box::new(val.unwrap_or(Ty::Dyn))))
        }
        Expr::Struct(_) => Err("message construction is not supported".into()),
        Expr::Unspecified => Err("empty expression".into()),
        Expr::Comprehension(c) => {
            let (k, v) = match ty(&c.iter_range, env)? {
                Ty::List(t) => (Ty::Int, *t),
                Ty::Map(t) => (Ty::String, *t),
                Ty::Object(_, _) => (Ty::String, Ty::Dyn),
                Ty::Dyn => (Ty::Dyn, Ty::Dyn),
                other => return Err(format!("cannot iterate over {}", other.name())),
            };
            let mut inner = env.clone();
            match &c.iter_var2 {
                Some(v2) => {
                    inner.insert(c.iter_var.clone(), k);
                    inner.insert(v2.clone(), v);
                }
                None => {
                    // One variable: the element of a list, the key of a map.
                    let one = if matches!(k, Ty::Int) { v } else { k };
                    inner.insert(c.iter_var.clone(), one);
                }
            }
            let init = ty(&c.accu_init, &inner)?;
            inner.insert(c.accu_var.clone(), init.clone());
            if !bool_like(&ty(&c.loop_cond, &inner)?) {
                return Err("comprehension condition is not a boolean".into());
            }
            let step = ty(&c.loop_step, &inner)?;
            inner.insert(c.accu_var.clone(), unify(init, step));
            ty(&c.result, &inner)
        }
        Expr::Call(c) => call(c, env),
    }
}

fn call(c: &cel_parser::ast::CallExpr, env: &Env) -> Result<Ty, String> {
    let args = c
        .args
        .iter()
        .map(|a| ty(a, env))
        .collect::<Result<Vec<_>, _>>()?;
    let target = c.target.as_ref().map(|t| ty(t, env)).transpose()?;
    let f = c.func_name.as_str();
    let bad = |what: &str| -> Result<Ty, String> {
        Err(format!(
            "`{f}` {what} ({})",
            target
                .iter()
                .chain(args.iter())
                .map(Ty::name)
                .collect::<Vec<_>>()
                .join(", ")
        ))
    };
    let two = || -> Option<(&Ty, &Ty)> {
        match args.as_slice() {
            [a, b] => Some((a, b)),
            _ => None,
        }
    };
    match f {
        "_&&_" | "_||_" => match two() {
            Some((a, b)) if bool_like(a) && bool_like(b) => Ok(Ty::Bool),
            _ => bad("needs booleans"),
        },
        "!_" | "@not_strictly_false" => match args.as_slice() {
            [a] if bool_like(a) => Ok(Ty::Bool),
            _ => bad("needs a boolean"),
        },
        "_?_:_" => match args.as_slice() {
            [cond, a, b] if bool_like(cond) => Ok(unify(a.clone(), b.clone())),
            _ => bad("needs a boolean condition"),
        },
        "_==_" | "_!=_" => match two() {
            Some((a, b)) if comparable(a, b) => Ok(Ty::Bool),
            _ => bad("compares values of different types"),
        },
        "_<_" | "_<=_" | "_>_" | "_>=_" => match two() {
            Some((a, b)) if ordered(a, b) => Ok(Ty::Bool),
            _ => bad("orders values that cannot be ordered together"),
        },
        "@in" => match two() {
            Some((a, Ty::List(t))) if comparable(a, t) => Ok(Ty::Bool),
            Some((Ty::String | Ty::Dyn, Ty::Map(_) | Ty::Object(..))) | Some((_, Ty::Dyn)) => {
                Ok(Ty::Bool)
            }
            _ => bad("needs a list (or map) of the same type"),
        },
        "_+_" => match two() {
            Some((a, b)) => match (a, b) {
                (Ty::Dyn, x) | (x, Ty::Dyn) => Ok(if *x == Ty::Dyn { Ty::Dyn } else { x.clone() }),
                (Ty::Timestamp, Ty::Duration) | (Ty::Duration, Ty::Timestamp) => Ok(Ty::Timestamp),
                (Ty::List(x), Ty::List(y)) => {
                    Ok(Ty::List(Box::new(unify((**x).clone(), (**y).clone()))))
                }
                (x, y)
                    if x == y
                        && (x.numeric() || matches!(x, Ty::String | Ty::Bytes | Ty::Duration)) =>
                {
                    Ok(x.clone())
                }
                _ => bad("adds values that cannot be added"),
            },
            None => bad("needs two values"),
        },
        "_-_" => match two() {
            Some((a, b)) => match (a, b) {
                (Ty::Dyn, x) | (x, Ty::Dyn) => Ok(if *x == Ty::Dyn { Ty::Dyn } else { x.clone() }),
                (Ty::Timestamp, Ty::Timestamp) => Ok(Ty::Duration),
                (Ty::Timestamp, Ty::Duration) => Ok(Ty::Timestamp),
                (x, y) if x == y && (x.numeric() || *x == Ty::Duration) => Ok(x.clone()),
                _ => bad("subtracts values that cannot be subtracted"),
            },
            None => bad("needs two values"),
        },
        "_*_" | "_/_" | "_%_" => match two() {
            Some((Ty::Dyn, x)) | Some((x, Ty::Dyn)) => Ok(x.clone()),
            Some((x, y)) if x == y && x.numeric() => Ok(x.clone()),
            _ => bad("needs two numbers of one type"),
        },
        "-_" => match args.as_slice() {
            [x] if x.numeric() || matches!(x, Ty::Duration | Ty::Dyn) => Ok(x.clone()),
            _ => bad("needs a number"),
        },
        "_[_]" => match two() {
            Some((Ty::List(t), Ty::Int | Ty::Uint | Ty::Dyn)) => Ok((**t).clone()),
            Some((Ty::Map(t), _)) => Ok((**t).clone()),
            // The kernel resolves the instants an expression names: an index names none.
            Some((Ty::Object(n, _), _)) if n == INSTANTS => {
                Err(format!("write `{INSTANTS}.<name>`, not an index"))
            }
            Some((Ty::Dyn | Ty::Object(..), _)) => Ok(Ty::Dyn),
            _ => bad("indexes something that is not a list or a map"),
        },
        "size" => match target.as_ref().or(args.first()) {
            Some(Ty::String | Ty::Bytes | Ty::List(_) | Ty::Map(_) | Ty::Dyn) => Ok(Ty::Int),
            _ => bad("needs a string, list or map"),
        },
        "contains" => match (&target, args.as_slice()) {
            (Some(Ty::String | Ty::Dyn), [Ty::String | Ty::Dyn]) => Ok(Ty::Bool),
            (Some(Ty::List(t)), [a]) if comparable(t, a) => Ok(Ty::Bool),
            _ => bad("needs a string or list"),
        },
        "startsWith" | "endsWith" => match (&target, args.as_slice()) {
            (Some(Ty::String | Ty::Dyn), [Ty::String | Ty::Dyn]) => Ok(Ty::Bool),
            _ => bad("needs strings"),
        },
        "timestamp" => match args.as_slice() {
            [Ty::String | Ty::Timestamp | Ty::Dyn] => Ok(Ty::Timestamp),
            _ => bad("needs a string"),
        },
        "duration" => match args.as_slice() {
            [Ty::String | Ty::Duration | Ty::Dyn] => Ok(Ty::Duration),
            _ => bad("needs a string"),
        },
        "string" => match args.as_slice() {
            [_] => Ok(Ty::String),
            _ => bad("needs one value"),
        },
        "int" => match args.as_slice() {
            [x] if x.numeric() || matches!(x, Ty::String | Ty::Timestamp | Ty::Dyn) => Ok(Ty::Int),
            _ => bad("needs a number, a string or a timestamp"),
        },
        "double" => match args.as_slice() {
            [x] if x.numeric() || matches!(x, Ty::String | Ty::Dyn) => Ok(Ty::Double),
            _ => bad("needs a number or a string"),
        },
        "max" | "min" => {
            let all: Vec<&Ty> = target.iter().chain(args.iter()).collect();
            match all.first() {
                Some(first) if all.iter().all(|t| ordered(first, t)) => Ok((*first).clone()),
                _ => bad("needs values of one ordered type"),
            }
        }
        "getFullYear" | "getMonth" | "getDayOfYear" | "getDayOfMonth" | "getDate"
        | "getDayOfWeek" | "getHours" | "getMinutes" | "getSeconds" | "getMilliseconds" => {
            match (&target, args.as_slice()) {
                (Some(Ty::Timestamp | Ty::Dyn), [] | [Ty::String]) => Ok(Ty::Int),
                (Some(Ty::Duration), []) => Ok(Ty::Int),
                _ => bad("needs a timestamp (and an optional zone)"),
            }
        }
        _ => Err(format!("unknown function `{f}`")),
    }
}

#[cfg(test)]
mod parse_tests {
    use super::{PARSED, PARSED_MAX, parse};

    /// A source parsed once is read back from the map; a refusal is never kept; the map never passes its bound,
    /// whatever number of sources it is given.
    #[test]
    fn a_parsed_source_is_kept_and_the_kept_ones_stay_bounded() {
        let marked = parse("record.marked == 2").unwrap();
        PARSED.lock().unwrap().insert(
            "record.kept == 1".into(),
            std::sync::Arc::new(marked.clone()),
        );
        assert_eq!(
            parse("record.kept == 1"),
            Ok(marked),
            "parse: a kept source is read back, not parsed again"
        );
        assert_eq!(parse("record.a == 1"), parse("record.a == 1"));
        assert!(
            parse("now <").is_err(),
            "parse: a truncated expression is refused"
        );
        assert!(
            !PARSED.lock().unwrap().contains_key("now <"),
            "parse: a refused source is not kept"
        );
        for i in 0..PARSED_MAX + 10 {
            parse(&format!("record.n == {i}")).unwrap();
        }
        let kept = PARSED.lock().unwrap().len();
        assert!(
            kept <= PARSED_MAX,
            "parse: the kept sources stay bounded ({kept})"
        );
    }
}
