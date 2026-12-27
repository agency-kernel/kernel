//! Condition tree to an SQL boolean expression with bound parameters: the one renderer. The kernel's own query
//! builders render through their `Binder`; other callers (a metric's population, a report) go through the public
//! `Residual::to_sql` with an `SqlTarget` that says which column each attribute reads. Both run the same `ev`.
//!
//! Three-valued by construction: a missing attribute is an evaluation error in Cedar, which makes the whole policy
//! not apply (no grant from a permit, no denial from a forbid). Each condition is rendered with an explicit error
//! predicate (see `ev`), so a NULL is never negated into a grant.
use uuid::Uuid;

use super::translate::{CmpOp, Cond, Operand, Residual};
use crate::KernelError;
use crate::catalog::{Attr, AttrKind};
use crate::db::Param;
use crate::query::Binder;

fn shape(msg: impl Into<String>) -> KernelError {
    KernelError::AccessShape(msg.into())
}

/// Where a rendered condition lands: how an attribute and a closure table are written, which placeholder carries
/// the bound tenant, and how values are bound.
trait Sink {
    fn bind(&mut self, p: Param) -> Result<String, KernelError>;
    fn tenant(&self) -> &str;
    /// The SQL expression an attribute reads, and whether it can be NULL there.
    fn column(&self, a: &Attr) -> Result<(String, bool), KernelError>;
    fn closure(&self, table: &'static str) -> Result<String, KernelError>;
    /// Another table read beside the policy entity's (`Cond::Parent`): the kernel's own queries only.
    fn beside(&self) -> Result<(), KernelError> {
        Err(shape(
            "a condition on another record, outside the kernel's queries",
        ))
    }
}

/// The kernel's own builders: the attribute's column on the policy entity's table, the closure table as named.
impl Sink for Binder {
    fn bind(&mut self, p: Param) -> Result<String, KernelError> {
        Ok(Binder::bind(self, p))
    }
    fn tenant(&self) -> &str {
        Binder::TENANT
    }
    fn column(&self, a: &Attr) -> Result<(String, bool), KernelError> {
        Ok((a.column.to_string(), a.nullable))
    }
    fn closure(&self, table: &'static str) -> Result<String, KernelError> {
        Ok(table.to_string())
    }
    fn beside(&self) -> Result<(), KernelError> {
        Ok(())
    }
}

fn uuid_of(s: &str) -> Result<Uuid, KernelError> {
    // Entity ids are uuids. Anything else cannot be a row's value: fail closed instead of guessing.
    Uuid::parse_str(s).map_err(|_| shape(format!("entity id is not a uuid: {s}")))
}

fn column(a: &Attr, out: &dyn Sink) -> Result<String, KernelError> {
    let (c, _) = out.column(a)?;
    Ok(match a.kind {
        AttrKind::EpochSeconds => format!("floor(extract(epoch FROM {c}))::bigint"),
        _ => c,
    })
}

/// A literal compared with an attribute takes the attribute's type.
fn literal(o: &Operand, peer: Option<AttrKind>, b: &mut dyn Sink) -> Result<String, KernelError> {
    Ok(match (o, peer) {
        (Operand::Ent(_, s), Some(AttrKind::EntityUuid)) => {
            format!("{}::uuid", b.bind(Param::Uuid(uuid_of(s)?))?)
        }
        (Operand::Str(s), Some(AttrKind::String)) => {
            format!("{}::text", b.bind(Param::Text(s.clone()))?)
        }
        (Operand::Long(n), Some(AttrKind::Long | AttrKind::EpochSeconds) | None) => {
            format!("{}::bigint", b.bind(Param::Int8(*n))?)
        }
        (o, k) => return Err(shape(format!("cannot compare {o:?} with {k:?}"))),
    })
}

fn scalar(o: &Operand, peer: Option<AttrKind>, b: &mut dyn Sink) -> Result<String, KernelError> {
    match o {
        Operand::Attr(a) => column(a, b),
        Operand::Arith(op, l, r) => {
            for side in [l, r] {
                if let Operand::Attr(a) = side.as_ref()
                    && !matches!(a.kind, AttrKind::Long | AttrKind::EpochSeconds)
                {
                    return Err(shape(format!("arithmetic on {}", a.column)));
                }
            }
            Ok(format!(
                "({} {op} {})",
                scalar(l, None, b)?,
                scalar(r, None, b)?
            ))
        }
        lit => literal(lit, peer, b),
    }
}

fn kind_of(o: &Operand) -> Option<AttrKind> {
    match o {
        Operand::Attr(a) => Some(a.kind),
        Operand::Arith(..) => Some(AttrKind::Long),
        _ => None,
    }
}

fn ids(v: &[String]) -> Result<Vec<Uuid>, KernelError> {
    v.iter().map(|s| uuid_of(s)).collect()
}

/// Atomic error check: reading a nullable attribute that is NULL is a Cedar evaluation error.
fn reads(o: &Operand, sink: &dyn Sink, out: &mut Vec<String>) -> Result<(), KernelError> {
    match o {
        Operand::Attr(a) => {
            if let Some(c) = nullable(a, sink)? {
                out.push(c);
            }
        }
        Operand::Arith(_, l, r) => {
            reads(l, sink, out)?;
            reads(r, sink, out)?;
        }
        _ => {}
    }
    Ok(())
}

/// The attribute's SQL expression when it can be NULL where it is read (an error in Cedar when absent).
fn nullable(a: &Attr, sink: &dyn Sink) -> Result<Option<String>, KernelError> {
    let (c, n) = sink.column(a)?;
    Ok(n.then_some(c))
}

fn is_null(a: &Attr, sink: &dyn Sink) -> Result<Option<String>, KernelError> {
    Ok(nullable(a, sink)?.map(|c| format!("({c} IS NULL)")))
}

fn null_check(cols: &[String]) -> Option<String> {
    if cols.is_empty() {
        return None;
    }
    let parts: Vec<String> = cols.iter().map(|c| format!("{c} IS NULL")).collect();
    Some(format!("({})", parts.join(" OR ")))
}

fn any(parts: Vec<Option<String>>) -> Option<String> {
    let p: Vec<String> = parts.into_iter().flatten().collect();
    match p.len() {
        0 => None,
        1 => p.into_iter().next(),
        _ => Some(format!("({})", p.join(" OR "))),
    }
}

/// Renders a condition as `(value, error)`, following Cedar's evaluation order: `&&` and `||` short-circuit left to
/// right, and an error anywhere in a policy's condition makes the policy not apply. `error` is `None` when the
/// condition cannot error (no nullable attribute is read); otherwise it is a never-NULL SQL boolean. `value` may
/// be NULL only when `error` is true. A `Cond::Applies` turns the pair into "evaluates to true without error", so
/// a NULL never reaches a `NOT` (the `unless { resource.x == v }` case grants nothing when x is NULL).
fn ev(c: &Cond, b: &mut dyn Sink) -> Result<(String, Option<String>), KernelError> {
    Ok(match c {
        Cond::And(x, y) => {
            let ((vx, ex), (vy, ey)) = (ev(x, b)?, ev(y, b)?);
            let e = any(vec![ex, ey.map(|e| format!("({vx} AND {e})"))]);
            (format!("({vx} AND {vy})"), e)
        }
        Cond::Or(x, y) => {
            let ((vx, ex), (vy, ey)) = (ev(x, b)?, ev(y, b)?);
            let e = any(vec![ex, ey.map(|e| format!("(NOT {vx} AND {e})"))]);
            (format!("({vx} OR {vy})"), e)
        }
        Cond::Not(x) => {
            let (v, e) = ev(x, b)?;
            (format!("(NOT {v})"), e)
        }
        Cond::Cmp { op, l, r } => {
            let sql_op = match op {
                CmpOp::Eq => "=",
                CmpOp::Ne => "<>",
                CmpOp::Lt => "<",
                CmpOp::Le => "<=",
                CmpOp::Gt => ">",
                CmpOp::Ge => ">=",
            };
            let (lk, rk) = (kind_of(l), kind_of(r));
            let ls = scalar(l, rk, b)?;
            let rs = scalar(r, lk, b)?;
            let mut cols = vec![];
            reads(l, b, &mut cols)?;
            reads(r, b, &mut cols)?;
            (format!("({ls} {sql_op} {rs})"), null_check(&cols))
        }
        Cond::Has(a) => (format!("({} IS NOT NULL)", b.column(a)?.0), None),
        Cond::Fixed { value, attr } => (
            if *value { "TRUE" } else { "FALSE" }.to_string(),
            is_null(attr, b)?,
        ),
        Cond::InTree {
            attr,
            closure,
            ids: set,
        } => {
            if attr.kind != AttrKind::EntityUuid {
                return Err(shape("`in` on a non-entity attribute"));
            }
            let arr = b.bind(Param::UuidArray(ids(set)?))?;
            let live = match &closure.ignored {
                Some((f, states)) => states
                    .iter()
                    .map(|s| Ok(format!(" AND {f} <> {}", b.bind(Param::Text(s.clone()))?)))
                    .collect::<Result<String, KernelError>>()?,
                None => String::new(),
            };
            // The closure table is a tenant table too: the sub-select carries the same bound tenant.
            (
                format!(
                    "({} IN (SELECT {} FROM {} WHERE tenant_id = {}{live} AND {} = ANY({arr}::uuid[])))",
                    b.column(attr)?.0,
                    closure.below,
                    b.closure(closure.table)?,
                    b.tenant(),
                    closure.above
                ),
                is_null(attr, b)?,
            )
        }
        Cond::AnyOf { attr, ids: set } if attr.kind == AttrKind::String => {
            let arr = b.bind(Param::TextArray(set.clone()))?;
            (
                format!("({} = ANY({arr}::text[]))", b.column(attr)?.0),
                is_null(attr, b)?,
            )
        }
        Cond::AnyOf { attr, ids: set } => {
            if attr.kind != AttrKind::EntityUuid {
                return Err(shape("contains on a non-entity attribute"));
            }
            let arr = b.bind(Param::UuidArray(ids(set)?))?;
            (
                format!("({} = ANY({arr}::uuid[]))", b.column(attr)?.0),
                is_null(attr, b)?,
            )
        }
        Cond::Holds { attr, value } => {
            if attr.kind != AttrKind::StringSet {
                return Err(shape("a value held by an attribute that is no list"));
            }
            let v = b.bind(Param::Text(value.clone()))?;
            (
                format!("({} @> to_jsonb({v}::text))", b.column(attr)?.0),
                is_null(attr, b)?,
            )
        }
        Cond::Empty(attr) => (
            format!("({} = '[]'::jsonb)", b.column(attr)?.0),
            is_null(attr, b)?,
        ),
        Cond::If(x, y, z) => {
            let ((vc, ec), (vt, et), (vf, ef)) = (ev(x, b)?, ev(y, b)?, ev(z, b)?);
            let e = any(vec![
                ec,
                et.map(|e| format!("({vc} AND {e})")),
                ef.map(|e| format!("(NOT {vc} AND {e})")),
            ]);
            (format!("(CASE WHEN {vc} THEN {vt} ELSE {vf} END)"), e)
        }
        Cond::Applies(x) => match ev(x, b)? {
            (v, None) => (v, None),
            (v, Some(e)) => (format!("(NOT {e} AND {v})"), None),
        },
        Cond::Parent {
            column,
            table,
            id,
            tenant,
            inner,
        } => {
            b.beside()?;
            let inner = top(inner, b)?;
            (
                format!(
                    "({column} IN (SELECT {id} FROM {table} WHERE {tenant} = {} AND {inner}))",
                    b.tenant()
                ),
                None,
            )
        }
        Cond::Option {
            column,
            value,
            unset,
        } => {
            b.beside()?;
            let v = b.bind(Param::Text(value.clone()))?;
            let none = if *unset {
                format!(" OR COALESCE({column}, '[]'::jsonb) = '[]'::jsonb")
            } else {
                String::new()
            };
            (
                format!("(COALESCE({column} @> to_jsonb({v}::text), false){none})"),
                None,
            )
        }
        Cond::Unset { column } => {
            b.beside()?;
            (format!("({column} IS NULL)"), None)
        }
    })
}

/// SQL for a residual: true exactly for the rows Cedar would allow. A condition that can still error (one not
/// wrapped in `Applies`) counts as false.
fn top(c: &Cond, b: &mut dyn Sink) -> Result<String, KernelError> {
    Ok(match ev(c, b)? {
        (v, None) => v,
        (v, Some(e)) => format!("(NOT {e} AND {v})"),
    })
}

/// The kernel's own builders.
pub(crate) fn render(c: &Cond, b: &mut Binder) -> Result<String, KernelError> {
    top(c, b)
}

/// A column an attribute is read from in the caller's query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlColumn {
    /// SQL expression, e.g. `b.site_id`. Written into the query as given: build it from validated identifiers.
    pub sql: String,
    /// The column can be NULL there. A NULL is then a Cedar evaluation error (the policy does not apply), never a
    /// grant. An attribute that is optional in Cedar is checked for NULL whatever this says.
    pub nullable: bool,
}

/// How a residual is written into a query the kernel does not build (a metric's population, a report): which
/// column each attribute reads, how each closure table is named, the placeholder of the bound tenant, and how many
/// parameters the query binds before the residual's.
pub struct SqlTarget<'a> {
    /// Placeholder of the query's bound tenant (`$1`, ..): every closure sub-select carries it. It must be one of
    /// the parameters bound before the residual's.
    pub tenant: &'a str,
    /// Parameters the query binds before the residual's: the residual's first placeholder is `$<this + 1>`.
    pub params_before: usize,
    /// The column an attribute of the policy entity reads in the caller's query. An error refuses the residual
    /// (fail closed): return one for an attribute the query has no column for.
    pub column: &'a dyn Fn(&Attr) -> Result<SqlColumn, KernelError>,
    /// The name a closure table has in the caller's query (as declared, or schema-qualified).
    pub closure: &'a dyn Fn(&'static str) -> Result<String, KernelError>,
}

impl SqlTarget<'_> {
    /// The policy entity's own table, as the kernel reads it: each attribute's column, unqualified.
    pub fn identity(tenant: &str, params_before: usize) -> SqlTarget<'_> {
        SqlTarget {
            tenant,
            params_before,
            column: &own_column,
            closure: &own_closure,
        }
    }
}

fn own_column(a: &Attr) -> Result<SqlColumn, KernelError> {
    Ok(SqlColumn {
        sql: a.column.to_string(),
        nullable: a.nullable,
    })
}

fn own_closure(t: &'static str) -> Result<String, KernelError> {
    Ok(t.to_string())
}

/// A value the rendered SQL binds, in placeholder order.
#[derive(Debug, Clone, PartialEq)]
pub enum SqlParam {
    Uuid(Uuid),
    Text(String),
    Int8(i64),
    UuidArray(Vec<Uuid>),
    TextArray(Vec<String>),
}

/// A residual rendered for an `SqlTarget`: a boolean SQL expression and the values of its placeholders, which
/// follow the target's `params_before`.
#[derive(Debug, Clone, PartialEq)]
pub struct ResidualSql {
    pub sql: String,
    pub params: Vec<SqlParam>,
}

struct Mapped<'t, 'a> {
    target: &'t SqlTarget<'a>,
    params: Vec<SqlParam>,
}

impl Sink for Mapped<'_, '_> {
    fn bind(&mut self, p: Param) -> Result<String, KernelError> {
        self.params.push(match p {
            Param::Uuid(u) => SqlParam::Uuid(u),
            Param::Text(s) => SqlParam::Text(s),
            Param::Int8(n) => SqlParam::Int8(n),
            Param::UuidArray(v) => SqlParam::UuidArray(v),
            Param::TextArray(v) => SqlParam::TextArray(v),
            other => return Err(shape(format!("residual binds {other:?}"))),
        });
        Ok(format!(
            "${}",
            self.target.params_before + self.params.len()
        ))
    }
    fn tenant(&self) -> &str {
        self.target.tenant
    }
    fn column(&self, a: &Attr) -> Result<(String, bool), KernelError> {
        let c = (self.target.column)(a)?;
        if c.sql.trim().is_empty() {
            return Err(shape(format!("no column for {}", a.column)));
        }
        // An attribute optional in Cedar keeps its error check whatever the target says: a NULL never becomes a
        // grant because a caller called its column non-null.
        Ok((c.sql, c.nullable || a.nullable))
    }
    fn closure(&self, table: &'static str) -> Result<String, KernelError> {
        (self.target.closure)(table)
    }
}

/// The tenant placeholder must name a parameter bound before the residual's: anything else (a literal, a
/// residual's own parameter, a missing one) would let a closure sub-select read another tenant's hierarchy.
fn tenant_ok(t: &SqlTarget) -> Result<(), KernelError> {
    let n = t
        .tenant
        .strip_prefix('$')
        .filter(|d| !d.starts_with('0') && d.bytes().all(|c| c.is_ascii_digit()))
        .and_then(|d| d.parse::<usize>().ok());
    match n {
        Some(n) if n >= 1 && n <= t.params_before => Ok(()),
        _ => Err(shape(format!(
            "tenant placeholder {:?} is not one of the {} parameters bound before the residual",
            t.tenant, t.params_before
        ))),
    }
}

impl Residual {
    /// SQL for this residual in a caller's query: true exactly for the rows Cedar allows. `Always` is `TRUE`,
    /// `Never` is `FALSE`; a shape the target cannot write (an attribute without a column) is an error, and an
    /// error must deny.
    pub fn to_sql(&self, target: &SqlTarget) -> Result<ResidualSql, KernelError> {
        tenant_ok(target)?;
        let mut m = Mapped {
            target,
            params: vec![],
        };
        let sql = match self {
            Residual::Always => "TRUE".to_string(),
            Residual::Never => "FALSE".to_string(),
            Residual::Conditional(c) => top(c, &mut m)?,
        };
        Ok(ResidualSql {
            sql,
            params: m.params,
        })
    }
}
