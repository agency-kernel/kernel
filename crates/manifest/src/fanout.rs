//! The declared filter of a schedule's fan-out (docs/automations.md): which records one firing plans jobs for.
//!
//! The pack writes it in CEL over `record` and `now` (the firing's instant). It is type-checked at load like every
//! other expression, and it must also fit a closed subset that compiles to the typed list filter of
//! docs/filters.md, so the kernel reads only the matching rows, in SQL, under the principal's view residual, and
//! the fan-out cap counts matching records only. The subset:
//!
//! - `record.f == v`, `record.f != v`, `record.f in [v, ...]`, `!(record.f in [v, ...])`;
//! - `record.f >= x`, `record.f < x` (range bounds, as the list filter has them: from inclusive, to exclusive); on
//!   an int field `>` and `<=` too (`> n` is `>= n + 1`);
//! - `record.f == null`, `record.f != null`;
//! - `&&`, `||` and parentheses.
//!
//! `v` is a literal; `x` is a literal, `settings.<name>` (an int the agency chose, `Trigger::Schedule`), `now`, or `now + duration('..')` / `now - duration('..')`. Anything else
//! (a function, a field on the right, a comparison of two fields) is refused: it would have to be evaluated per
//! row, which is what the job's `when` is for.
use cel_parser::ast::{Expr, IdedExpr};
use cel_parser::reference::Val;
use chrono::{DateTime, TimeDelta, Utc};
use serde_json::{Value as J, json};
use std::collections::BTreeMap;

/// What a filter's right side may name.
struct Given<'a> {
    now: DateTime<Utc>,
    settings: &'a BTreeMap<String, i64>,
}

/// The filter's wire form (docs/filters.md) with `now` and `settings` set to these values. The error says what is outside the subset.
pub fn to_filter(
    src: &str,
    now: DateTime<Utc>,
    settings: &BTreeMap<String, i64>,
) -> Result<J, String> {
    node(&crate::cel::parse(src)?, &Given { now, settings })
}

/// Fields of `record` the filter reads (each must be in the entity's `list.filter`).
pub fn fields(src: &str) -> std::collections::BTreeSet<String> {
    crate::cel::selected(src, "record")
}

fn node(e: &IdedExpr, given: &Given) -> Result<J, String> {
    let Expr::Call(c) = &e.expr else {
        return Err("a filter is a comparison of a record field, or && / || of them".into());
    };
    if c.target.is_some() {
        return Err(format!(
            "{} is not allowed in a fan-out filter",
            c.func_name
        ));
    }
    let two = || match c.args.as_slice() {
        [a, b] => Ok((a, b)),
        _ => Err(format!("{} takes two operands", c.func_name)),
    };
    match c.func_name.as_str() {
        "_&&_" | "_||_" => {
            let key = if c.func_name == "_&&_" { "and" } else { "or" };
            let (a, b) = two()?;
            let mut kids = vec![];
            for x in [a, b] {
                let j = node(x, given)?;
                // `a && b && c` parses as `(a && b) && c`: flatten groups of the same kind.
                match j.get(key).and_then(J::as_array) {
                    Some(inner) => kids.extend(inner.iter().cloned()),
                    None => kids.push(j),
                }
            }
            Ok(json!({ key: kids }))
        }
        "!_" => match c.args.as_slice() {
            [x] => match &x.expr {
                Expr::Call(inner) if inner.func_name == "@in" => {
                    let (field, values) = membership(inner)?;
                    Ok(json!({ "field": field, "op": "not_in", "values": values }))
                }
                _ => Err("! applies only to `record.f in [...]`".into()),
            },
            _ => Err("! takes one operand".into()),
        },
        "@in" => {
            let (field, values) = membership(c)?;
            Ok(json!({ "field": field, "op": "in", "values": values }))
        }
        op @ ("_==_" | "_!=_" | "_>=_" | "_<_" | "_>_" | "_<=_") => {
            let (a, b) = two()?;
            let field = field_of(a)?;
            let v = operand(b, given)?;
            Ok(match (op, &v) {
                ("_==_", J::Null) => json!({ "field": field, "op": "is_empty" }),
                ("_!=_", J::Null) => json!({ "field": field, "op": "is_not_empty" }),
                (_, J::Null) => return Err(format!("{field}: only == and != compare with null")),
                ("_==_", _) => json!({ "field": field, "op": "eq", "value": v }),
                ("_!=_", _) => json!({ "field": field, "op": "not_in", "values": [v] }),
                ("_>=_", _) => json!({ "field": field, "op": "range", "from": v }),
                ("_<_", _) => json!({ "field": field, "op": "range", "to": v }),
                ("_>_", _) => match v.as_i64() {
                    Some(n) => json!({ "field": field, "op": "range", "from": n + 1 }),
                    None => return Err(format!("{field}: use >= (from, inclusive) instead of >")),
                },
                _ => match v.as_i64() {
                    Some(n) => json!({ "field": field, "op": "range", "to": n + 1 }),
                    None => return Err(format!("{field}: use < (to, exclusive) instead of <=")),
                },
            })
        }
        other => Err(format!("{other} is not allowed in a fan-out filter")),
    }
}

/// `record.f in [literals]`.
fn membership(c: &cel_parser::ast::CallExpr) -> Result<(String, Vec<J>), String> {
    let [a, b] = c.args.as_slice() else {
        return Err("in takes two operands".into());
    };
    let field = field_of(a)?;
    let Expr::List(l) = &b.expr else {
        return Err(format!("{field}: in needs a list of literals"));
    };
    if l.elements.is_empty() {
        return Err(format!("{field}: in needs at least one value"));
    }
    let values = l
        .elements
        .iter()
        .map(|x| match &x.expr {
            Expr::Literal(v) => literal(v),
            _ => Err(format!("{field}: in needs a list of literals")),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((field, values))
}

fn field_of(e: &IdedExpr) -> Result<String, String> {
    match &e.expr {
        Expr::Select(s) if !s.test => match &s.operand.expr {
            Expr::Ident(n) if n == "record" => Ok(s.field.clone()),
            _ => Err("the left operand must be a field of record".into()),
        },
        _ => Err("the left operand must be a field of record".into()),
    }
}

fn literal(v: &Val) -> Result<J, String> {
    Ok(match v {
        Val::String(s) => J::String(s.clone()),
        Val::Boolean(b) => J::Bool(*b),
        Val::Int(i) => json!(i),
        Val::UInt(u) => json!(u),
        Val::Null => J::Null,
        Val::Double(_) | Val::Bytes(_) => return Err("doubles and bytes do not filter".into()),
    })
}

/// A literal, `settings.<name>`, `now`, or `now ± duration('..')`.
fn operand(e: &IdedExpr, given: &Given) -> Result<J, String> {
    let now = given.now;
    let instant = |t: DateTime<Utc>| J::String(t.to_rfc3339());
    match &e.expr {
        Expr::Literal(v) => literal(v),
        Expr::Select(s)
            if !s.test && matches!(&s.operand.expr, Expr::Ident(n) if n == "settings") =>
        {
            let v = given.settings.get(&s.field);
            v.map(|v| json!(v))
                .ok_or_else(|| format!("settings.{}: not in the schedule's settings", s.field))
        }
        Expr::Ident(n) if n == "now" => Ok(instant(now)),
        Expr::Call(c) if c.target.is_none() && (c.func_name == "_+_" || c.func_name == "_-_") => {
            let [a, b] = c.args.as_slice() else {
                return Err("+ and - take two operands".into());
            };
            if !matches!(&a.expr, Expr::Ident(n) if n == "now") {
                return Err("only now + duration('..') or now - duration('..')".into());
            }
            let d = match &b.expr {
                Expr::Call(d) if d.func_name == "duration" && d.target.is_none() => {
                    match d.args.as_slice() {
                        [
                            IdedExpr {
                                expr: Expr::Literal(Val::String(s)),
                                ..
                            },
                        ] => duration(s)?,
                        _ => return Err("duration takes one string literal".into()),
                    }
                }
                _ => return Err("only now + duration('..') or now - duration('..')".into()),
            };
            let t = if c.func_name == "_+_" {
                now.checked_add_signed(d)
            } else {
                now.checked_sub_signed(d)
            };
            t.map(instant)
                .ok_or_else(|| "the instant is out of range".into())
        }
        _ => Err("a value must be a literal, a setting, now, or now ± duration('..')".into()),
    }
}

/// A CEL duration literal of hours, minutes and seconds (`24h`, `1h30m`, `90s`).
fn duration(s: &str) -> Result<TimeDelta, String> {
    let bad = || format!("duration {s:?}: use h, m and s, for example 24h or 1h30m");
    let (mut total, mut num) = (0i64, String::new());
    for ch in s.chars() {
        if ch.is_ascii_digit() {
            num.push(ch);
            continue;
        }
        let n: i64 = num.parse().map_err(|_| bad())?;
        num.clear();
        let unit = match ch {
            'h' => 3600,
            'm' => 60,
            's' => 1,
            _ => return Err(bad()),
        };
        total = n
            .checked_mul(unit)
            .and_then(|x| total.checked_add(x))
            .ok_or_else(bad)?;
    }
    if !num.is_empty() || s.is_empty() {
        return Err(bad());
    }
    TimeDelta::try_seconds(total).ok_or_else(bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_filter(src: &str, now: DateTime<Utc>) -> Result<J, String> {
        super::to_filter(src, now, &BTreeMap::from([("least".to_string(), 3)]))
    }

    fn at() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-03-02T18:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn the_subset_compiles_to_list_filter_terms() {
        let f = to_filter(
            "record.status == 'planned' && record.starts_at >= now && record.starts_at < now + duration('24h')",
            at(),
        )
        .unwrap();
        assert_eq!(
            f,
            json!({ "and": [
                { "field": "status", "op": "eq", "value": "planned" },
                { "field": "starts_at", "op": "range", "from": "2026-03-02T18:00:00+00:00" },
                { "field": "starts_at", "op": "range", "to": "2026-03-03T18:00:00+00:00" },
            ]})
        );
        assert_eq!(
            to_filter("record.status in ['a', 'b'] || record.title == null", at()).unwrap(),
            json!({ "or": [
                { "field": "status", "op": "in", "values": ["a", "b"] },
                { "field": "title", "op": "is_empty" },
            ]})
        );
        assert_eq!(
            to_filter(
                "!(record.status in ['a']) && record.n > 2 && record.n <= 5",
                at()
            )
            .unwrap(),
            json!({ "and": [
                { "field": "status", "op": "not_in", "values": ["a"] },
                { "field": "n", "op": "range", "from": 3 },
                { "field": "n", "op": "range", "to": 6 },
            ]})
        );
        assert_eq!(
            to_filter(
                "record.status != 'x' && record.at < now - duration('1h30m')",
                at()
            )
            .unwrap()["and"][1]["to"],
            json!("2026-03-02T16:30:00+00:00")
        );
        assert_eq!(
            to_filter("record.n >= settings.least", at()).unwrap(),
            json!({ "field": "n", "op": "range", "from": 3 }),
        );
    }

    #[test]
    fn what_needs_a_row_is_refused() {
        for (src, why) in [
            ("record.a == record.b", "a value must be"),
            ("now < record.starts_at", "left operand"),
            ("record.starts_at > now", "use >="),
            ("record.starts_at <= now", "use <"),
            ("record.title.startsWith('a')", "not allowed"),
            ("size(record.title) > 1", "left operand"),
            ("record.status == 'a' ? true : false", "not allowed"),
            ("has(record.data.x)", "a filter is"),
            ("!(record.a == 1)", "! applies only"),
            (
                "record.a >= settings.other",
                "not in the schedule's settings",
            ),
            ("record.a in [record.b]", "list of literals"),
            ("record.a < now + duration('1d')", "duration"),
            ("record.a < 1.5", "doubles"),
            ("record.a ==", "does not parse"),
        ] {
            let e = to_filter(src, at()).unwrap_err();
            assert!(e.contains(why), "{src}: {e}");
        }
    }
}
