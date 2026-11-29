//! What a policy set says about roles, read from the parsed policies (Cedar's JSON form; comments and strings say
//! nothing). Two questions:
//!
//! - **Whose attributes a policy reads** (`check_role_attrs`). A role entity carries the caller's scope and children
//!   *as that role* (`Role::"x".scope`, `Role::"x".children`, built per request). A policy may read them only for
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
use std::collections::BTreeSet;

use cedar_policy::PolicySet;
use serde_json::Value;

use crate::KernelError;

const ROLE: &str = "Role";

/// The role a policy's head binds (`principal in Role::"x"`, also `principal is User in Role::"x"`), if any.
pub(crate) fn head_role(p: &Value) -> Option<&str> {
    let pr = &p["principal"];
    let ent = match pr["op"].as_str() {
        Some("in") => &pr["entity"],
        Some("is") => &pr["in"]["entity"],
        _ => return None,
    };
    (ent["type"].as_str() == Some(ROLE))
        .then(|| ent["id"].as_str())
        .flatten()
}

/// The role a literal names (`Role::"x"` as a Cedar JSON expression), if it is one.
fn role_literal(e: &Value) -> Option<&str> {
    let ent = &e["Value"]["__entity"];
    (ent["type"].as_str() == Some(ROLE))
        .then(|| ent["id"].as_str())
        .flatten()
}

fn is_principal(x: &Value) -> bool {
    x["Var"].as_str() == Some("principal")
}

/// Whether `x` is an attribute of the resource (`resource.a`).
fn is_resource_attr(x: &Value) -> bool {
    x["."]["left"]["Var"].as_str() == Some("resource")
}

/// Whether a literal value holds a role entity anywhere (`Role::"x"`, or one inside a record or set literal).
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
fn principal_in_roles(right: &Value) -> Option<Vec<&str>> {
    match right.get("Set").and_then(Value::as_array) {
        Some(items) => items.iter().map(role_literal).collect(),
        None => role_literal(right).map(|r| vec![r]),
    }
}

/// The first place a policy body uses a role literal other than (a) `principal in Role::"x"` (one literal or a set
/// of them) or (b) the left side of `.scope`, `.children` or `has` for the head's own role. Returns the role and
/// what it was used for (`attr` for a read of another role's attribute, else `None`).
fn misused_role<'a>(e: &'a Value, head: Option<&str>) -> Option<(&'a str, Option<&'a str>)> {
    match e {
        Value::Object(o) => {
            if o.len() == 1
                && let Some((k, v)) = o.iter().next()
            {
                match k.as_str() {
                    "." | "has" => {
                        if let Some(role) = role_literal(&v["left"]) {
                            let attr = v["attr"].as_str().unwrap_or_default();
                            let own = Some(role) == head && matches!(attr, "scope" | "children");
                            return (!own).then_some((role, Some(attr)));
                        }
                    }
                    "in" if is_principal(&v["left"]) => {
                        if principal_in_roles(&v["right"]).is_some() {
                            return None;
                        }
                    }
                    "Value" => {
                        if holds_role(v) {
                            return Some((role_literal(e).unwrap_or("?"), None));
                        }
                        return None;
                    }
                    _ => {}
                }
            }
            o.values().find_map(|x| misused_role(x, head))
        }
        Value::Array(a) => a.iter().find_map(|x| misused_role(x, head)),
        _ => None,
    }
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

/// Refuses a set where a policy uses a role literal anywhere but `principal in Role::"x"` or a read of its own head
/// role's `scope` or `children` (see the module). A literal tucked into a record, a set or an `if` and read from
/// there (`{r: Role::"tutor"}.r.scope`) is refused like a direct read.
pub(crate) fn check_role_attrs(set: &PolicySet) -> Result<(), KernelError> {
    for (id, p) in policies_json(set)? {
        let head = head_role(&p);
        match misused_role(&p["conditions"], head) {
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
/// one): a resource attribute inside the role's scope, one of the role's children named by a resource attribute,
/// or a resource attribute equal to the principal. Unknown shapes count as unbounded.
fn bounded(e: &Value, role: Option<&str>) -> bool {
    let Some((k, v)) = e.as_object().and_then(|o| o.iter().next()) else {
        return false;
    };
    match k.as_str() {
        "&&" => bounded(&v["left"], role) || bounded(&v["right"], role),
        "||" => bounded(&v["left"], role) && bounded(&v["right"], role),
        "if-then-else" => bounded(&v["then"], role) && bounded(&v["else"], role),
        _ => bound_leaf(e, role),
    }
}

/// Whether `e` is one of the leaf conditions that bind a record to the caller (as `role`): a resource attribute
/// inside the role's own scope, one of the role's own children named by a resource attribute, or a resource
/// attribute equal to the principal. Also used by the field-mask policy check (`access::internal`): an internal
/// attribute read only in these forms tells the caller nothing but whether the record is theirs.
pub(crate) fn bound_leaf(e: &Value, role: Option<&str>) -> bool {
    let Some((k, v)) = e.as_object().and_then(|o| o.iter().next()) else {
        return false;
    };
    let own = |x: &Value, attr: &str| {
        role.is_some()
            && x["."]["attr"].as_str() == Some(attr)
            && role_literal(&x["."]["left"]) == role
    };
    match k.as_str() {
        "in" => is_resource_attr(&v["left"]) && own(&v["right"], "scope"),
        "contains" => own(&v["left"], "children") && is_resource_attr(&v["right"]),
        "==" => {
            (is_principal(&v["left"]) && is_resource_attr(&v["right"]))
                || (is_principal(&v["right"]) && is_resource_attr(&v["left"]))
        }
        _ => false,
    }
}

/// What a body with no role in its head says about roles: the roles it requires positively
/// (`principal in Role::"x"`, reached from the top through `&&` and `||` only), and whether it tests roles in any
/// other way (negated, in an `unless` or an `if` condition, under another operator, or `principal in` something
/// that is not a role literal), which could grant to roles it does not name.
#[derive(Default)]
struct RoleTests<'a> {
    required: BTreeSet<&'a str>,
    other: bool,
}

fn role_tests<'a>(e: &'a Value, positive: bool, out: &mut RoleTests<'a>) {
    match e {
        Value::Object(o) => {
            if o.len() == 1
                && let Some((k, v)) = o.iter().next()
            {
                match k.as_str() {
                    "&&" | "||" => {
                        role_tests(&v["left"], positive, out);
                        role_tests(&v["right"], positive, out);
                        return;
                    }
                    "in" if is_principal(&v["left"]) => {
                        match principal_in_roles(&v["right"]) {
                            Some(roles) if positive => out.required.extend(roles),
                            _ => out.other = true,
                        }
                        return;
                    }
                    _ => {}
                }
            }
            o.values().for_each(|x| role_tests(x, false, out));
        }
        Value::Array(a) => a.iter().for_each(|x| role_tests(x, false, out)),
        _ => {}
    }
}

/// Whether a policy tests roles anywhere: its head binds one, or its conditions hold a role literal or ask
/// `principal in` something (a role literal or role data).
fn tests_a_role(p: &Value) -> bool {
    fn in_principal(e: &Value) -> bool {
        match e {
            Value::Object(o) => {
                (o.len() == 1 && o.get("in").is_some_and(|v| is_principal(&v["left"])))
                    || o.values().any(in_principal)
            }
            Value::Array(a) => a.iter().any(in_principal),
            _ => false,
        }
    }
    head_role(p).is_some() || holds_role(&p["conditions"]) || in_principal(&p["conditions"])
}

/// Whether a condition reads anything about the caller beyond what every member has alike: an attribute of the
/// principal other than `tenant`, or of the context other than `now` (or the context as a whole). The baseline
/// rule below holds only while that is all a role-free body can tell members apart by.
fn reads_caller_beyond_baseline(e: &Value) -> bool {
    match e {
        Value::Object(o) => {
            if o.len() == 1
                && let Some((k, v)) = o.iter().next()
            {
                if k == "." || k == "has" {
                    let attr = v["attr"].as_str().unwrap_or_default();
                    match v["left"]["Var"].as_str() {
                        Some("principal") => return attr != "tenant",
                        Some("context") => return attr != "now",
                        _ => {}
                    }
                }
                if k == "Var" && v.as_str() == Some("context") {
                    return true;
                }
            }
            o.values().any(reads_caller_beyond_baseline)
        }
        Value::Array(a) => a.iter().any(reads_caller_beyond_baseline),
        _ => false,
    }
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
/// out (`access.role_order`).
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
    ranked: &[String],
) -> Result<BTreeSet<String>, KernelError> {
    let policies = policies_json(set)?;
    // Where a role-testing forbid can apply: some types, or every type.
    let (mut role_forbid_types, mut role_forbid_everywhere) = (BTreeSet::new(), false);
    for (_, p) in &policies {
        if p["effect"].as_str() == Some("permit") || !tests_a_role(p) {
            continue;
        }
        match resource_types(p) {
            Some(types) => role_forbid_types.extend(types),
            None => role_forbid_everywhere = true,
        }
    }
    let mut out = BTreeSet::new();
    for (_, p) in &policies {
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
        let conditions: Vec<&Value> = p["conditions"].as_array().into_iter().flatten().collect();
        let head = head_role(p);
        let bounded_by_a_when = conditions
            .iter()
            .filter(|c| c["kind"].as_str() == Some("when"))
            .any(|c| bounded(&c["body"], head));
        if bounded_by_a_when {
            continue;
        }
        if let Some(role) = head {
            out.insert(role.to_string());
            continue;
        }
        let mut tests = RoleTests::default();
        for c in &conditions {
            role_tests(&c["body"], c["kind"].as_str() == Some("when"), &mut tests);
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
                .any(|c| reads_caller_beyond_baseline(&c["body"]));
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
        let got = unit_unlimited_roles(&set(src), &located, &[]).unwrap();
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
        unit_unlimited_roles(&set(src), &BTreeSet::from(["Occurrence"]), &ranked).unwrap()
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
            (r#"principal == principal"#, false),
            (r#"OrgUnit::"a" in Role::"tutor".scope"#, false),
            (r#"Role::"tutor".children.contains(principal)"#, false),
            (r#"resource.provider == resource.beneficiary"#, false),
        ] {
            let got = unlimited(&format!(
                r#"permit (principal in Role::"tutor", action, resource is Occurrence) when {{ {body} }};"#
            ));
            assert_eq!(got.is_empty(), bound, "bound: {body}");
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
        let of = |src: &str| unit_unlimited_roles(&set(src), &located, &ranked).unwrap();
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
}
