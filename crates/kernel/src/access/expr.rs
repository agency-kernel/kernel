//! A policy condition as a typed tree (Cedar's JSON form of an expression, parsed once). Every policy analysis in
//! `access` (role attributes, unit reach, the baseline guard, field masks) walks this tree, never the raw JSON: a raw
//! walk has to guess a node's kind from the shape of an object, and a record literal's own map is an object too, so
//! a record field named like a node (`{"&&": principal in Role::"tutor"}["&&"]`, `{"Var": principal}["Var"]`) was
//! read as that node and skipped. Here a record's map is only ever a list of fields whose *values* are expressions,
//! each node kind has its own children, and a shape this module does not know is an error: the set is refused (fail
//! closed), never walked around.
use serde_json::{Map, Value};

/// One expression node. Literal values stay raw JSON (a value holds no expression).
#[derive(Debug)]
pub(crate) enum Expr<'a> {
    /// `{"Value": v}`: a literal (an entity literal is `{"__entity": {"type", "id"}}`).
    Lit(&'a Value),
    /// `{"Var": "principal" | "action" | "resource" | "context"}`.
    Var(&'a str),
    /// `!`, `neg`, `isEmpty`: one operand (`arg`). No analysis tells them apart, so the operator is not kept.
    Unary(Box<Expr<'a>>),
    /// `==`, `!=`, `in`, `<`, `<=`, `>`, `>=`, `&&`, `||`, `+`, `-`, `*`, `contains`, `containsAll`, `containsAny`,
    /// `getTag`, `hasTag`: `left` and `right`.
    Binary(&'a str, Box<Expr<'a>>, Box<Expr<'a>>),
    /// `.` (attribute access) and `has`: `left` and the attribute name.
    Attr(Box<Expr<'a>>, &'a str),
    Has(Box<Expr<'a>>, &'a str),
    /// `left is T` and `left is T in right`.
    Is(Box<Expr<'a>>, Option<Box<Expr<'a>>>),
    /// `left like "pattern"`.
    Like(Box<Expr<'a>>),
    /// `if c then a else b`.
    If(Box<Expr<'a>>, Box<Expr<'a>>, Box<Expr<'a>>),
    /// `[a, b]`.
    Set(Vec<Expr<'a>>),
    /// `{k: v}`: the field names are data, only the values are expressions.
    Record(Vec<(&'a str, Expr<'a>)>),
    /// An extension call or method, `{"name": [args]}` (`ip("...")`, `x.isInRange(y)`, `decimal("...")`); every
    /// argument is a child (the name is not kept: no analysis tells calls apart).
    Call(Vec<Expr<'a>>),
}

const UNARY: [&str; 3] = ["!", "neg", "isEmpty"];
const BINARY: [&str; 17] = [
    "==",
    "!=",
    "in",
    "<",
    "<=",
    ">",
    ">=",
    "&&",
    "||",
    "+",
    "-",
    "*",
    "contains",
    "containsAll",
    "containsAny",
    "getTag",
    "hasTag",
];

fn field<'a>(m: &'a Map<String, Value>, k: &str) -> Result<&'a Value, String> {
    m.get(k).ok_or_else(|| format!("missing `{k}`"))
}

fn object(v: &Value) -> Result<&Map<String, Value>, String> {
    v.as_object().ok_or_else(|| format!("not an object: {v}"))
}

fn sub<'a>(m: &'a Map<String, Value>, k: &str) -> Result<Box<Expr<'a>>, String> {
    Ok(Box::new(parse(field(m, k)?)?))
}

/// Parses one expression. An object that is not exactly one known node, or a node missing a part, is an error.
pub(crate) fn parse(e: &Value) -> Result<Expr<'_>, String> {
    let o = object(e)?;
    let (k, v) = match (o.len(), o.iter().next()) {
        (1, Some(kv)) => kv,
        _ => return Err(format!("an expression has exactly one node: {e}")),
    };
    let k = k.as_str();
    Ok(match k {
        "Value" => Expr::Lit(v),
        "Var" => Expr::Var(
            v.as_str()
                .filter(|s| matches!(*s, "principal" | "action" | "resource" | "context"))
                .ok_or_else(|| format!("unknown variable {v}"))?,
        ),
        // A template slot or a partial-evaluation unknown has no business in a stored policy's condition: refused,
        // so every condition this module accepts is fully known (fail closed, literally).
        "Slot" | "Unknown" => return Err(format!("`{k}` is not allowed in a policy condition")),
        _ if UNARY.contains(&k) => Expr::Unary(sub(object(v)?, "arg")?),
        _ if BINARY.contains(&k) => {
            let m = object(v)?;
            Expr::Binary(k, sub(m, "left")?, sub(m, "right")?)
        }
        "." | "has" => {
            let m = object(v)?;
            let attr = field(m, "attr")?
                .as_str()
                .ok_or_else(|| format!("`{k}` attribute is not a name"))?;
            if k == "." {
                Expr::Attr(sub(m, "left")?, attr)
            } else {
                Expr::Has(sub(m, "left")?, attr)
            }
        }
        "is" => {
            let m = object(v)?;
            field(m, "entity_type")?;
            let within = m.get("in").map(parse).transpose()?.map(Box::new);
            Expr::Is(sub(m, "left")?, within)
        }
        "like" => Expr::Like(sub(object(v)?, "left")?),
        "if-then-else" => {
            let m = object(v)?;
            Expr::If(sub(m, "if")?, sub(m, "then")?, sub(m, "else")?)
        }
        "Set" => Expr::Set(
            v.as_array()
                .ok_or("`Set` is not a list")?
                .iter()
                .map(parse)
                .collect::<Result<_, _>>()?,
        ),
        "Record" => Expr::Record(
            object(v)?
                .iter()
                .map(|(name, x)| parse(x).map(|x| (name.as_str(), x)))
                .collect::<Result<_, _>>()?,
        ),
        // An extension function or method: its arguments are a list. Any other object is not an expression.
        _ => match v.as_array() {
            Some(args) => Expr::Call(args.iter().map(parse).collect::<Result<_, _>>()?),
            None => return Err(format!("unknown expression `{k}`")),
        },
    })
}

impl<'a> Expr<'a> {
    /// The node's sub-expressions, in order. A record contributes its field values, never its field names.
    pub(crate) fn children(&self) -> Vec<&Expr<'a>> {
        match self {
            Expr::Lit(_) | Expr::Var(_) => vec![],
            Expr::Unary(a) | Expr::Attr(a, _) | Expr::Has(a, _) | Expr::Like(a) => vec![a],
            Expr::Binary(_, l, r) => vec![l, r],
            Expr::Is(l, within) => std::iter::once(&**l).chain(within.as_deref()).collect(),
            Expr::If(c, t, f) => vec![c, t, f],
            Expr::Set(items) | Expr::Call(items) => items.iter().collect(),
            Expr::Record(fields) => fields.iter().map(|(_, x)| x).collect(),
        }
    }

    pub(crate) fn is_var(&self, name: &str) -> bool {
        matches!(self, Expr::Var(v) if *v == name)
    }

    pub(crate) fn is_principal(&self) -> bool {
        self.is_var("principal")
    }

    /// `resource.a`: the attribute name.
    pub(crate) fn resource_attr(&self) -> Option<&'a str> {
        match self {
            Expr::Attr(l, a) if l.is_var("resource") => Some(a),
            _ => None,
        }
    }

    /// Whether any node of the tree satisfies `f`.
    pub(crate) fn any(&self, f: &impl Fn(&Expr<'a>) -> bool) -> bool {
        f(self) || self.children().into_iter().any(|c| c.any(f))
    }
}

/// A policy's parsed conditions: `(is a when clause, body)` for each `when` and `unless`.
pub(crate) type Conditions<'a> = Vec<(bool, Expr<'a>)>;

/// The parsed conditions of a policy (Cedar JSON).
pub(crate) fn conditions(p: &Value) -> Result<Conditions<'_>, String> {
    p["conditions"]
        .as_array()
        .ok_or("conditions are not a list")?
        .iter()
        .map(|c| {
            let when = match c["kind"].as_str() {
                Some("when") => true,
                Some("unless") => false,
                other => return Err(format!("unknown condition kind {other:?}")),
            };
            Ok((when, parse(&c["body"])?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A record's field names are data: a field named like a node is a field, its value an expression.
    #[test]
    fn a_record_field_named_like_a_node_is_a_field() {
        let e = json!({"Record": {"&&": {"Var": "principal"}, "Var": {"Value": 1}}});
        match parse(&e).unwrap() {
            Expr::Record(fields) => {
                assert_eq!(fields.len(), 2);
                assert!(fields.iter().any(|(n, x)| *n == "&&" && x.is_principal()));
            }
            other => panic!("parsed as {other:?}"),
        }
    }

    /// Unknown or malformed shapes are errors (fail closed), never skipped.
    #[test]
    fn unknown_shapes_are_errors() {
        for bad in [
            json!({"Weird": {"left": {"Var": "principal"}}}),
            json!({"&&": {"left": {"Value": true}}}),
            json!({"Var": "nobody"}),
            json!({"Value": 1, "Var": "principal"}),
            json!({}),
            json!({".": {"left": {"Var": "principal"}}}),
            json!({"Set": {"Var": "principal"}}),
            json!({"Slot": "?principal"}),
            json!({"Unknown": {"name": "resource"}}),
            json!("principal"),
        ] {
            assert!(parse(&bad).is_err(), "accepted {bad}");
        }
    }
}
