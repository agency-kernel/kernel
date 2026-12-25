//! A residual in words' raw material (bo-roles-access, `crate::access_explain`): the condition a role's residual
//! still asks of a record, as clauses a console can word. The role is probed with stand-in ids for the caller, their
//! scope, units, children and pairs (`StandIns`), and each stand-in found in the residual is named back as what it
//! stands for; a shape not worded here keeps the kernel's own text (`Residual::to_text`). Read only: what grants is
//! still `residual`, this only describes it.
use kernel_api::TenantId;
use serde::Serialize;
use uuid::Uuid;

use super::{CmpOp, Cond, Operand, PrincipalInfo, Residual};

/// One condition on a record, in a shape a reader can word. `field` is the record's column.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Clause {
    /// The field is one of the org units the role manages (its scope), or below one.
    InScope { field: String },
    /// The field is one of the org units where the caller holds the role, or below one.
    InUnits { field: String },
    /// The field is one of the people the role gives the caller authority over (their children).
    Children { field: String },
    /// The field is the other party of one of the caller's live pairs in this role.
    Paired { field: String },
    /// The field is one of the groups the caller's membership of the role names.
    Groups { field: String },
    /// The field is one of the areas it names.
    Areas { field: String },
    /// The caller is one of the people other rows put on the record (its participants).
    TakesPart,
    /// The field is the caller.
    IsSelf { field: String },
    /// The field is not the caller.
    NotSelf { field: String },
    /// The field compares with a fixed value (`eq`, `ne`, `lt`, `le`, `gt`, `ge`), or is a list that has it or not
    /// (`holds`, `lacks`).
    Compare {
        field: String,
        op: &'static str,
        value: serde_json::Value,
    },
    /// The field compares with the time of the request (a date or time field against "now").
    CompareNow { field: String, op: &'static str },
    /// The field has a value.
    IsSet { field: String },
    /// The field has no value.
    IsUnset { field: String },
    /// A shape this module does not word: the condition as the kernel writes it, stand-ins named in braces.
    Other { text: String },
}

/// The stand-ins one probe uses.
pub struct StandIns {
    /// The request time the residual was computed at (a policy's `context.now`).
    now: i64,
    actor: Uuid,
    scope: Uuid,
    units: Uuid,
    children: Uuid,
    paired: Uuid,
    groups: Uuid,
    areas: Uuid,
}

impl StandIns {
    pub fn new(now: i64) -> Self {
        Self {
            now,
            actor: Uuid::new_v4(),
            scope: Uuid::new_v4(),
            units: Uuid::new_v4(),
            children: Uuid::new_v4(),
            paired: Uuid::new_v4(),
            groups: Uuid::new_v4(),
            areas: Uuid::new_v4(),
        }
    }

    pub fn principal(&self, role: &str) -> PrincipalInfo {
        let mut p = PrincipalInfo::single(role, vec![self.scope], vec![self.children]);
        p.units.insert(role.to_string(), vec![self.units]);
        p.paired.insert(role.to_string(), vec![self.paired]);
        p.groups.insert(role.to_string(), vec![self.groups]);
        p.areas
            .insert(role.to_string(), vec![self.areas.to_string()]);
        p
    }

    /// The condition's own text with each stand-in named.
    fn other(&self, c: &Cond) -> Clause {
        let mut text = Residual::Conditional(c.clone()).to_text();
        for (id, name) in [
            (self.actor, "{self}"),
            (self.scope, "{scope}"),
            (self.units, "{units}"),
            (self.children, "{children}"),
            (self.paired, "{paired}"),
            (self.groups, "{groups}"),
            (self.areas, "{areas}"),
        ] {
            text = text.replace(&id.to_string(), name);
        }
        let text = text.replace(&self.now.to_string(), "{now}");
        Clause::Other { text }
    }
}

fn op_name(o: CmpOp) -> &'static str {
    match o {
        CmpOp::Eq => "eq",
        CmpOp::Ne => "ne",
        CmpOp::Lt => "lt",
        CmpOp::Le => "le",
        CmpOp::Gt => "gt",
        CmpOp::Ge => "ge",
    }
}

/// The comparison that holds exactly when `o` does not.
fn negate(o: &str) -> &'static str {
    match o {
        "eq" => "ne",
        "ne" => "eq",
        "lt" => "ge",
        "ge" => "lt",
        "gt" => "le",
        "holds" => "lacks",
        "lacks" => "holds",
        _ => "gt",
    }
}

/// `a op b` read as `b op' a`.
fn flip(o: CmpOp) -> CmpOp {
    match o {
        CmpOp::Lt => CmpOp::Gt,
        CmpOp::Le => CmpOp::Ge,
        CmpOp::Gt => CmpOp::Lt,
        CmpOp::Ge => CmpOp::Le,
        same => same,
    }
}

fn flatten_or(c: &Cond, out: &mut Vec<Cond>) {
    match c {
        Cond::Or(a, b) => {
            flatten_or(a, out);
            flatten_or(b, out);
        }
        other => out.push(other.clone()),
    }
}

/// The clauses of one alternative (a conjunction), `None` for a clause the tenant always meets.
fn clauses(c: &Cond, tenant: TenantId, p: &StandIns, out: &mut Vec<Clause>) {
    match c {
        Cond::Applies(x) => clauses(x, tenant, p, out),
        Cond::And(a, b) => {
            clauses(a, tenant, p, out);
            clauses(b, tenant, p, out);
        }
        other => {
            if let Some(cl) = clause(other, tenant, p) {
                out.push(cl);
            }
        }
    }
}

fn clause(c: &Cond, tenant: TenantId, p: &StandIns) -> Option<Clause> {
    let field = |a: &crate::catalog::Attr| a.column.to_string();
    let one = |ids: &[String], id: Uuid| ids.len() == 1 && ids[0] == id.to_string();
    match c {
        Cond::Cmp { op, l, r } => {
            let (attr, op, other) = match (l, r) {
                (Operand::Attr(a), o) => (a, *op, o),
                (o, Operand::Attr(a)) => (a, flip(*op), o),
                _ => return Some(p.other(c)),
            };
            match (op, other) {
                // Every row a tenant-bound query reads is the tenant's own: nothing to say.
                (CmpOp::Eq, Operand::Ent(t, id))
                    if t == "Tenant" && *id == tenant.0.to_string() =>
                {
                    None
                }
                (CmpOp::Eq, Operand::Ent(t, id)) if t == "User" && *id == p.actor.to_string() => {
                    Some(Clause::IsSelf { field: field(attr) })
                }
                (CmpOp::Ne, Operand::Ent(t, id)) if t == "User" && *id == p.actor.to_string() => {
                    Some(Clause::NotSelf { field: field(attr) })
                }
                (op, Operand::Str(s)) => Some(Clause::Compare {
                    field: field(attr),
                    op: op_name(op),
                    value: serde_json::Value::String(s.clone()),
                }),
                (op, Operand::Long(n)) if *n == p.now => Some(Clause::CompareNow {
                    field: field(attr),
                    op: op_name(op),
                }),
                (op, Operand::Long(n)) => Some(Clause::Compare {
                    field: field(attr),
                    op: op_name(op),
                    value: serde_json::Value::from(*n),
                }),
                _ => Some(p.other(c)),
            }
        }
        Cond::InTree { attr, ids, .. } if one(ids, p.scope) => {
            Some(Clause::InScope { field: field(attr) })
        }
        Cond::InTree { attr, ids, .. } if one(ids, p.units) => {
            Some(Clause::InUnits { field: field(attr) })
        }
        // The record's own people, or the one person a field of it names.
        Cond::InTree { attr, ids, .. } if one(ids, p.actor) => Some(if attr.column == "id" {
            Clause::TakesPart
        } else {
            Clause::IsSelf { field: field(attr) }
        }),
        Cond::AnyOf { attr, ids } if one(ids, p.children) => {
            Some(Clause::Children { field: field(attr) })
        }
        Cond::AnyOf { attr, ids } if one(ids, p.paired) => {
            Some(Clause::Paired { field: field(attr) })
        }
        Cond::AnyOf { attr, ids } if one(ids, p.groups) => {
            Some(Clause::Groups { field: field(attr) })
        }
        Cond::AnyOf { attr, ids } if one(ids, p.areas) => {
            Some(Clause::Areas { field: field(attr) })
        }
        Cond::AnyOf { attr, ids } if one(ids, p.actor) => {
            Some(Clause::IsSelf { field: field(attr) })
        }
        Cond::AnyOf { attr, ids } if one(ids, p.units) => {
            Some(Clause::InUnits { field: field(attr) })
        }
        Cond::AnyOf { attr, ids } if one(ids, p.scope) => {
            Some(Clause::InScope { field: field(attr) })
        }
        Cond::Holds { attr, value } => Some(Clause::Compare {
            field: field(attr),
            op: "holds",
            value: serde_json::Value::String(value.clone()),
        }),
        Cond::Empty(a) => Some(Clause::IsUnset { field: field(a) }),
        // `!(a op b)` (a forbid's exception, a `!=` written as a negation): the opposite clause where there is one.
        Cond::Not(x) => match clause(x, tenant, p) {
            Some(Clause::Compare { field, op, value }) => Some(Clause::Compare {
                field,
                op: negate(op),
                value,
            }),
            Some(Clause::CompareNow { field, op }) => Some(Clause::CompareNow {
                field,
                op: negate(op),
            }),
            Some(Clause::IsSelf { field }) => Some(Clause::NotSelf { field }),
            Some(Clause::NotSelf { field }) => Some(Clause::IsSelf { field }),
            Some(Clause::IsSet { field }) => Some(Clause::IsUnset { field }),
            Some(Clause::IsUnset { field }) => Some(Clause::IsSet { field }),
            _ => Some(p.other(c)),
        },
        Cond::Has(a) => Some(Clause::IsSet { field: field(a) }),
        other => Some(p.other(other)),
    }
}

fn field_of(c: &Clause) -> Option<String> {
    match c {
        Clause::InScope { field }
        | Clause::InUnits { field }
        | Clause::Children { field }
        | Clause::Paired { field }
        | Clause::Groups { field }
        | Clause::Areas { field }
        | Clause::IsSelf { field }
        | Clause::NotSelf { field }
        | Clause::Compare { field, .. }
        | Clause::CompareNow { field, .. }
        | Clause::IsSet { field }
        | Clause::IsUnset { field } => Some(field.clone()),
        Clause::TakesPart | Clause::Other { .. } => None,
    }
}

/// Alternatives of a disjunction, each as its clauses.
fn alternatives(c: &Cond, tenant: TenantId, p: &StandIns) -> Vec<Vec<Clause>> {
    let mut parts = Vec::new();
    flatten_or(c, &mut parts);
    let mut alts = parts
        .iter()
        .map(|a| {
            let mut out = Vec::new();
            clauses(a, tenant, p, &mut out);
            // "Is set" adds nothing beside another clause on the same field (an optional attribute is read only
            // when present: the kernel's translation asks both).
            let named: Vec<String> = out
                .iter()
                .filter(|c| !matches!(c, Clause::IsSet { .. }))
                .filter_map(field_of)
                .collect();
            out.retain(|c| !matches!(c, Clause::IsSet { field } if named.contains(field)));
            out.dedup();
            out
        })
        .collect::<Vec<_>>();
    // The engine does not keep its policies in one order: sort, so the same set always reads the same.
    alts.sort_by_cached_key(|a| format!("{a:?}"));
    alts.dedup();
    alts
}

/// A residual's decision and clauses: `always`, `never`, or `when` (the records `when` describes, less `unless`).
#[derive(Debug, Clone, PartialEq)]
pub struct Explained {
    pub decision: &'static str,
    /// Alternatives: a record qualifies when every clause of one of them holds. An empty alternative always holds.
    pub when: Vec<Vec<Clause>>,
    /// Alternatives that take a record out again (forbid rules).
    pub unless: Vec<Vec<Clause>>,
}

impl StandIns {
    pub fn actor(&self) -> Uuid {
        self.actor
    }

    /// A residual as `when` and `unless` (`residual` builds `permits AND NOT forbids`; each policy is an
    /// `Applies`).
    pub fn explain(&self, r: &Residual, tenant: TenantId) -> Explained {
        let p = self;
        let (decision, when, unless) = match r {
            Residual::Always => ("always", Vec::new(), Vec::new()),
            Residual::Never => ("never", Vec::new(), Vec::new()),
            Residual::Conditional(c) => {
                let (permits, forbids) = match c {
                    Cond::And(a, b) => match b.as_ref() {
                        Cond::Not(f) => (Some(a.as_ref()), Some(f.as_ref())),
                        _ => (Some(c), None),
                    },
                    Cond::Not(f) => (None, Some(f.as_ref())),
                    other => (Some(other), None),
                };
                let when = match permits {
                    Some(c) => alternatives(c, tenant, p),
                    // Every record, less what the forbid rules take out.
                    None => vec![Vec::new()],
                };
                let unless = forbids
                    .map(|f| alternatives(f, tenant, p))
                    .unwrap_or_default();
                // An alternative with no clause left holds on every record of the tenant: the others add nothing.
                let when = if when.iter().any(Vec::is_empty) {
                    vec![Vec::new()]
                } else {
                    when
                };
                if unless.is_empty() && when == [Vec::<Clause>::new()] {
                    ("always", Vec::new(), Vec::new())
                } else {
                    ("when", when, unless)
                }
            }
        };
        Explained {
            decision,
            when,
            unless,
        }
    }
}
