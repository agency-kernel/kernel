//! Condition tree to readable text: what a residual still asks of a row, for explanations, logs and reviews. It
//! names the policy entity's columns and shows values as Cedar writes them (`OrgUnit::"…"`). Text only: the SQL
//! comes from `render`, never from this.
use super::translate::{CmpOp, Cond, Operand, Residual};

fn op(o: CmpOp) -> &'static str {
    match o {
        CmpOp::Eq => "==",
        CmpOp::Ne => "!=",
        CmpOp::Lt => "<",
        CmpOp::Le => "<=",
        CmpOp::Gt => ">",
        CmpOp::Ge => ">=",
    }
}

fn quoted(s: &str) -> String {
    format!("\"{}\"", s.escape_default())
}

fn operand(o: &Operand) -> String {
    match o {
        Operand::Attr(a) => a.column.to_string(),
        Operand::Long(n) => n.to_string(),
        Operand::Str(s) => quoted(s),
        Operand::Ent(t, id) => format!("{t}::{}", quoted(id)),
        Operand::Arith(c, l, r) => format!("({} {c} {})", operand(l), operand(r)),
    }
}

fn list(ty: Option<&str>, ids: &[String]) -> String {
    let items: Vec<String> = ids
        .iter()
        .map(|i| match ty {
            Some(t) => format!("{t}::{}", quoted(i)),
            None => quoted(i),
        })
        .collect();
    format!("[{}]", items.join(", "))
}

fn text(c: &Cond) -> String {
    match c {
        Cond::And(a, b) => format!("({} && {})", text(a), text(b)),
        Cond::Or(a, b) => format!("({} || {})", text(a), text(b)),
        Cond::Not(a) => format!("!{}", text(a)),
        Cond::Cmp { op: o, l, r } => format!("{} {} {}", operand(l), op(*o), operand(r)),
        Cond::Has(a) => format!("has {}", a.column),
        Cond::InTree { attr, closure, ids } => format!(
            "{} in {} (through {})",
            attr.column,
            list(closure.above_type, ids),
            closure.table
        ),
        Cond::AnyOf { attr, ids } => {
            format!("{}.contains({})", list(attr.ent_type, ids), attr.column)
        }
        Cond::Holds { attr, value } => format!("{}.contains({})", attr.column, quoted(value)),
        Cond::Empty(a) => format!("{}.isEmpty()", a.column),
        Cond::If(x, y, z) => format!("(if {} then {} else {})", text(x), text(y), text(z)),
        Cond::Fixed { value, attr } => format!("{value} (if {} is set)", attr.column),
        // A policy applies only when its condition holds without an error (an absent optional attribute).
        Cond::Applies(x) => format!("[{}]", text(x)),
        Cond::Parent {
            column,
            table,
            inner,
            ..
        } => format!("{column} in {table} where ({})", text(inner)),
        Cond::Option {
            column,
            value,
            unset,
        } => format!(
            "{column} has {}{}",
            quoted(value),
            if *unset { " or is empty" } else { "" }
        ),
        Cond::Unset { column } => format!("{column} is not set"),
    }
}

impl Residual {
    /// What this residual asks of a row, as one line: `always`, `never`, or the condition. Each policy that is
    /// left is in brackets (it applies only when its condition holds without an error).
    pub fn to_text(&self) -> String {
        match self {
            Residual::Always => "always".to_string(),
            Residual::Never => "never".to_string(),
            Residual::Conditional(c) => text(c),
        }
    }
}

impl Residual {
    /// Does this residual hold on every row of `tenant` (`Always`, or a grant that names the tenant only, alone or
    /// in a disjunction)? Any other condition is not decided here: false (fail closed). Used where an answer must
    /// not depend on rows the caller's grant might not cover (ADR 004 field masks: unique indexes).
    pub fn covers_tenant(&self, tenant: &str) -> bool {
        fn every_row(c: &Cond, tenant: &str) -> bool {
            let is_tenant =
                |o: &Operand| matches!(o, Operand::Ent(ty, id) if ty == "Tenant" && id == tenant);
            let is_col = |o: &Operand| matches!(o, Operand::Attr(a) if a.column == "tenant_id");
            match c {
                Cond::Applies(x) => every_row(x, tenant),
                Cond::Or(a, b) => every_row(a, tenant) || every_row(b, tenant),
                Cond::And(a, b) => every_row(a, tenant) && every_row(b, tenant),
                Cond::Cmp {
                    op: CmpOp::Eq,
                    l,
                    r,
                } => (is_col(l) && is_tenant(r)) || (is_tenant(l) && is_col(r)),
                _ => false,
            }
        }
        match self {
            Residual::Always => true,
            Residual::Never => false,
            Residual::Conditional(c) => every_row(c, tenant),
        }
    }
}
