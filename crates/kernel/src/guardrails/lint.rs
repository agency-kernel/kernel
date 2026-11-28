//! SQL lint (ADR 003, "How it is enforced"):
//!
//! - **R1 tenant predicate:** every `SELECT` block, `UPDATE` and `DELETE` that reads a tenant table must have a
//!   top-level `AND` conjunct `[alias.]tenant_id = $1` in its own `WHERE`, for each tenant table it names; every
//!   `INSERT` into a tenant table must bind `tenant_id` to `$1` in `VALUES`. Join `ON` clauses do not count. Only
//!   `$1`: the transaction checks at run time that `$1` is its own tenant, so any other parameter could carry
//!   another tenant's id past the lint.
//! - **R2 `SET` without `LOCAL`:** session-level settings survive on pooled connections.
//! - **R3 `set_config(..., false)`:** same hazard; the third argument must be the literal `true`.
//! - **R4 unparseable or unhandled statements** touching tenant tables (MERGE, COPY, TRUNCATE) are refused.
//!
//! Function bodies in dollar quotes are scanned for R2 and R3 too.
use std::collections::BTreeSet;
use std::ops::ControlFlow;

use sqlparser::ast::{
    Expr, FromTable, Query, Select, SetExpr, Statement, TableFactor, TableObject, Visit, Visitor,
};
use sqlparser::dialect::PostgreSqlDialect;
use sqlparser::keywords::Keyword;
use sqlparser::parser::Parser;
use sqlparser::tokenizer::{Token, Tokenizer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rule {
    MissingTenantPredicate,
    SetWithoutLocal,
    SessionSetConfig,
    Unchecked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub rule: Rule,
    pub detail: String,
}

fn v(rule: Rule, detail: impl Into<String>) -> Violation {
    Violation {
        rule,
        detail: detail.into(),
    }
}

/// Lints DML (rules R1 to R4). `tenant_tables` are unqualified, lower-case table names.
pub fn lint(sql: &str, tenant_tables: &BTreeSet<String>) -> Vec<Violation> {
    let mut out = lint_tokens(sql);
    match Parser::parse_sql(&PostgreSqlDialect {}, sql) {
        Ok(stmts) => {
            for s in &stmts {
                check_statement(s, tenant_tables, &mut out);
            }
        }
        Err(e) => out.push(v(Rule::Unchecked, format!("cannot parse: {e}"))),
    }
    out
}

/// Token-level rules only (R2, R3). Used on migrations and other DDL scripts the parser does not need to understand.
pub fn lint_tokens(sql: &str) -> Vec<Violation> {
    let mut out = vec![];
    scan_tokens(sql, &mut out);
    out
}

fn significant(sql: &str) -> Result<Vec<Token>, String> {
    let toks = Tokenizer::new(&PostgreSqlDialect {}, sql)
        .tokenize()
        .map_err(|e| e.to_string())?;
    Ok(toks
        .into_iter()
        .filter(|t| !matches!(t, Token::Whitespace(_)))
        .collect())
}

fn word_is(t: &Token, kw: Keyword) -> bool {
    matches!(t, Token::Word(w) if w.keyword == kw)
}

fn scan_tokens(sql: &str, out: &mut Vec<Violation>) {
    let toks = match significant(sql) {
        Ok(t) => t,
        Err(e) => {
            out.push(v(Rule::Unchecked, format!("cannot tokenize: {e}")));
            return;
        }
    };
    // Words after which a new statement starts (plain SQL and PL/pgSQL bodies).
    let starts = ["BEGIN", "THEN", "ELSE", "LOOP"];
    for (i, t) in toks.iter().enumerate() {
        if let Token::DollarQuotedString(d) = t {
            scan_tokens(&d.value, out);
            continue;
        }
        let prev = if i == 0 { None } else { Some(&toks[i - 1]) };
        let at_start = match prev {
            None | Some(Token::SemiColon) => true,
            Some(Token::Word(w)) => starts.iter().any(|k| w.value.eq_ignore_ascii_case(k)),
            Some(_) => false,
        };
        if at_start
            && word_is(t, Keyword::SET)
            && !toks.get(i + 1).is_some_and(|n| word_is(n, Keyword::LOCAL))
        {
            out.push(v(
                Rule::SetWithoutLocal,
                "SET without LOCAL lasts for the session",
            ));
        }
        if matches!(t, Token::Word(w) if w.value.eq_ignore_ascii_case("set_config"))
            && matches!(toks.get(i + 1), Some(Token::LParen))
        {
            // Collect the third top-level argument.
            let (mut depth, mut arg, mut third) = (0usize, 0usize, vec![]);
            for t2 in &toks[i + 1..] {
                match t2 {
                    Token::LParen => {
                        depth += 1;
                        if depth == 1 {
                            continue;
                        }
                    }
                    Token::RParen => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    Token::Comma if depth == 1 => {
                        arg += 1;
                        continue;
                    }
                    _ => {}
                }
                if arg == 2 {
                    third.push(t2.clone());
                }
            }
            if !(third.len() == 1 && word_is(&third[0], Keyword::TRUE)) {
                out.push(v(
                    Rule::SessionSetConfig,
                    "set_config must be transaction-local: third argument `true`",
                ));
            }
        }
    }
}

fn table_name(n: &impl ToString) -> String {
    let s = n.to_string();
    s.rsplit('.')
        .next()
        .unwrap_or(&s)
        .trim_matches('"')
        .to_ascii_lowercase()
}

/// The tenant parameter: `$1`, the one `TenantTx::query` checks against the transaction's tenant.
fn is_tenant_param(e: &Expr) -> bool {
    e.to_string() == "$1"
}

/// Top-level `AND` conjuncts (through parentheses).
fn conjuncts<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
    match e {
        Expr::BinaryOp {
            left,
            op: sqlparser::ast::BinaryOperator::And,
            right,
        } => {
            conjuncts(left, out);
            conjuncts(right, out);
        }
        Expr::Nested(x) => conjuncts(x, out),
        other => out.push(other),
    }
}

/// Does `selection` bind `<qualifier>.tenant_id` (or bare `tenant_id` when `bare_ok`) to a parameter?
fn has_tenant_predicate(selection: Option<&Expr>, qualifier: &str, bare_ok: bool) -> bool {
    let Some(sel) = selection else { return false };
    let mut cs = vec![];
    conjuncts(sel, &mut cs);
    let col_ok = |e: &Expr| {
        let s = e.to_string().to_ascii_lowercase().replace('"', "");
        s == format!("{qualifier}.tenant_id") || (bare_ok && s == "tenant_id")
    };
    cs.iter().any(|c| match c {
        Expr::BinaryOp {
            left,
            op: sqlparser::ast::BinaryOperator::Eq,
            right,
        } => (col_ok(left) && is_tenant_param(right)) || (col_ok(right) && is_tenant_param(left)),
        _ => false,
    })
}

/// Tenant tables named directly in a FROM list, as (table, qualifier).
fn tenant_relations(
    from: &[sqlparser::ast::TableWithJoins],
    tenant: &BTreeSet<String>,
) -> Vec<(String, String)> {
    let mut v = vec![];
    for twj in from {
        for rel in std::iter::once(&twj.relation).chain(twj.joins.iter().map(|j| &j.relation)) {
            if let TableFactor::Table { name, alias, .. } = rel {
                let t = table_name(name);
                if tenant.contains(&t) {
                    let q = alias
                        .as_ref()
                        .map(|a| a.name.value.to_ascii_lowercase())
                        .unwrap_or_else(|| t.clone());
                    v.push((t, q));
                }
            }
        }
    }
    v
}

fn check_block(
    rels: Vec<(String, String)>,
    selection: Option<&Expr>,
    what: &str,
    out: &mut Vec<Violation>,
) {
    let bare_ok = rels.len() == 1;
    for (t, q) in &rels {
        if !has_tenant_predicate(selection, q, bare_ok) {
            out.push(v(
                Rule::MissingTenantPredicate,
                format!("{what} on {t} without `tenant_id = $1`"),
            ));
        }
    }
}

fn check_select(s: &Select, tenant: &BTreeSet<String>, out: &mut Vec<Violation>) {
    check_block(
        tenant_relations(&s.from, tenant),
        s.selection.as_ref(),
        "SELECT",
        out,
    );
}

fn check_set_expr(e: &SetExpr, tenant: &BTreeSet<String>, out: &mut Vec<Violation>) {
    match e {
        SetExpr::Select(s) => check_select(s, tenant, out),
        SetExpr::SetOperation { left, right, .. } => {
            check_set_expr(left, tenant, out);
            check_set_expr(right, tenant, out);
        }
        // Nested queries are visited on their own.
        _ => {}
    }
}

struct Checker<'a> {
    tenant: &'a BTreeSet<String>,
    out: &'a mut Vec<Violation>,
}

impl Visitor for Checker<'_> {
    type Break = ();

    fn pre_visit_query(&mut self, q: &Query) -> ControlFlow<()> {
        check_set_expr(&q.body, self.tenant, self.out);
        ControlFlow::Continue(())
    }

    fn pre_visit_statement(&mut self, s: &Statement) -> ControlFlow<()> {
        match s {
            Statement::Update(u) => {
                let rels = tenant_relations(std::slice::from_ref(&u.table), self.tenant);
                check_block(rels, u.selection.as_ref(), "UPDATE", self.out);
            }
            Statement::Delete(d) => {
                let from = match &d.from {
                    FromTable::WithFromKeyword(f) | FromTable::WithoutKeyword(f) => f,
                };
                check_block(
                    tenant_relations(from, self.tenant),
                    d.selection.as_ref(),
                    "DELETE",
                    self.out,
                );
            }
            Statement::Insert(i) => {
                let TableObject::TableName(name) = &i.table else {
                    self.out
                        .push(v(Rule::Unchecked, "INSERT into a table function"));
                    return ControlFlow::Continue(());
                };
                let t = table_name(name);
                if self.tenant.contains(&t) {
                    let idx = i.columns.iter().position(|c| table_name(c) == "tenant_id");
                    let rows = match i.source.as_deref().map(|q| q.body.as_ref()) {
                        Some(SetExpr::Values(vals)) => Some(&vals.rows),
                        _ => None,
                    };
                    let ok = match (idx, rows) {
                        (Some(k), Some(rows)) => {
                            rows.iter().all(|r| r.get(k).is_some_and(is_tenant_param))
                        }
                        _ => false,
                    };
                    if !ok {
                        self.out.push(v(
                            Rule::MissingTenantPredicate,
                            format!("INSERT into {t} must bind tenant_id to $1 in VALUES"),
                        ));
                    }
                }
            }
            Statement::Query(_) => {}
            other => {
                let head = other.to_string().to_ascii_uppercase();
                if ["MERGE", "COPY", "TRUNCATE"]
                    .iter()
                    .any(|k| head.starts_with(k))
                {
                    let mut touches = false;
                    let _ = sqlparser::ast::visit_relations(other, |r| {
                        touches |= self.tenant.contains(&table_name(r));
                        ControlFlow::<()>::Continue(())
                    });
                    if touches {
                        self.out.push(v(
                            Rule::Unchecked,
                            format!("unhandled statement on a tenant table: {head:.20}"),
                        ));
                    }
                }
            }
        }
        ControlFlow::Continue(())
    }
}

fn check_statement(s: &Statement, tenant: &BTreeSet<String>, out: &mut Vec<Violation>) {
    let _ = s.visit(&mut Checker { tenant, out });
}
