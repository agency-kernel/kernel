//! A condition as a tree, for a page that draws it as a sentence (ADR 033 decision 21), and back as its text. Only the
//! text is stored, and the kernel alone reads and writes it. A leaf is `{ read, op, value }`; `{ all }`, `{ any }` and
//! `{ not }` join them. What no tree says (a sum, a date moved by a span) has none, and stays its text.
use cel_parser::ast::{Expr, IdedExpr};
use cel_parser::reference::Val;
use serde_json::{Map, json};

use crate::cel;
use crate::model::Json;

/// The comparisons as both forms write them, each with the one that says it from the other side.
const COMPARED: [(&str, &str); 6] = [
    ("==", "=="),
    ("!=", "!="),
    ("<", ">"),
    ("<=", ">="),
    (">", "<"),
    (">=", "<="),
];
/// The read value is one of a list.
const IN: &str = "in";
/// The read list holds a value.
const HAS: &str = "has";
/// The read yes or no is a yes.
const YES: &str = "yes";
const ROOTS: [&str; 4] = ["record", "related", "settings", "inputs"];
const TIMES: [&str; 2] = ["now", "today"];

/// `src` as a tree; none when it says more than a tree does, does not parse, or is longer than `chars` or nested too
/// deep to be read at all (`cel::bounded`: a stack overflow ends the process).
pub fn tree(src: &str, chars: usize) -> Option<Json> {
    let parse = |src: &str| {
        cel::bounded(src, chars).ok()?;
        cel::parse(src).ok()
    };
    let out = of(&parse(src)?)?;
    // Only what reads back as itself is drawn: the page saves the text of the tree it shows.
    let again = text(&out).ok()?;
    let same = again == src || of(&parse(&again)?).as_ref() == Some(&out);
    same.then_some(out)
}

fn of(e: &IdedExpr) -> Option<Json> {
    if let Some(read) = path(e) {
        return Some(json!({ "read": read, "op": YES }));
    }
    let c = match &e.expr {
        Expr::Literal(Val::Boolean(true)) => return Some(json!({ "all": [] })),
        Expr::Literal(Val::Boolean(false)) => return Some(json!({ "any": [] })),
        Expr::Call(c) => c,
        _ => return None,
    };
    let (l, r) = match (c.func_name.as_str(), c.args.as_slice()) {
        ("!_", [x]) => return Some(json!({ "not": of(x)? })),
        ("_&&_", _) => return joined(e, "_&&_").map(|x| json!({ "all": x })),
        ("_||_", _) => return joined(e, "_||_").map(|x| json!({ "any": x })),
        (_, [l, r]) => (l, r),
        _ => return None,
    };
    if c.func_name == "@in" {
        return Some(match (path(l), path(r)) {
            (Some(read), _) => json!({ "read": read, "op": IN, "value": list(r)? }),
            (None, Some(read)) => json!({ "read": read, "op": HAS, "value": scalar(l)? }),
            _ => return None,
        });
    }
    let op = c.func_name.strip_prefix('_')?.strip_suffix('_')?;
    let (op, back) = COMPARED.into_iter().find(|(x, _)| *x == op)?;
    Some(match (path(l), path(r)) {
        (Some(read), _) => json!({ "read": read, "op": op, "value": value(r)? }),
        (None, Some(read)) => json!({ "read": read, "op": back, "value": scalar(l)? }),
        _ => return None,
    })
}

/// The sides of a chain of one join, in order.
fn joined(e: &IdedExpr, op: &str) -> Option<Vec<Json>> {
    match &e.expr {
        Expr::Call(c) if c.func_name == op => {
            let each = c.args.iter().map(|x| joined(x, op));
            Some(each.collect::<Option<Vec<_>>>()?.concat())
        }
        _ => Some(vec![of(e)?]),
    }
}

/// `record.kind`, `related.level.code`, `today`, `size(record.modes)`.
fn path(e: &IdedExpr) -> Option<String> {
    fn names(e: &IdedExpr) -> Option<String> {
        match &e.expr {
            Expr::Ident(n) => Some(n.clone()),
            Expr::Select(s) if !s.test => Some(format!("{}.{}", names(&s.operand)?, s.field)),
            _ => None,
        }
    }
    let read = match &e.expr {
        Expr::Call(c) if c.func_name == "size" => {
            let of = c.target.as_deref().or(c.args.first())?;
            format!("size({})", names(of)?)
        }
        _ => names(e)?,
    };
    readable(&read).then_some(read)
}

fn readable(read: &str) -> bool {
    let sized = read.strip_prefix("size(").and_then(|r| r.strip_suffix(')'));
    let name = |n: &str| {
        let mut c = n.chars();
        c.next().is_some_and(|c| c.is_ascii_lowercase() || c == '_')
            && c.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    };
    let mut parts = sized.unwrap_or(read).split('.');
    let root = parts.next().unwrap_or_default();
    let rest: Vec<&str> = parts.collect();
    match rest.is_empty() {
        true => sized.is_none() && TIMES.contains(&root),
        false => ROOTS.contains(&root) && rest.into_iter().all(name),
    }
}

fn value(e: &IdedExpr) -> Option<Json> {
    match path(e) {
        Some(read) => Some(json!({ "read": read })),
        None => scalar(e),
    }
}

fn list(e: &IdedExpr) -> Option<Json> {
    match &e.expr {
        Expr::List(l) => l.elements.iter().map(scalar).collect(),
        _ => path(e).map(|read| json!({ "read": read })),
    }
}

fn scalar(e: &IdedExpr) -> Option<Json> {
    match &e.expr {
        Expr::Literal(v) => match v {
            Val::Null => Some(Json::Null),
            Val::Boolean(b) => Some(json!(b)),
            Val::Int(i) => Some(json!(i)),
            Val::Double(d) => serde_json::Number::from_f64(*d).map(Json::Number),
            Val::String(s) => Some(json!(s)),
            _ => None,
        },
        Expr::Call(c) if c.func_name == "-_" => {
            let x = scalar(c.args.first()?)?;
            let int = x.as_i64().and_then(i64::checked_neg).map(|i| json!(i));
            int.or_else(|| x.as_f64().map(|d| json!(-d)))
        }
        _ => None,
    }
}

/// The text of a tree, or what is wrong with it.
pub fn text(tree: &Json) -> Result<String, String> {
    written(tree, false)
}

/// `within`: a join in it stands in parentheses.
fn written(tree: &Json, within: bool) -> Result<String, String> {
    let bad = || format!("not a condition: {tree}");
    let o = tree.as_object().ok_or_else(bad)?;
    let known = |of: &[&str]| o.keys().all(|k| of.contains(&k.as_str()));
    for (key, sign, none) in [("all", " && ", "true"), ("any", " || ", "false")] {
        let Some(each) = o.get(key) else {
            continue;
        };
        let each = each.as_array().filter(|_| o.len() == 1).ok_or_else(bad)?;
        return match each.as_slice() {
            [] => Ok(none.into()),
            [one] => written(one, within),
            _ => {
                let each = each.iter().map(|x| written(x, true));
                let out = each.collect::<Result<Vec<_>, _>>()?.join(sign);
                Ok(if within { format!("({out})") } else { out })
            }
        };
    }
    if let Some(x) = o.get("not").filter(|_| o.len() == 1) {
        return Ok(format!("!({})", written(x, false)?));
    }
    let read = o.get("read").and_then(Json::as_str);
    let read = read.filter(|r| readable(r)).ok_or_else(bad)?;
    let op = o.get("op").and_then(Json::as_str).ok_or_else(bad)?;
    if op == YES && known(&["read", "op"]) {
        return Ok(read.into());
    }
    let value = o.get("value").filter(|_| known(&["read", "op", "value"]));
    let value = value.ok_or_else(bad)?;
    if op == HAS {
        return Ok(format!("{} in {read}", literal(value).ok_or_else(bad)?));
    }
    let other = value.as_object().map(|o| other(o).ok_or_else(bad));
    let other = other.transpose()?;
    if op == IN {
        let of = match (other, value.as_array()) {
            (Some(read), _) => Some(read),
            (None, Some(l)) => {
                let each: Option<Vec<String>> = l.iter().map(literal).collect();
                each.map(|l| format!("[{}]", l.join(", ")))
            }
            _ => None,
        };
        return Ok(format!("{read} in {}", of.ok_or_else(bad)?));
    }
    if !COMPARED.iter().any(|(x, _)| *x == op) {
        return Err(bad());
    }
    let to = other.or_else(|| literal(value)).ok_or_else(bad)?;
    Ok(format!("{read} {op} {to}"))
}

/// `{ read }` in the place of a value.
fn other(o: &Map<String, Json>) -> Option<String> {
    let read = o.get("read").filter(|_| o.len() == 1)?.as_str()?;
    readable(read).then(|| read.to_string())
}

fn literal(v: &Json) -> Option<String> {
    match v {
        Json::Null | Json::Bool(_) => Some(v.to_string()),
        Json::Number(n) => match n.as_i64() {
            Some(i) => Some(i.to_string()),
            None => {
                let text = format!("{:?}", n.as_f64()?);
                (!text.contains('e')).then_some(text)
            }
        },
        Json::String(s) => {
            let mut out = String::from("'");
            for c in s.chars() {
                match c {
                    '\\' | '\'' => out.extend(['\\', c]),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    c if c.is_control() => return None,
                    c => out.push(c),
                }
            }
            out.push('\'');
            Some(out)
        }
        _ => None,
    }
}
