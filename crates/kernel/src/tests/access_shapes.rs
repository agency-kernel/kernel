//! The translator fails closed: residual shapes it does not know are errors, and errors deny.
use kernel_api::{ActorId, PortError, TenantId};
use uuid::Uuid;

use super::fixtures::NOW;
use crate::access::{AccessEngine, Cond, PrincipalInfo, Residual};
use crate::catalog::Catalog;
use crate::{KernelError, access};

const SCHEMA_PLUS: &str = r#"
entity Tenant;
entity OrgUnit in [OrgUnit];
entity Role { scope: Set<OrgUnit>, children: Set<User>, units: Set<OrgUnit>, paired: Set<User>,
              groups: Set<Group>, areas: Set<String>, reads: Set<String>, hides: Set<Group>, rights: Set<String>, };
entity Group;
entity User in [Role] { tenant: Tenant, };
entity Occurrence in [OrgUnit] {
  tenant: Tenant, site: OrgUnit, provider: User, beneficiary: User, substitute?: User,
  status: String, starts_at: Long, ends_at: Long, title: String, tags: Set<String>,
};
action "view", "edit", "create" appliesTo { principal: [User], resource: [Occurrence], context: { now: Long } };
"#;

fn coordinator() -> PrincipalInfo {
    PrincipalInfo::single("coordinator", vec![Uuid::new_v4()], vec![])
}

fn residual(policy: &str) -> Result<Residual, KernelError> {
    let eng = AccessEngine::new(SCHEMA_PLUS, policy)?;
    let cat = Catalog::builtin();
    let map = cat.table("occurrences").unwrap().access.as_ref().unwrap();
    eng.residual(
        map,
        TenantId(Uuid::new_v4()),
        ActorId(Uuid::new_v4()),
        &coordinator(),
        "view",
        NOW,
    )
}

#[test]
fn unknown_shapes_are_errors() {
    let cases = [
        // Attribute without a column mapping.
        r#"permit (principal, action == Action::"view", resource) when { resource.title == "x" };"#,
        // Operator the translator does not know.
        r#"permit (principal, action == Action::"view", resource) when { resource.status like "plan*" };"#,
        // Set-valued attribute.
        r#"permit (principal, action == Action::"view", resource) when { resource.tags.contains("a") };"#,
        // Resource scope other than all / is.
        r#"permit (principal, action == Action::"view", resource in OrgUnit::"x");"#,
        // Hierarchy on an attribute without closure table.
        r#"permit (principal in Role::"coordinator", action == Action::"view", resource) when { resource.provider in Role::"coordinator".children };"#,
    ];
    for p in cases {
        match residual(p) {
            Err(KernelError::AccessShape(_)) => {}
            other => panic!("{p}\n=> expected a shape error, got {other:?}"),
        }
    }
    // And a shape error is a refusal at the port, never an empty or missing filter.
    assert_eq!(
        PortError::from(KernelError::AccessShape("x".into())),
        PortError::Forbidden
    );
}

#[test]
fn known_shapes_translate() {
    let ok = r#"permit (principal in Role::"coordinator", action == Action::"view", resource is Occurrence)
        when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope && resource.status != "archived" };"#;
    assert!(matches!(
        residual(ok),
        Ok(Residual::Conditional(Cond::Applies(..)))
    ));
    let none = r#"permit (principal in Role::"parent", action == Action::"view", resource);"#;
    assert_eq!(residual(none).unwrap(), Residual::Never);
    let all = r#"permit (principal in Role::"coordinator", action == Action::"view", resource);"#;
    assert_eq!(residual(all).unwrap(), Residual::Always);
}

#[test]
fn publish_check_rejects_untranslatable_roles() {
    let cat = Catalog::builtin();
    let probes = vec![
        coordinator(),
        PrincipalInfo {
            roles: vec!["tutor".into()],
            ..Default::default()
        },
    ];
    assert!(
        AccessEngine::builtin()
            .unwrap()
            .check_publishable(&cat, &probes, NOW)
            .is_ok()
    );
    let bad = AccessEngine::new(
        SCHEMA_PLUS,
        r#"permit (principal in Role::"tutor", action, resource) when { resource.title == "x" };"#,
    )
    .unwrap();
    assert!(matches!(
        bad.check_publishable(&cat, &probes, NOW),
        Err(KernelError::AccessShape(_))
    ));
    assert!(
        AccessEngine::new(
            SCHEMA_PLUS,
            "permit (principal, action, resource) when { resource.nope };"
        )
        .is_err()
    );
    let _ = access::ACTIONS;
}

fn occ_map() -> crate::catalog::AccessMap {
    Catalog::builtin()
        .table("occurrences")
        .unwrap()
        .access
        .clone()
        .unwrap()
}

fn expr(e: serde_json::Value) -> Result<access::Term, KernelError> {
    access::translate_expr(&e, &occ_map(), &mut Default::default())
}

/// A residual policy without a `conditions` array is malformed: it must not read as "no conditions" (grant all).
#[test]
fn residual_without_conditions_fails_closed() {
    let p = serde_json::json!({
        "effect": "permit",
        "principal": {"op": "All"}, "action": {"op": "All"}, "resource": {"op": "All"},
    });
    let r = access::translate_policy(&p, &occ_map(), &mut Default::default());
    assert!(matches!(r, Err(KernelError::AccessShape(_))), "{r:?}");
    let ok = serde_json::json!({
        "effect": "permit",
        "principal": {"op": "All"}, "action": {"op": "All"}, "resource": {"op": "All"}, "conditions": [],
    });
    assert!(matches!(
        access::translate_policy(&ok, &occ_map(), &mut Default::default()),
        Ok(access::Term::Bool(true))
    ));
}

/// Only `unknown("resource")` stands for the row; any other unknown cannot be decided in SQL.
#[test]
fn unknown_other_than_the_resource_fails_closed() {
    let attr = |name: &str| serde_json::json!({".": {"left": {"unknown": [{"Value": name}]}, "attr": "status"}});
    let eq = |l: serde_json::Value| serde_json::json!({"==": {"left": l, "right": {"Value": "planned"}}});
    assert!(matches!(
        expr(eq(attr("resource"))),
        Ok(access::Term::Cond(_))
    ));
    for other in ["principal", "context", "resourcee"] {
        let r = expr(eq(attr(other)));
        assert!(
            matches!(r, Err(KernelError::AccessShape(_))),
            "{other}: {r:?}"
        );
    }
    assert!(matches!(
        expr(serde_json::json!({"unknown": "resource"})),
        Err(KernelError::AccessShape(_))
    ));
}

/// Entity literals keep their type: `Tenant::"u"` is not `User::"u"`, and an attribute of type User never equals
/// a Tenant literal with the same id.
#[test]
fn entity_literals_keep_their_type() {
    let u = Uuid::new_v4().to_string();
    let ent = |ty: &str| serde_json::json!({"Value": {"__entity": {"type": ty, "id": u}}});
    let cmp = |op: &str, l: serde_json::Value, r: serde_json::Value| serde_json::json!({ op: {"left": l, "right": r} });
    assert!(matches!(
        expr(cmp("==", ent("Tenant"), ent("User"))),
        Ok(access::Term::Bool(false))
    ));
    assert!(matches!(
        expr(cmp("!=", ent("Tenant"), ent("User"))),
        Ok(access::Term::Bool(true))
    ));
    assert!(matches!(
        expr(cmp("==", ent("User"), ent("User"))),
        Ok(access::Term::Bool(true))
    ));
    let provider = serde_json::json!({".": {"left": {"Var": "resource"}, "attr": "provider"}});
    assert!(matches!(
        expr(cmp("==", provider.clone(), ent("Tenant"))),
        Ok(access::Term::Bool(false))
    ));
    assert!(matches!(
        expr(cmp("==", provider.clone(), ent("User"))),
        Ok(access::Term::Cond(Cond::Cmp { .. }))
    ));
    // A string with the same text is not the entity either.
    assert!(matches!(
        expr(cmp("==", provider, serde_json::json!({"Value": u}))),
        Ok(access::Term::Bool(false))
    ));
    // Optional attribute: still reads the attribute (an error when absent), so not a bare constant.
    let substitute = serde_json::json!({".": {"left": {"Var": "resource"}, "attr": "substitute"}});
    assert!(matches!(
        expr(cmp("==", substitute, ent("Tenant"))),
        Ok(access::Term::Cond(Cond::Fixed { value: false, .. }))
    ));
    // `in` drops ids of another type instead of matching them as bare uuids.
    let site = serde_json::json!({".": {"left": {"Var": "resource"}, "attr": "site"}});
    assert!(matches!(
        expr(cmp(
            "in",
            site.clone(),
            serde_json::json!({"Set": [ent("User")]})
        )),
        Ok(access::Term::Bool(false))
    ));
    assert!(matches!(
        expr(cmp("in", site, serde_json::json!({"Set": [ent("OrgUnit"), ent("User")]}))),
        Ok(access::Term::Cond(Cond::InTree { ref ids, .. })) if ids.len() == 1
    ));
}

/// Publish-time half of the NULL rule: the generated schema makes every nullable column an optional attribute,
/// so strict validation refuses a policy that reads one without `has`, `unless` included.
#[test]
fn unguarded_optional_attribute_is_refused_at_publish() {
    let cat = Catalog::builtin();
    for t in cat.tables().filter(|t| t.exposed) {
        let Some(a) = &t.access else { continue };
        for at in a.attrs.values() {
            let nullable = t.column(at.column).is_some_and(|c| c.nullable);
            assert_eq!(at.nullable, nullable, "{}.{}", t.name, at.column);
        }
    }
    let eng = AccessEngine::builtin().unwrap();
    let r = eng.with_policies(
        r#"permit (principal, action == Action::"view", resource is Occurrence) unless { resource.substitute == principal };"#,
    );
    assert!(matches!(r, Err(KernelError::Config(_))), "{:?}", r.err());
    assert!(
        eng.with_policies(
            r#"permit (principal, action == Action::"view", resource is Occurrence) unless { resource has substitute && resource.substitute == principal };"#,
        )
        .is_ok()
    );
}

/// A `guardian_view` field (f-guardian-child) shows under `view_guardian` only for rows whose person is one of the
/// caller's own children, whatever rows the policies grant it on; a caller with no children reads it under
/// `view_internal` only.
#[test]
fn a_guardian_view_binds_the_callers_own_children() {
    let cat = Catalog::builtin();
    let t = cat.table("individuals").unwrap();
    let (by, _) = t
        .guardian_view
        .clone()
        .expect("individuals declare a guardian view");
    let child = Uuid::new_v4();
    let r = access::guardian_or_internal(t, by, &[child].into(), Residual::Never, Residual::Always)
        .unwrap();
    let bound = match &r {
        Residual::Conditional(Cond::Applies(c)) => {
            matches!(&**c, Cond::AnyOf { ids, .. } if ids == &vec![child.to_string()])
        }
        _ => false,
    };
    assert!(
        bound,
        "view_guardian is bound to the caller's own children: {r:?}"
    );
    let none = access::guardian_or_internal(
        t,
        by,
        &Default::default(),
        Residual::Never,
        Residual::Always,
    )
    .unwrap();
    assert!(
        matches!(none, Residual::Never),
        "a caller with no children reads guardian fields under view_internal only: {none:?}"
    );
}
