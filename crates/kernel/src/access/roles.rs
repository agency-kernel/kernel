//! What a policy set says about roles, read from the parsed policies (Cedar's JSON form; comments and strings say
//! nothing). Two questions:
//!
//! - **Whose attributes a policy reads** (`check_role_attrs`). A role entity carries the caller's scope, children and
//!   units *as that role* (`Role::"x".scope`, `Role::"x".children`, `Role::"x".units`: the org units of the
//!   caller's memberships in that role, built per request). A policy may read them only for
//!   the role its head binds (`principal in Role::"x"`): read under any other head, a role's scope or children would
//!   lend that role's reach to another role (`principal in Role::"coordinator"` with a guarded
//!   `principal in Role::"tutor" && resource.site in Role::"tutor".scope` gives coordinator powers over the tutor's
//!   scope). Such a set is refused when it is loaded or published, whatever probe would or would not reach it. A
//!   role literal may stand only in those two places (`principal in Role::"x"`, and the left of its own head's
//!   `.scope`, `.children` or `has`); anywhere else (inside a record, a set, an `if`, a comparison) it is refused,
//!   so no detour reads another role's attributes.
//! - **Which roles are not limited to a unit** (`unit_unlimited_roles`). A role whose permits reach records of an
//!   org-located entity type under a condition that does not tie a resource attribute to the caller (inside the
//!   role's scope, one of its children, or equal to the principal: `resource.provider == principal`) reaches records
//!   anywhere in the tenant. Reach (kernel `reach`) lets only a tenant-wide granter hand it out. The analysis is
//!   conservative: a condition it cannot show bounded counts as unbounded, and a permit whose head binds no role
//!   charges the roles its body tests (see the function), so a role is granted by fewer people, never by more.
use std::collections::{BTreeMap, BTreeSet};

use cedar_policy::PolicySet;
use serde_json::Value;

use super::expr::{self, Conditions, Expr};
use crate::KernelError;

const ROLE: &str = "Role";

/// The role a policy's head binds (`principal in Role::"x"`, also `principal is User in Role::"x"`), `None` for a
/// head that binds no role (`principal`, `principal == ...`, `principal is User`, `principal in` a non-role). A head
/// shape this module does not know (a template slot) is an error: fail closed.
pub(crate) fn head(p: &Value) -> Result<Option<&str>, String> {
    let pr = &p["principal"];
    let ent = match pr["op"].as_str() {
        Some("All") | Some("==") => return Ok(None),
        Some("in") => &pr["entity"],
        Some("is") => match pr.get("in") {
            None => return Ok(None),
            Some(within) => &within["entity"],
        },
        other => return Err(format!("unknown principal head {other:?}")),
    };
    if !ent.is_object() {
        return Err(format!("a principal head without an entity: {pr}"));
    }
    Ok((ent["type"].as_str() == Some(ROLE))
        .then(|| ent["id"].as_str())
        .flatten())
}

/// [`head`], with an unknown head as no role (for analyses that run after `check_role_attrs` refused it).
pub(crate) fn head_role(p: &Value) -> Option<&str> {
    head(p).ok().flatten()
}

/// The role a literal names (`Role::"x"`), if it is one.
fn role_literal<'a>(e: &Expr<'a>) -> Option<&'a str> {
    match e {
        Expr::Lit(v) if v["__entity"]["type"].as_str() == Some(ROLE) => {
            v["__entity"]["id"].as_str()
        }
        _ => None,
    }
}

/// Whether a literal value holds a role entity anywhere (`Role::"x"`, or one inside a record or set value).
fn holds_role(v: &Value) -> bool {
    match v {
        Value::Object(o) => {
            o.get("__entity")
                .is_some_and(|e| e["type"].as_str() == Some(ROLE))
                || o.values().any(holds_role)
        }
        Value::Array(a) => a.iter().any(holds_role),
        _ => false,
    }
}

/// The role literals of a `principal in` right side: one literal, or a set of them. `None` for anything else.
fn principal_in_roles<'a>(right: &Expr<'a>) -> Option<Vec<&'a str>> {
    match right {
        Expr::Set(items) => items.iter().map(role_literal).collect(),
        other => role_literal(other).map(|r| vec![r]),
    }
}

/// What a role entity carries, read only by that role's own policies.
const ROLE_ATTRS: [&str; 9] = [
    "scope", "children", "units", "paired", "groups", "areas", "reads", "hides", "rights",
];

/// A role test: `principal in X` or `principal is User in X`, with its `X`.
fn role_test<'b, 'a>(e: &'b Expr<'a>) -> Option<&'b Expr<'a>> {
    match e {
        Expr::Binary("in", l, r) if l.is_principal() => Some(r),
        Expr::Is(l, Some(r)) if l.is_principal() => Some(r),
        _ => None,
    }
}

/// The first place a policy body uses a role literal other than (a) `principal in Role::"x"` or
/// `principal is User in Role::"x"` (one literal or a set of them) or (b) the left side of `.scope`, `.children` or
/// `has` for the head's own role. Returns the role and what it was used for (`attr` for a read of another role's
/// attribute, else `None`).
fn misused_role<'a>(e: &Expr<'a>, head: Option<&str>) -> Option<(&'a str, Option<&'a str>)> {
    match e {
        Expr::Attr(l, attr) | Expr::Has(l, attr) => {
            if let Some(role) = role_literal(l) {
                let own = Some(role) == head && ROLE_ATTRS.contains(attr);
                return (!own).then_some((role, Some(attr)));
            }
        }
        Expr::Lit(v) => return holds_role(v).then(|| (role_literal(e).unwrap_or("?"), None)),
        _ => {
            if role_test(e).is_some_and(|r| principal_in_roles(r).is_some()) {
                return None;
            }
        }
    }
    e.children().into_iter().find_map(|c| misused_role(c, head))
}

fn policies_json(set: &PolicySet) -> Result<Vec<(String, Value)>, KernelError> {
    set.policies()
        .map(|p| {
            p.to_json()
                .map(|j| (p.id().to_string(), j))
                .map_err(|e| KernelError::Config(format!("cedar policy {}: {e}", p.id())))
        })
        .collect()
}

/// A policy's head and parsed conditions; an unknown shape refuses the set (fail closed).
fn parsed<'a>(id: &str, p: &'a Value) -> Result<(Option<&'a str>, Conditions<'a>), KernelError> {
    let bad = |e: String| KernelError::Config(format!("cedar policy {id}: {e}"));
    Ok((head(p).map_err(bad)?, expr::conditions(p).map_err(bad)?))
}

/// Refuses a set where a policy uses a role literal anywhere but `principal in Role::"x"` or a read of its own head
/// role's `scope` or `children` (see the module), or where a head or condition has a shape this module does not
/// know. A literal tucked into a record, a set or an `if` and read from there (`{r: Role::"tutor"}.r.scope`) is
/// refused like a direct read.
pub(crate) fn check_role_attrs(set: &PolicySet) -> Result<(), KernelError> {
    for (id, p) in policies_json(set)? {
        let (head, conditions) = parsed(&id, &p)?;
        match conditions.iter().find_map(|(_, b)| misused_role(b, head)) {
            None => {}
            Some((role, Some(attr))) => {
                return Err(KernelError::Config(format!(
                    "cedar policy {id} reads Role::\"{role}\".{attr} but its head is not `principal in Role::\"{role}\"`: \
                     a role's scope and children are read only by that role's own policies"
                )));
            }
            Some((role, None)) => {
                return Err(KernelError::Config(format!(
                    "cedar policy {id} uses Role::\"{role}\" outside `principal in` and its own head's scope or \
                     children: a role's scope and children are read only by that role's own policies"
                )));
            }
        }
    }
    Ok(())
}

/// Whether `e` (a boolean condition) only holds for records bound to the caller (as `role`, when the head binds
/// one): a resource attribute inside the role's scope, one of the role's children or units named by a resource
/// attribute, or a resource attribute equal to the principal. Unknown shapes count as unbounded.
///
/// `unplaced` is the one attribute that places every located record the permit can match in a unit, when there is
/// one: a record without it is in no unit, so `!(resource has <it>)` reaches none and is a bound.
fn bounded(e: &Expr, role: Option<&str>, unplaced: Option<&str>) -> bool {
    match e {
        Expr::Binary("&&", l, r) => bounded(l, role, unplaced) || bounded(r, role, unplaced),
        Expr::Binary("||", l, r) => bounded(l, role, unplaced) && bounded(r, role, unplaced),
        Expr::If(_, t, f) => bounded(t, role, unplaced) && bounded(f, role, unplaced),
        // A record in no unit (`!(resource has site)`). The one operand form over `has` can only be `!` (`neg` and
        // `isEmpty` of a bool do not validate).
        Expr::Unary(x) if matches!(&**x, Expr::Has(l, a) if l.is_var("resource") && Some(*a) == unplaced) => {
            true
        }
        _ => bound_leaf(e, role),
    }
}

/// Whether `e` is one of the leaf conditions that bind a record to the caller (as `role`): a resource attribute
/// inside the role's own scope, one of the role's own children or units (exactly: `units.contains`, never `in`)
/// named by a resource attribute, or a resource attribute that is the principal or holds them. Also used by the field-mask policy check (`access::internal`): an internal
/// attribute read only in these forms tells the caller nothing but whether the record is theirs.
pub(crate) fn bound_leaf(e: &Expr, role: Option<&str>) -> bool {
    let own = |x: &Expr, attr: &str| {
        role.is_some() && matches!(x, Expr::Attr(l, a) if *a == attr && role_literal(l) == role)
    };
    match e {
        // One of the record's people is the caller (an attribute declared `through`: `People`, whose members are users).
        Expr::Binary("in", l, r) if r.is_principal() => l.resource_attr().is_some(),
        // Inside the role's scope (what it manages, with the units below it).
        Expr::Binary("in", l, r) => l.resource_attr().is_some() && own(r, "scope"),
        // One of the role's children, or one of its units (where the caller holds it, that unit exactly), or a group or
        // an area one of its memberships names (`reach` holds what is granted inside the granter's own).
        Expr::Binary("contains", l, r) => {
            ["children", "units", "paired", "groups", "areas"]
                .into_iter()
                .any(|a| own(l, a))
                && r.resource_attr().is_some()
        }
        Expr::Binary("==", l, r) => {
            (l.is_principal() && r.resource_attr().is_some())
                || (r.is_principal() && l.resource_attr().is_some())
        }
        _ => false,
    }
}

/// What a body with no role in its head says about roles: the roles it requires positively
/// (`principal in Role::"x"` or `principal is User in Role::"x"`, reached from the top through `&&` and `||` only),
/// and whether it tests roles in any other way (negated, in an `unless` or an `if` condition, under another
/// operator, inside a record or set, or `principal in` something that is not a role literal), which could grant to
/// roles it does not name.
#[derive(Default)]
struct RoleTests<'a> {
    required: BTreeSet<&'a str>,
    other: bool,
}

fn role_tests<'a>(e: &Expr<'a>, positive: bool, out: &mut RoleTests<'a>) {
    if let Expr::Binary("&&" | "||", l, r) = e {
        role_tests(l, positive, out);
        role_tests(r, positive, out);
        return;
    }
    if let Some(within) = role_test(e) {
        match principal_in_roles(within) {
            Some(roles) if positive => out.required.extend(roles),
            _ => out.other = true,
        }
        return;
    }
    for c in e.children() {
        role_tests(c, false, out);
    }
}

/// Whether a policy tests roles anywhere: its head binds one, or its conditions hold a role literal or a role test
/// (`principal in` or `principal is User in` anything: a role literal or role data).
fn tests_a_role(head: Option<&str>, conditions: &[(bool, Expr)]) -> bool {
    head.is_some()
        || conditions.iter().any(|(_, b)| {
            b.any(&|n| role_test(n).is_some() || matches!(n, Expr::Lit(v) if holds_role(v)))
        })
}

/// Whether a role-free condition reads anything about the caller beyond what every member has alike. The principal
/// may stand only where it says nothing but who the caller is: `principal.tenant` (and `principal has tenant`), a
/// direct operand (or a direct item of a set operand) of `==`, `!=`, `contains`, `containsAll` or `containsAny`
/// (`[principal] == [resource.owner]` is the same identity test as `principal == resource.owner`), the right side
/// of `in` (`resource.x in principal`), and `principal is User`. The
/// context may stand only as `context.now`. Anywhere else, however it is wrapped (a record, a set, an `if`, an
/// extension call, another operator) and read from there, it reads the caller. The walk goes by node kind
/// (`expr::Expr`), so a record field named like a node is a field. A role test (`principal in X`,
/// `principal is User in X`) is charged by `role_tests` before this guard is consulted; met here, its principal
/// counts as a read (fail closed). The baseline rule rests on the user entity holding only `tenant` and the context
/// only `now` (pinned by `the_principal_and_context_carry_only_tenant_and_now`).
fn reads_caller_beyond_baseline(e: &Expr) -> bool {
    let reads = |x: &Expr| reads_caller_beyond_baseline(x);
    let identity_operand = |x: &Expr| !x.is_principal() && reads(x);
    match e {
        Expr::Attr(l, a) | Expr::Has(l, a) => match &**l {
            Expr::Var("principal") => *a != "tenant",
            Expr::Var("context") => *a != "now",
            other => reads(other),
        },
        // A direct operand, or a direct item of a set operand: `principal == resource.owner`,
        // `[principal] == [resource.owner]`, `resource.members.contains(principal)`, `[principal].contains(x)`.
        Expr::Binary("==" | "!=" | "contains" | "containsAll" | "containsAny", l, r) => {
            [l, r].into_iter().any(|x| match &**x {
                Expr::Set(items) => items.iter().any(identity_operand),
                other => identity_operand(other),
            })
        }
        Expr::Binary("in", l, r) if r.is_principal() => reads(l),
        Expr::Is(l, None) if l.is_principal() => false,
        Expr::Var(v) => matches!(*v, "principal" | "context"),
        _ => e.children().into_iter().any(reads),
    }
}

/// The one attribute that places a record of each located type in `types` in a unit: every such type has it as its
/// only unit attribute (`units`, by entity type). None when a type has several (a record lacking one of them may
/// still be placed by another, review round 2), none, or a different one.
fn sole_unit_attr<'a>(
    types: &BTreeSet<&str>,
    located: &BTreeSet<&str>,
    units: &BTreeMap<&str, BTreeSet<&'a str>>,
) -> Option<&'a str> {
    let mut one = None;
    for t in types.iter().filter(|t| located.contains(*t)) {
        let attrs = units.get(t)?;
        let [a] = attrs.iter().collect::<Vec<_>>()[..] else {
            return None;
        };
        if one.is_some_and(|o| o != *a) {
            return None;
        }
        one = Some(*a);
    }
    one
}

/// The entity types a policy's resource head can match: `Some(types)` for `is T`, `None` for every type (`All`,
/// `in`, or a shape this module does not recognise).
fn resource_types(p: &Value) -> Option<BTreeSet<&str>> {
    match p["resource"]["op"].as_str() {
        Some("is") => p["resource"]["entity_type"]
            .as_str()
            .map(|t| BTreeSet::from([t])),
        _ => None,
    }
}

/// The roles whose permits reach records of a `located` entity type (one with an org-unit attribute) without a
/// bound to the role's scope, children or the principal (see the module). `ranked` are the roles anyone may hand
/// out (`access.role_order`); `units` the attributes that place a located record in a unit
/// ([`crate::catalog::AccessMap::unit_attrs`]): a permit only for a record without one reaches no unit. A head or
/// condition of unknown shape is an error (fail closed).
///
/// A permit whose head binds a role charges that role. A permit whose head binds none (`principal`, or
/// `principal is User`) charges the roles its body requires; if the body tests roles any other way, every ranked
/// role. A body that tests no role at all is a baseline every member holds, granter included, so it takes no
/// grantee beyond their granter and charges no role (charging every role would leave only tenant-wide granters
/// able to seat anyone, because of a policy such as "every member sees the agency's periods"). That holds only
/// while members hold it alike, so it charges every ranked role when
/// - a forbid that tests a role (head, `when` or `unless`) can apply to the same entity type (`is` that type,
///   `All`, or an unrecognised shape): `permit` for all, `forbid ... unless { principal in Role::"x" }` is in
///   effect a permit for `x` alone, everywhere; or
/// - the body reads the caller beyond `principal.tenant` and `context.now` (attributes members do not share).
pub(crate) fn unit_unlimited_roles(
    set: &PolicySet,
    located: &BTreeSet<&str>,
    units: &BTreeMap<&str, BTreeSet<&str>>,
    ranked: &[String],
) -> Result<BTreeSet<String>, KernelError> {
    let policies = policies_json(set)?;
    let parsed: Vec<(&Value, Option<&str>, Conditions)> = policies
        .iter()
        .map(|(id, p)| parsed(id, p).map(|(h, c)| (p, h, c)))
        .collect::<Result<_, _>>()?;
    // Where a role-testing forbid can apply: some types, or every type.
    let (mut role_forbid_types, mut role_forbid_everywhere) = (BTreeSet::new(), false);
    for (p, head, conditions) in &parsed {
        if p["effect"].as_str() == Some("permit") || !tests_a_role(*head, conditions) {
            continue;
        }
        match resource_types(p) {
            Some(types) => role_forbid_types.extend(types),
            None => role_forbid_everywhere = true,
        }
    }
    let mut out = BTreeSet::new();
    for (p, head, conditions) in &parsed {
        if p["effect"].as_str() != Some("permit") {
            continue;
        }
        let types = resource_types(p);
        let reaches_located = match &types {
            Some(t) => t.iter().any(|t| located.contains(t)),
            // `All`, `resource in X` and other heads: not known to be bounded.
            None => true,
        };
        if !reaches_located {
            continue;
        }
        let unplaced = types
            .as_ref()
            .and_then(|t| sole_unit_attr(t, located, units));
        let bounded_by_a_when = conditions
            .iter()
            .any(|(when, b)| *when && bounded(b, *head, unplaced));
        if bounded_by_a_when {
            continue;
        }
        if let Some(role) = head {
            out.insert(role.to_string());
            continue;
        }
        let mut tests = RoleTests::default();
        for (when, b) in conditions {
            role_tests(b, *when, &mut tests);
        }
        if tests.other {
            out.extend(ranked.iter().cloned());
        }
        out.extend(tests.required.iter().map(|r| r.to_string()));
        if tests.required.is_empty() && !tests.other {
            // A role-free body: a baseline only if members hold it alike.
            let narrowed_by_role = role_forbid_everywhere
                || match &types {
                    Some(t) => t.iter().any(|t| role_forbid_types.contains(t)),
                    None => !role_forbid_types.is_empty(),
                };
            let tells_members_apart = conditions
                .iter()
                .any(|(_, b)| reads_caller_beyond_baseline(b));
            if narrowed_by_role || tells_members_apart {
                out.extend(ranked.iter().cloned());
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;

    fn set(src: &str) -> PolicySet {
        PolicySet::from_str(src).unwrap()
    }

    #[test]
    fn a_role_attribute_is_read_only_under_its_own_head() {
        for ok in [
            r#"permit (principal in Role::"coordinator", action, resource) when { resource.site in Role::"coordinator".scope };"#,
            r#"permit (principal is User in Role::"parent", action, resource) when { Role::"parent".children.contains(resource.beneficiary) };"#,
            r#"permit (principal in Role::"tutor", action, resource) when { resource.provider == principal };"#,
        ] {
            check_role_attrs(&set(ok)).unwrap_or_else(|e| panic!("{ok}: {e}"));
        }
        for bad in [
            // The guarded read of another role's scope (one role at a time, no probe leaves it unknown).
            r#"permit (principal in Role::"coordinator", action, resource) when { resource.site in Role::"coordinator".scope || (principal in Role::"tutor" && resource.site in Role::"tutor".scope) };"#,
            // The shape of the role-scope mutations, in parentheses.
            r#"permit (principal in Role::"coordinator", action, resource) when { resource.tenant == principal.tenant && (resource.site in Role::"coordinator".scope || (principal in Role::"tutor" && resource.site in Role::"tutor".scope)) };"#,
            // Another role's scope, unguarded; another role's children; under an unconstrained head; in `unless`.
            r#"permit (principal in Role::"referent", action, resource) when { resource.site in Role::"coordinator".scope };"#,
            r#"permit (principal in Role::"tutor", action, resource) when { Role::"parent".children.contains(resource.beneficiary) };"#,
            r#"permit (principal, action, resource) when { resource.site in Role::"coordinator".scope };"#,
            r#"permit (principal in Role::"tutor", action, resource) unless { resource.site in Role::"manager".scope };"#,
            r#"permit (principal in Role::"tutor", action, resource) when { Role::"coordinator" has scope };"#,
            // A literal tucked into a record or an `if`, then read (review of rsp-3).
            r#"permit (principal in Role::"coordinator", action, resource) when { resource.site in {r: Role::"tutor"}.r.scope };"#,
            r#"permit (principal in Role::"coordinator", action, resource) when { resource.site in (if true then Role::"tutor" else Role::"tutor").scope };"#,
            // Even the head's own role, through a record; and a role literal compared or held in a set.
            r#"permit (principal in Role::"tutor", action, resource) when { resource.site in {r: Role::"tutor"}.r.scope };"#,
            r#"permit (principal in Role::"tutor", action, resource) when { resource.owner == Role::"tutor" };"#,
            r#"permit (principal in Role::"tutor", action, resource) when { [Role::"tutor"].contains(resource.owner) };"#,
        ] {
            let e = check_role_attrs(&set(bad)).expect_err(bad).to_string();
            assert!(e.contains("read only by that role's own policies"), "{e}");
        }
    }

    /// Both doors of a policy set refuse it: the engine built from a schema and policies (a pack's default set) and
    /// the engine for a tenant's published set. The pack's own set passes both.
    #[test]
    fn the_engine_refuses_a_set_reading_another_roles_attribute() {
        let schema = crate::schema::cedar_schema(&crate::catalog::Catalog::builtin());
        let pack = &manifest::tutoring().policies;
        let guarded = format!(
            "{pack}\npermit (principal in Role::\"coordinator\", action == Action::\"view\", resource is Classroom)\n\
             when {{ resource.tenant == principal.tenant && (resource.site in Role::\"coordinator\".scope || \
             (principal in Role::\"tutor\" && resource.site in Role::\"tutor\".scope)) }};"
        );
        let base = crate::access::AccessEngine::new(&schema, pack).unwrap();
        base.with_policies(pack).unwrap();
        let new = crate::access::AccessEngine::new(&schema, &guarded)
            .err()
            .map(|e| e.to_string());
        assert!(
            new.as_deref()
                .is_some_and(|e| e.contains("Role::\"tutor\".scope but its head")),
            "a pack set reading another role's scope refused: {new:?}"
        );
        let published = base.with_policies(&guarded).err().map(|e| e.to_string());
        assert!(
            published
                .as_deref()
                .is_some_and(|e| e.contains("Role::\"tutor\".scope but its head")),
            "a published set reading another role's scope refused: {published:?}"
        );
    }

    #[test]
    fn roles_reaching_records_anywhere_are_unit_unlimited() {
        let located = BTreeSet::from(["Occurrence"]);
        let src = r#"
            permit (principal in Role::"coordinator", action, resource is Occurrence)
              when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };
            permit (principal in Role::"coordinator", action, resource is Settings) when { resource.tenant == principal.tenant };
            permit (principal in Role::"tutor", action, resource is Occurrence) when { resource.provider == principal };
            permit (principal in Role::"parent", action, resource is Occurrence)
              when { Role::"parent".children.contains(resource.beneficiary) };
            permit (principal in Role::"remote", action, resource is Occurrence) when { resource.mode == "remote" };
            permit (principal in Role::"manager", action, resource is Occurrence) when { resource.tenant == principal.tenant };
            permit (principal in Role::"mixed", action, resource is Occurrence)
              when { resource.provider == principal || resource.mode == "remote" };
            permit (principal in Role::"reader", action, resource);
            permit (principal, action, resource is Occurrence);
            forbid (principal in Role::"banned", action, resource is Occurrence);
        "#;
        let got = unit_unlimited_roles(&set(src), &located, &BTreeMap::new(), &[]).unwrap();
        assert_eq!(
            got,
            ["manager", "mixed", "reader", "remote"]
                .into_iter()
                .map(String::from)
                .collect()
        );
    }

    fn unlimited(src: &str) -> BTreeSet<String> {
        let ranked = ["learner", "tutor", "coordinator"].map(String::from);
        unit_unlimited_roles(
            &set(src),
            &BTreeSet::from(["Occurrence", "OrgUnitRecord"]),
            &BTreeMap::from([
                ("Occurrence", BTreeSet::from(["site"])),
                ("OrgUnitRecord", BTreeSet::from(["parent", "unit"])),
            ]),
            &ranked,
        )
        .unwrap()
    }

    fn names(roles: &[&str]) -> BTreeSet<String> {
        roles.iter().map(|r| r.to_string()).collect()
    }

    /// A permit with no role in its head is not skipped (review of rsp-5): the roles its body requires are charged;
    /// a role test it could pass for roles it does not name charges every ranked role; a body testing no role at
    /// all is a baseline every member, granter included, holds.
    #[test]
    fn a_head_without_a_role_charges_the_roles_its_body_tests() {
        // The review's repro, and the same under `principal is User`.
        for head in ["principal", "principal is User"] {
            assert_eq!(
                unlimited(&format!(
                    r#"permit ({head}, action == Action::"view", resource is Occurrence)
                      when {{ resource.tenant == principal.tenant && (principal in Role::"tutor" || principal in Role::"referent") }};"#
                )),
                names(&["referent", "tutor"]),
                "review repro under {head}"
            );
        }
        // A set of roles; a role test bounded by the principal charges nothing.
        assert_eq!(
            unlimited(
                r#"permit (principal, action, resource is Occurrence) when { principal in [Role::"tutor", Role::"learner"] };"#
            ),
            names(&["learner", "tutor"])
        );
        assert_eq!(
            unlimited(
                r#"permit (principal, action, resource is Occurrence) when { principal in Role::"tutor" && resource.provider == principal };"#
            ),
            names(&[])
        );
        // Tests that could pass for unnamed roles: every ranked role (plus any it requires).
        for body in [
            r#"when { !(principal in Role::"learner") }"#,
            r#"unless { principal in Role::"learner" }"#,
            r#"when { if principal in Role::"learner" then false else true }"#,
            r#"when { principal in resource.owner }"#,
        ] {
            assert_eq!(
                unlimited(&format!(
                    "permit (principal, action, resource is Occurrence) {body};"
                )),
                names(&["coordinator", "learner", "tutor"]),
                "may pass for unnamed roles: {body}"
            );
        }
        // No role tested: a baseline (every member sees it, granter included); an unlocated type decides nothing.
        assert_eq!(
            unlimited(
                r#"permit (principal, action == Action::"view", resource is Occurrence) when { resource.tenant == principal.tenant };"#
            ),
            names(&[])
        );
        assert_eq!(
            unlimited(
                r#"permit (principal, action, resource is Settings) when { principal in Role::"tutor" };"#
            ),
            names(&[])
        );
    }

    /// A bound must tie a resource attribute to the caller (review of rsp-5): `principal == principal`, a literal
    /// unit inside the role's scope, or a child test on a literal bind nothing.
    #[test]
    fn a_bound_ties_a_resource_attribute_to_the_caller() {
        for (body, bound) in [
            (r#"resource.provider == principal"#, true),
            (r#"principal == resource.provider"#, true),
            (r#"resource.site in Role::"tutor".scope"#, true),
            (
                r#"Role::"tutor".children.contains(resource.beneficiary)"#,
                true,
            ),
            (r#"resource.participants in principal"#, true),
            (r#"User::"a" in principal"#, false),
            (r#"principal == principal"#, false),
            (r#"OrgUnit::"a" in Role::"tutor".scope"#, false),
            (r#"Role::"tutor".children.contains(principal)"#, false),
            (r#"resource.provider == resource.beneficiary"#, false),
            // k-programme-window-site: a record in no unit is no unit's (the unit attribute only, and as a bound
            // the whole body must keep: not one side of an `||`, nor the attribute's presence).
            (r#"!(resource has site)"#, true),
            (r#"resource.mode == "remote" && !(resource has site)"#, true),
            (r#"!(resource has provider)"#, false),
            (
                r#"!(resource has site) || resource.mode == "remote""#,
                false,
            ),
            (r#"resource has site"#, false),
        ] {
            let got = unlimited(&format!(
                r#"permit (principal in Role::"tutor", action, resource is Occurrence) when {{ {body} }};"#
            ));
            assert_eq!(got.is_empty(), bound, "bound: {body}");
        }
        // A type with two unit attributes (the root unit's record has no parent, yet its unit): lacking one of them
        // places a record in no unit only if nothing else can (review round 2).
        for (body, bound) in [
            (r#"!(resource has parent)"#, false),
            (r#"!(resource has unit)"#, false),
            (r#"!(resource has site)"#, false),
        ] {
            let got = unlimited(&format!(
                r#"permit (principal in Role::"tutor", action, resource is OrgUnitRecord) when {{ {body} }};"#
            ));
            assert_eq!(
                got.is_empty(),
                bound,
                "bound on two unit attributes: {body}"
            );
        }
    }

    /// The baseline holds only while members hold it alike (review round 3): a forbid that tests a role on the
    /// same type turns a role-free permit into a permit for some roles, and a body reading the caller beyond
    /// `principal.tenant` and `context.now` tells members apart. Either charges every ranked role, per type.
    #[test]
    fn a_baseline_narrowed_by_a_role_charges_every_ranked_role() {
        let all = names(&["coordinator", "learner", "tutor"]);
        let ranked = ["learner", "tutor", "coordinator"].map(String::from);
        let located = BTreeSet::from(["Classroom", "Period", "Occurrence"]);
        let of = |src: &str| {
            unit_unlimited_roles(&set(src), &located, &BTreeMap::new(), &ranked).unwrap()
        };
        let baseline = r#"permit (principal, action == Action::"view", resource is Classroom) when { resource.tenant == principal.tenant };"#;
        assert_eq!(of(baseline), names(&[]), "the baseline alone");
        for forbid in [
            // The review's repro: in effect only referents see classrooms, tenant-wide.
            r#"forbid (principal, action == Action::"view", resource is Classroom) unless { principal in Role::"referent" };"#,
            r#"forbid (principal in Role::"coordinator", action == Action::"view", resource is Classroom);"#,
            r#"forbid (principal, action, resource) when { principal in Role::"tutor" };"#,
            r#"forbid (principal, action, resource in OrgUnit::"a") unless { principal in Role::"tutor" };"#,
        ] {
            assert_eq!(
                of(&format!("{baseline}\n{forbid}")),
                all,
                "narrowed by a role: {forbid}"
            );
        }
        // Per type: a role-naming forbid on another type, or a forbid testing no role, leaves the baseline alone.
        for forbid in [
            r#"forbid (principal, action == Action::"view", resource is Occurrence) unless { principal in Role::"coordinator" };"#,
            r#"forbid (principal, action == Action::"view", resource is Classroom) when { resource.status == "closed" };"#,
        ] {
            assert_eq!(
                of(&format!("{baseline}\n{forbid}")),
                names(&[]),
                "not narrowed: {forbid}"
            );
        }
        // The coordinator-forbid variant on periods, with the pack's periods baseline.
        assert_eq!(
            of(
                r#"permit (principal, action == Action::"view", resource is Period) when { resource.tenant == principal.tenant };
                  forbid (principal in Role::"coordinator", action == Action::"view", resource is Period);"#
            ),
            all,
            "narrowed by a role: the coordinator forbid on periods"
        );
        // The guard: a role-free body reading the caller beyond `principal.tenant` and `context.now`.
        for body in [
            r#"principal.level == "senior""#,
            r#"principal has level"#,
            r#"context.channel == "kiosk""#,
            r#"context == {now: 1}"#,
        ] {
            assert_eq!(
                of(&format!(
                    r#"permit (principal, action, resource is Classroom) when {{ {body} }};"#
                )),
                all,
                "tells members apart: {body}"
            );
        }
        assert_eq!(
            of(
                r#"permit (principal, action, resource is Classroom) when { resource.tenant == principal.tenant && context.now > 0 };"#
            ),
            names(&[]),
            "tenant and now only"
        );
    }

    /// The guard sees the caller through every wrapper the policy JSON allows (review of rsp-5, round 3; identity
    /// spellings from the kernel#43 review): a role-free body reading the principal or the context anywhere but
    /// `principal.tenant`, an identity test (a direct operand of `==`, `!=`, `contains*`, the right of `in`),
    /// `principal is User` and `context.now` charges every ranked role. One case per wrapper; Cedar has no `let`.
    #[test]
    fn the_guard_sees_the_caller_through_every_wrapper() {
        let all = names(&["coordinator", "learner", "tutor"]);
        for (shape, body) in [
            ("record", r#"{p: principal}.p.level == 1"#),
            ("record has", r#"{p: principal} has p"#),
            (
                "if",
                r#"(if true then principal else principal).level == 1"#,
            ),
            (
                "if condition",
                r#"if principal.level == 1 then true else false"#,
            ),
            ("set", r#"[principal].isEmpty()"#),
            // A set nested in a set operand is no direct item: well typed, and it still reads the caller.
            (
                "set in a set",
                r#"[[principal]].contains([resource.owner])"#,
            ),
            (
                "set item beside an attribute",
                r#"[principal, principal.level].contains(resource.owner)"#,
            ),
            ("set of an attribute", r#"[principal.level].contains(1)"#),
            (
                "call argument",
                r#"ip("1.2.3.4").isInRange(ip(principal.addr))"#,
            ),
            ("tag", r#"principal.hasTag("k")"#),
            ("tag value", r#"principal.getTag("k") == "v""#),
            ("operator other than an identity test", r#"principal < 1"#),
            ("is on a wrapped principal", r#"{p: principal}.p is User"#),
            ("context attribute", r#"context.channel == "kiosk""#),
            ("like", r#"principal.name like "a*""#),
            ("negation", r#"!(principal.level == 1)"#),
            (
                "context in a record",
                r#"{c: context}.c.channel == "kiosk""#,
            ),
            (
                "context in an if",
                r#"(if true then context else context).now > 0"#,
            ),
            ("context whole", r#"context == {now: 1}"#),
        ] {
            assert_eq!(
                unlimited(&format!(
                    r#"permit (principal, action, resource is Occurrence) when {{ {body} }};"#
                )),
                all,
                "reads the caller through a {shape}: {body}"
            );
        }
        for body in [
            r#"resource.tenant == principal.tenant"#,
            r#"principal has tenant"#,
            r#"principal == resource.owner || resource.owner == principal"#,
            // Identity tests in other spellings (S1): they say only who the caller is.
            r#"principal != resource.owner"#,
            r#"resource.members.contains(principal)"#,
            r#"[principal].contains(resource.owner)"#,
            r#"[principal] == [resource.owner]"#,
            r#"[resource.owner] != [principal]"#,
            r#"resource.members.containsAny([principal])"#,
            r#"resource.owner in principal"#,
            r#"principal is User"#,
            r#"context.now > 0"#,
            r#"if resource.status == "open" then context.now > 0 else false"#,
        ] {
            assert_eq!(
                unlimited(&format!(
                    r#"permit (principal, action, resource is Occurrence) when {{ {body} }};"#
                )),
                names(&[]),
                "reads only who the caller is: {body}"
            );
        }
    }

    /// `principal is User in X` tests roles exactly like `principal in X` (review of rsp-5, round 3): a role literal
    /// there is allowed, required roles are charged, role data charges every ranked role, and a forbid using it
    /// narrows a baseline.
    #[test]
    fn is_with_in_is_a_role_test() {
        let all = names(&["coordinator", "learner", "tutor"]);
        check_role_attrs(&set(
            r#"permit (principal, action, resource) when { principal is User in Role::"tutor" };"#,
        ))
        .expect("is-in: a role literal there is allowed");
        assert_eq!(
            unlimited(
                r#"permit (principal, action, resource is Occurrence) when { principal is User in Role::"tutor" };"#
            ),
            names(&["tutor"]),
            "is-in: a required role"
        );
        assert_eq!(
            unlimited(
                r#"permit (principal, action, resource is Occurrence) when { principal is User in resource.owner };"#
            ),
            all,
            "is-in: role data"
        );
        assert_eq!(
            unlimited(
                r#"permit (principal, action, resource is Occurrence) when { !(principal is User in Role::"tutor") };"#
            ),
            all,
            "is-in: negated"
        );
        assert_eq!(
            unlimited(
                r#"permit (principal, action == Action::"view", resource is Occurrence) when { resource.tenant == principal.tenant };
                   forbid (principal, action == Action::"view", resource is Occurrence) unless { principal is User in Role::"tutor" };"#
            ),
            all,
            "is-in: a forbid narrowing a baseline"
        );
        // Role data, no role literal: only the is-in test itself shows the forbid tests a role.
        assert_eq!(
            unlimited(
                r#"permit (principal, action == Action::"view", resource is Occurrence) when { resource.tenant == principal.tenant };
                   forbid (principal, action == Action::"view", resource is Occurrence) unless { principal is User in resource.owner };"#
            ),
            all,
            "is-in: a forbid on role data narrowing a baseline"
        );
    }

    /// The baseline rule rests on the user entity holding only `tenant` and the context only `now`: pinned on the
    /// generated schema, so a new principal or context attribute fails here before it widens anything.
    #[test]
    fn the_principal_and_context_carry_only_tenant_and_now() {
        let schema = crate::schema::cedar_schema(&crate::catalog::Catalog::builtin());
        let user = schema
            .split("entity User in [Role] {")
            .nth(1)
            .and_then(|r| r.split("};").next())
            .expect("the User entity");
        let attrs: Vec<&str> = user
            .lines()
            .map(|l| l.split("//").next().unwrap_or_default().trim())
            .filter(|l| !l.is_empty())
            .collect();
        assert_eq!(attrs, ["tenant: Tenant,"], "the User attributes");
        assert!(
            schema.contains("context: { now: Long },"),
            "the action context: {schema}"
        );
        assert_eq!(
            schema.matches("context:").count(),
            1,
            "one context: {schema}"
        );
    }

    /// Every node kind's name, used as a record field (kernel#43 review, M1): a raw walk read such a record's map as
    /// that node and skipped it. The walk goes by node kind, so the field's value is walked like any other.
    const NODE_NAMES: [&str; 29] = [
        "Var",
        ".",
        "has",
        "==",
        "!=",
        "&&",
        "||",
        "in",
        "is",
        "!",
        "neg",
        "like",
        "if-then-else",
        "Set",
        "Record",
        "Value",
        "Slot",
        "Unknown",
        "contains",
        "containsAll",
        "containsAny",
        "getTag",
        "hasTag",
        "isEmpty",
        "<",
        "+",
        "ip",
        "left",
        "arg",
    ];

    /// The exploit: a role test hidden in a record field named like a node is still a role test (here, under a
    /// record, one that could pass for roles it does not name: every ranked role), never nothing.
    #[test]
    fn a_role_test_in_a_record_field_named_like_a_node_is_charged() {
        let all = names(&["coordinator", "learner", "tutor"]);
        for k in NODE_NAMES {
            let src = format!(
                r#"permit (principal, action, resource is Occurrence) when {{ {{"{k}": principal in Role::"tutor"}}["{k}"] }};"#
            );
            check_role_attrs(&set(&src)).unwrap_or_else(|e| panic!("{src}: {e}"));
            assert_eq!(unlimited(&src), all, "a role test in record field {k}");
        }
    }

    /// The guard bypass: the principal or the context in a record field named like a node, read from there, reads
    /// the caller.
    #[test]
    fn the_caller_in_a_record_field_named_like_a_node_is_read() {
        let all = names(&["coordinator", "learner", "tutor"]);
        for k in NODE_NAMES {
            for (what, body) in [
                (
                    "principal",
                    format!(r#"{{"{k}": principal}}["{k}"].level == 1"#),
                ),
                (
                    "context",
                    format!(r#"{{"{k}": context}}["{k}"].channel == "kiosk""#),
                ),
            ] {
                assert_eq!(
                    unlimited(&format!(
                        r#"permit (principal, action, resource is Occurrence) when {{ {body} }};"#
                    )),
                    all,
                    "the {what} in record field {k} reads the caller"
                );
            }
        }
    }

    /// The review's repro on the real pack: strict validation and the role-literal check accept the policy, and the
    /// pack's unit-limit derivation charges tutor for it (it reads every classroom tenant-wide), for `&&` and `||`.
    /// On classrooms: no role-testing forbid applies there, so nothing but the role test itself charges a role (on
    /// sessions the pack's coordinator forbid would charge every role anyway and hide a miss).
    #[test]
    fn the_record_exploit_on_the_pack_charges_the_role() {
        let engine = crate::access::AccessEngine::builtin().unwrap();
        let pack = &manifest::tutoring().policies;
        let cat = crate::catalog::Catalog::builtin();
        let located: BTreeSet<&str> = cat
            .tables()
            .filter_map(|t| t.access.as_ref())
            .filter(|a| !a.closures.is_empty())
            .map(|a| a.entity_type)
            .collect();
        let ranked = [
            "learner",
            "parent",
            "tutor",
            "referent",
            "remote_coordinator",
            "coordinator",
            "manager",
        ]
        .map(String::from);
        for k in ["&&", "||"] {
            let src = format!(
                "{pack}\n@id(\"probe\")\npermit (principal, action == Action::\"view\", resource is Classroom)\n\
                 when {{ {{\"{k}\": principal in Role::\"tutor\"}}[\"{k}\"] }};\n"
            );
            let e = engine.with_policies(&src).expect("the repro validates");
            let got =
                unit_unlimited_roles(&e.policies, &located, &BTreeMap::new(), &ranked).unwrap();
            assert!(
                got.contains("tutor"),
                "the record exploit with {k} charges tutor: {got:?}"
            );
        }
    }
}
