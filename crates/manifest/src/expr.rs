//! Closed expressions of computed read-model columns: a small CEL subset, parsed like every pack expression
//! (`cel::parse`; `cel::check` types expressions the kernel evaluates, this module those the database does) and typed
//! against the record's columns at load. Anything outside the subset is a load error, so a computed column can
//! always be stored as a database-generated column (one source: the blueprint; one evaluator: the database).
//!
//! The subset: column names (the record's own fields; never reference labels, which are masked per reader), text, int, bool and `null`
//! literals, `+` (text concatenation, a null text is empty; or int addition), `-` and `*` on ints, `/` of an int by a
//! positive int literal (integer division, truncating toward zero as the database does; a zero, negative or
//! non-literal divisor is a load error, so the column never fails at a write), comparisons
//! of two values of one type, `x == null` / `x != null`, `&&`, `||`, `!`, `c ? a : b`, `size(text)`,
//! `fold(text)` (the text in lower case, without the spaces around it: what a unique name is compared by) and
//! `add_months(date, int)` (a date some whole months later; null when either is null), and a map literal of
//! identifier keys to bools (`{'info_meeting': info_meeting_on != null}`, G-PCA-5: a JSON object, never null, for a
//! `steps` cell), only as the whole expression.
use cel_parser::ast::{Expr, IdedExpr};
use cel_parser::reference::Val;

use crate::FieldType;

/// A typed closed expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Closed {
    Col(String),
    Text(String),
    Int(i64),
    Bool(bool),
    Null,
    /// SQL operator, operands, and whether it is a text concatenation.
    Bin(&'static str, Box<Closed>, Box<Closed>),
    Not(Box<Closed>),
    IsNull(Box<Closed>, bool),
    If(Box<Closed>, Box<Closed>, Box<Closed>),
    Size(Box<Closed>),
    Fold(Box<Closed>),
    /// A date plus whole months (both immutable in SQL, so the column can be generated).
    AddMonths(Box<Closed>, Box<Closed>),
    /// A JSON object of identifier keys to bools, in declaration order (a null bool reads false).
    Map(Vec<(String, Closed)>),
}

impl Closed {
    /// The SQL text (identifiers are validated column names; literals are quoted).
    pub fn sql(&self) -> String {
        match self {
            Closed::Col(c) => c.clone(),
            Closed::Text(s) => format!("'{}'", s.replace('\'', "''")),
            Closed::Int(i) => i.to_string(),
            Closed::Bool(b) => b.to_string(),
            Closed::Null => "NULL".into(),
            Closed::Bin("||", a, b) => format!("({} || {})", a.text_sql(), b.text_sql()),
            Closed::Bin(op, a, b) => format!("({} {op} {})", a.sql(), b.sql()),
            Closed::Not(a) => format!("(NOT {})", a.sql()),
            Closed::IsNull(a, true) => format!("({} IS NULL)", a.sql()),
            Closed::IsNull(a, false) => format!("({} IS NOT NULL)", a.sql()),
            Closed::If(c, a, b) => format!(
                "(CASE WHEN {} THEN {} ELSE {} END)",
                c.sql(),
                a.sql(),
                b.sql()
            ),
            Closed::Size(a) => format!("char_length(coalesce({}, ''))", a.sql()),
            Closed::Fold(a) => format!("lower(btrim({}))", a.sql()),
            Closed::AddMonths(d, n) => {
                format!(
                    "(({} + make_interval(months => {}::int))::date)",
                    d.sql(),
                    n.sql()
                )
            }
            // Text cast to jsonb: jsonb_build_object is only stable, and a generated column needs an immutable
            // expression. Keys are identifiers (checked at compile), so they need no escaping; a null value reads false.
            Closed::Map(entries) => format!(
                "('{{' || {} || '}}')::jsonb",
                entries
                    .iter()
                    .map(|(k, v)| format!(
                        "'\"{k}\":' || CASE WHEN {} THEN 'true' ELSE 'false' END",
                        v.sql()
                    ))
                    .collect::<Vec<_>>()
                    .join(" || ',' || ")
            ),
        }
    }

    /// A text operand of a concatenation: a null text reads as empty (literals and concatenations are never
    /// null).
    fn text_sql(&self) -> String {
        match self {
            Closed::Text(_) | Closed::Bin("||", ..) => self.sql(),
            other => format!("coalesce({}, '')", other.sql()),
        }
    }

    /// Column names the expression reads.
    pub fn columns(&self) -> Vec<&str> {
        let mut out = vec![];
        self.walk(&mut |e| {
            if let Closed::Col(c) = e {
                out.push(c.as_str());
            }
        });
        out
    }

    fn walk<'a>(&'a self, f: &mut dyn FnMut(&'a Closed)) {
        f(self);
        match self {
            Closed::Bin(_, a, b) => {
                a.walk(f);
                b.walk(f);
            }
            Closed::Not(a) | Closed::IsNull(a, _) | Closed::Size(a) | Closed::Fold(a) => a.walk(f),
            Closed::If(c, a, b) => {
                c.walk(f);
                a.walk(f);
                b.walk(f);
            }
            Closed::AddMonths(a, b) => {
                a.walk(f);
                b.walk(f);
            }
            Closed::Map(entries) => entries.iter().for_each(|(_, v)| v.walk(f)),
            _ => {}
        }
    }
}

/// Types inside the subset (`None` = the `null` literal, which fits any).
type Ty = Option<FieldType>;

/// Parses and types `src`. `column` gives the type of a readable column name. The result type is text, int, bool,
/// date, or json for a map literal (the whole expression only).
pub fn compile(
    src: &str,
    column: &dyn Fn(&str) -> Option<FieldType>,
) -> Result<(Closed, FieldType), String> {
    let ast = crate::cel::parse(src)?;
    if let Expr::Map(m) = &ast.expr {
        return map(m, column).map(|e| (e, FieldType::Json));
    }
    let (e, t) = node(&ast, column)?;
    match t {
        Some(t @ (FieldType::Text | FieldType::Int | FieldType::Bool | FieldType::Date)) => {
            Ok((e, t))
        }
        _ => Err("an expression gives text, int, bool or date".into()),
    }
}

/// A map literal: 1 to 20 entries, each an identifier key (a text literal of `[a-z][a-z0-9_]*`, once) to a bool.
fn map(
    m: &cel_parser::ast::MapExpr,
    column: &dyn Fn(&str) -> Option<FieldType>,
) -> Result<Closed, String> {
    if m.entries.is_empty() || m.entries.len() > 20 {
        return Err("a map takes 1 to 20 entries".into());
    }
    let mut out: Vec<(String, Closed)> = vec![];
    for en in &m.entries {
        let cel_parser::ast::EntryExpr::MapEntry(en) = &en.expr else {
            return Err("a map entry is 'key': value".into());
        };
        let key = match &en.key.expr {
            Expr::Literal(Val::String(k))
                if !en.optional
                    && k.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                    && k.chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') =>
            {
                k.to_string()
            }
            _ => return Err("a map key is an identifier text literal".into()),
        };
        if out.iter().any(|(k, _)| *k == key) {
            return Err(format!("map key {key} given twice"));
        }
        match node(&en.value, column)? {
            (v, Some(FieldType::Bool)) => out.push((key, v)),
            _ => return Err(format!("map value of {key}: a bool")),
        }
    }
    Ok(Closed::Map(out))
}

fn node(e: &IdedExpr, column: &dyn Fn(&str) -> Option<FieldType>) -> Result<(Closed, Ty), String> {
    match &e.expr {
        Expr::Ident(n) => {
            let t = column(n).ok_or_else(|| format!("unknown column {n}"))?;
            Ok((Closed::Col(n.clone()), Some(t)))
        }
        Expr::Literal(Val::String(s)) => {
            if s.chars().any(|c| c.is_control() || c == '\\') {
                return Err("text literals take no control characters or backslashes".into());
            }
            Ok((Closed::Text(s.clone()), Some(FieldType::Text)))
        }
        Expr::Literal(Val::Int(i)) => Ok((Closed::Int(*i), Some(FieldType::Int))),
        Expr::Literal(Val::Boolean(b)) => Ok((Closed::Bool(*b), Some(FieldType::Bool))),
        Expr::Literal(Val::Null) => Ok((Closed::Null, None)),
        Expr::Call(c) => call(&c.func_name, c.target.as_deref(), &c.args, column),
        _ => Err("outside the expression subset".into()),
    }
}

fn call(
    name: &str,
    target: Option<&IdedExpr>,
    args: &[IdedExpr],
    column: &dyn Fn(&str) -> Option<FieldType>,
) -> Result<(Closed, Ty), String> {
    use FieldType::*;
    let mut all: Vec<&IdedExpr> = target.into_iter().collect();
    all.extend(args);
    let ops: Vec<(Closed, Ty)> = all
        .iter()
        .map(|a| node(a, column))
        .collect::<Result<_, _>>()?;
    let want = |i: usize, t: FieldType| -> Result<Closed, String> {
        match &ops[i].1 {
            Some(x) if *x == t => Ok(ops[i].0.clone()),
            other => Err(format!("{name}: expected {t:?}, got {other:?}")),
        }
    };
    let b = |x: Closed| Box::new(x);
    let arity = |n: usize| {
        if ops.len() == n {
            Ok(())
        } else {
            Err(format!("{name}: {n} operands"))
        }
    };
    match name {
        "_+_" => {
            arity(2)?;
            match ops[0].1 {
                Some(Text) => Ok((
                    Closed::Bin("||", b(want(0, Text)?), b(want(1, Text)?)),
                    Some(Text),
                )),
                Some(Int) => Ok((
                    Closed::Bin("+", b(want(0, Int)?), b(want(1, Int)?)),
                    Some(Int),
                )),
                _ => Err("+ takes text or int".into()),
            }
        }
        "_-_" | "_*_" => {
            arity(2)?;
            let op = if name == "_-_" { "-" } else { "*" };
            Ok((
                Closed::Bin(op, b(want(0, Int)?), b(want(1, Int)?)),
                Some(Int),
            ))
        }
        "_/_" => {
            arity(2)?;
            match &ops[1] {
                (Closed::Int(n), Some(Int)) if *n > 0 => Ok((
                    Closed::Bin("/", b(want(0, Int)?), b(Closed::Int(*n))),
                    Some(Int),
                )),
                _ => Err("/ takes a positive int literal divisor".into()),
            }
        }
        "_==_" | "_!=_" | "_<_" | "_<=_" | "_>_" | "_>=_" => {
            arity(2)?;
            let eq = name == "_==_" || name == "_!=_";
            match (&ops[0], &ops[1]) {
                ((x, Some(_)), (Closed::Null, None)) | ((Closed::Null, None), (x, Some(_)))
                    if eq =>
                {
                    Ok((Closed::IsNull(b(x.clone()), name == "_==_"), Some(Bool)))
                }
                ((x, Some(tx)), (y, Some(ty)))
                    if tx == ty && matches!(tx, Text | Int | Bool | Date | Timestamp | Uuid) =>
                {
                    let op = match name {
                        "_==_" => "=",
                        "_!=_" => "<>",
                        "_<_" => "<",
                        "_<=_" => "<=",
                        "_>_" => ">",
                        _ => ">=",
                    };
                    Ok((Closed::Bin(op, b(x.clone()), b(y.clone())), Some(Bool)))
                }
                _ => Err(format!("{name}: operands of one type")),
            }
        }
        "_&&_" | "_||_" => {
            arity(2)?;
            let op = if name == "_&&_" { "AND" } else { "OR" };
            Ok((
                Closed::Bin(op, b(want(0, Bool)?), b(want(1, Bool)?)),
                Some(Bool),
            ))
        }
        "!_" => {
            arity(1)?;
            Ok((Closed::Not(b(want(0, Bool)?)), Some(Bool)))
        }
        "_?_:_" => {
            arity(3)?;
            let c = want(0, Bool)?;
            let t = match (ops[1].1, ops[2].1) {
                (Some(x), Some(y)) if x == y => Some(x),
                (Some(x), None) | (None, Some(x)) => Some(x),
                _ => return Err("?: branches of one type".into()),
            };
            Ok((
                Closed::If(b(c), b(ops[1].0.clone()), b(ops[2].0.clone())),
                t,
            ))
        }
        "size" => {
            arity(1)?;
            Ok((Closed::Size(b(want(0, Text)?)), Some(Int)))
        }
        "fold" => {
            arity(1)?;
            Ok((Closed::Fold(b(want(0, Text)?)), Some(Text)))
        }
        "add_months" => {
            arity(2)?;
            Ok((
                Closed::AddMonths(b(want(0, Date)?), b(want(1, Int)?)),
                Some(Date),
            ))
        }
        other => Err(format!("{other} is outside the expression subset")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cols(n: &str) -> Option<FieldType> {
        match n {
            "first_name" | "last_name" | "group_label" => Some(FieldType::Text),
            "age" => Some(FieldType::Int),
            "birth_date" => Some(FieldType::Date),
            _ => None,
        }
    }

    #[test]
    fn a_map_of_bools_compiles_to_a_json_object() {
        let (e, t) = compile("{'named': first_name != null, 'adult': age >= 18}", &cols).unwrap();
        assert_eq!(t, FieldType::Json);
        assert_eq!(
            e.sql(),
            "('{' || '\"named\":' || CASE WHEN (first_name IS NOT NULL) THEN 'true' ELSE 'false' END || ',' || '\"adult\":' || CASE WHEN (age >= 18) THEN 'true' ELSE 'false' END || '}')::jsonb"
        );
        for (bad, why) in [
            ("{'n': first_name}", "map value of n: a bool"),
            (
                "{'N x': age > 1}",
                "a map key is an identifier text literal",
            ),
            ("{'a': age > 1, 'a': age > 2}", "map key a given twice"),
            (
                "age > 1 ? {'a': true} : {'a': false}",
                "outside the expression subset",
            ),
        ] {
            assert_eq!(
                compile(bad, &cols).map(|_| ()),
                Err(why.to_string()),
                "{bad}"
            );
        }
    }

    #[test]
    fn subset_compiles_to_sql() {
        let (e, t) = compile("first_name + ' ' + last_name", &cols).unwrap();
        assert_eq!(t, FieldType::Text);
        assert_eq!(
            e.sql(),
            "((coalesce(first_name, '') || ' ') || coalesce(last_name, ''))"
        );
        let (e, t) = compile("group_label == null ? 'none' : group_label", &cols).unwrap();
        assert_eq!(t, FieldType::Text);
        assert_eq!(e.columns(), vec!["group_label", "group_label"]);
        let (_, t) = compile("birth_date != null && age * 2 >= size(last_name)", &cols).unwrap();
        assert_eq!(t, FieldType::Bool);
        let (e, t) = compile("fold(first_name)", &cols).unwrap();
        assert_eq!(
            (e.sql().as_str(), t),
            ("lower(btrim(first_name))", FieldType::Text)
        );
        let (e, t) = compile("age * 3 / 2", &cols).unwrap();
        assert_eq!((e.sql().as_str(), t), ("((age * 3) / 2)", FieldType::Int));
        let (e, _) = compile("first_name + \"it's\"", &cols).unwrap();
        assert!(e.sql().contains("'it''s'"), "{}", e.sql());
        let (e, t) = compile(
            "birth_date == null ? null : add_months(birth_date, age)",
            &cols,
        )
        .unwrap();
        assert_eq!(t, FieldType::Date);
        assert_eq!(
            e.sql(),
            "(CASE WHEN (birth_date IS NULL) THEN NULL ELSE ((birth_date + make_interval(months => age::int))::date) END)"
        );
    }

    #[test]
    fn anything_else_is_refused() {
        for bad in [
            "nope",
            "first_name + 1",
            "age + 'x'",
            "first_name.startsWith('a')",
            "[1, 2]",
            "first_name.size()  > 1 ? 1 : 'x'",
            "add_months(birth_date, 'x')",
            "add_months(age, 3)",
            "fold(age)",
            "first_name + 'a\\\\b'",
            "has(first_name)",
            "1.5 > age",
            "age / 0",
            "age / -2",
            "age / age",
            "100 / (age + 1)",
            "first_name / 2",
        ] {
            assert!(compile(bad, &cols).is_err(), "{bad} compiled");
        }
    }
}
