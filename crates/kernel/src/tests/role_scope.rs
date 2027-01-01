//! A scope belongs to its role (the role-scoped principal). The principal carries one scope per role, the union of
//! that role's own memberships, and every pack policy that pairs a role with a scope reads that role's scope
//! (`Role::"coordinator".scope`). A coordinator of one site who also holds a wider membership of another role is a
//! coordinator of that site only; single memberships behave as before.
use std::collections::BTreeSet;
use std::sync::Arc;

use kernel_api::{ActorId, ListQuery, PortError, Record, RecordId, Records, TenantId, Value};
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::access::{ACTIONS, AccessEngine, PrincipalInfo};
use crate::catalog::Catalog;
use crate::{Kernel, StaticDirectory};

/// The other roles of the tutoring pack a narrow coordinator may also hold.
const OTHER_ROLES: [&str; 6] = [
    "manager",
    "remote_coordinator",
    "referent",
    "tutor",
    "parent",
    "learner",
];

/// A coordinator of `narrow` who also holds `role` with `wide` as that membership's scope.
fn narrow_coordinator_with(narrow: Uuid, role: &str, wide: Uuid) -> PrincipalInfo {
    PrincipalInfo {
        roles: vec!["coordinator".into(), role.into()],
        scopes: [
            ("coordinator".to_string(), vec![narrow]),
            (role.to_string(), vec![wide]),
        ]
        .into(),
        children: Default::default(),
        units: Default::default(),
        paired: Default::default(),
        ..Default::default()
    }
}

/// For every exposed entity and action of the pack: the residual of a narrow coordinator holding a wider membership
/// of another role names the wide unit only where that other membership alone already does. Positive cases first:
/// a coordinator whose own scope is the wide unit gets it in every coordinator family, and the narrow coordinator
/// keeps their own unit.
#[test]
fn a_role_never_lends_its_scope_to_another_role() {
    let eng = AccessEngine::builtin().unwrap();
    let cat = Catalog::builtin();
    let (tenant, actor) = (TenantId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
    let (narrow, wide) = (Uuid::new_v4(), Uuid::new_v4());
    let names = |p: &PrincipalInfo, map, action, unit: Uuid| -> bool {
        let r = eng.residual(map, tenant, actor, p, action, NOW).unwrap();
        format!("{r:?}").contains(&unit.to_string())
    };
    let (mut families, mut probed) = (BTreeSet::new(), 0);
    for t in cat.tables().filter(|t| t.exposed) {
        let map = t.access.as_ref().unwrap();
        for action in ACTIONS {
            let coordinator_reads_scope = names(
                &PrincipalInfo::single("coordinator", vec![wide], vec![]),
                map,
                action,
                wide,
            );
            if coordinator_reads_scope {
                families.insert(t.name);
            }
            for role in OTHER_ROLES {
                let mixed = narrow_coordinator_with(narrow, role, wide);
                if coordinator_reads_scope {
                    assert!(
                        names(&mixed, map, action, narrow),
                        "{role}: the coordinator keeps their own scope on {} {action}",
                        t.name
                    );
                }
                let alone = names(
                    &PrincipalInfo::single(role, vec![wide], vec![]),
                    map,
                    action,
                    wide,
                );
                if !alone {
                    assert!(
                        !names(&mixed, map, action, wide),
                        "coordinator of one unit + {role} of a wider one: {} {action} reads the {role}'s scope",
                        t.name
                    );
                    probed += 1;
                }
            }
        }
    }
    // Every coordinator family that pairs the role with a scope was reached (a policy rename or a lost scope
    // condition shows here).
    for f in [
        "occurrences",
        "series",
        "periods",
        "participations",
        "reports",
        "memberships",
        "delegations",
        "invitations",
        "learners",
        "cohorts",
        "org_units",
        "classrooms",
        "engagements",
        "availabilities",
        "proposals",
        "capacities",
        "report_sections",
        "report_scores",
    ] {
        assert!(
            families.contains(f),
            "coordinator scope family {f} reached: {families:?}"
        );
    }
    assert!(probed > 100, "probes run: {probed}");
}

/// The principal read from memberships: a role's scope is that role's memberships only (two coordinator
/// memberships still add up), never another role's.
#[tokio::test]
async fn memberships_give_each_role_its_own_scope() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let t = seed_tenant(&admin, "public").await;
    add_tenant(&admin, t.id.0, "shared", None, None).await;
    let (site_a, site_b) = (t.org.sites[0][0], t.org.sites[1][0]);
    let occ = |site| Occ {
        site,
        provider: t.tutors[0],
        beneficiary: t.children[0],
        substitute: None,
        status: "planned",
        starts_at: NOW + 86_400,
    };
    let in_a = insert_occ(&admin, "public", t.id, &occ(site_a)).await;
    let in_b = insert_occ(&admin, "public", t.id, &occ(site_b)).await;
    let seat = |actor: Uuid, unit: Uuid, role: &'static str, scope: Vec<Uuid>| {
        let admin = &admin;
        let tid = t.id.0;
        async move {
            let scope = serde_json::json!(scope.iter().map(|u| u.to_string()).collect::<Vec<_>>());
            admin
                .execute(
                    "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) VALUES ($1, $2, $3, $4, $5, $6)",
                    &[&tid, &Uuid::new_v4(), &actor, &unit, &role, &scope],
                )
                .await
                .unwrap();
        }
    };
    let (coord_a, coord_ab) = (Uuid::new_v4(), Uuid::new_v4());
    seat(coord_a, site_a, "coordinator", vec![site_a]).await;
    seat(coord_ab, site_a, "coordinator", vec![site_a]).await;
    seat(coord_ab, site_b, "coordinator", vec![site_b]).await;
    let mut mixed = vec![];
    for role in OTHER_ROLES {
        let u = Uuid::new_v4();
        seat(u, site_a, "coordinator", vec![site_a]).await;
        seat(u, t.org.net, role, vec![t.org.net]).await;
        mixed.push((role, u));
    }
    let k: Kernel = db
        .kernel(Arc::new(StaticDirectory::default()), NOW, 4, &[])
        .roles_from_tenant_data()
        .unwrap();
    let ids = |who: Uuid| {
        let k = &k;
        let c = ctx(t.id, who);
        async move {
            k.list(&c, "occurrences", ListQuery::default())
                .await
                .unwrap()
                .iter()
                .map(|r| kernel_api::read::uuid(r, "id").unwrap())
                .collect::<BTreeSet<_>>()
        }
    };
    // Single memberships as before; two memberships of the same role add up.
    assert_eq!(
        ids(coord_a).await,
        BTreeSet::from([in_a]),
        "coordinator of site A"
    );
    assert_eq!(
        ids(coord_ab).await,
        BTreeSet::from([in_a, in_b]),
        "coordinator of sites A and B"
    );
    assert_eq!(
        k.get(&ctx(t.id, coord_ab), "occurrences", RecordId(in_b))
            .await
            .map(|_| ()),
        Ok(()),
        "coordinator of sites A and B reads site B's session"
    );
    for (role, u) in mixed {
        // A manager sees every session of the agency by a permit of its own (demo lane A1, U4: no scope involved), so
        // site B's session is theirs to see; every other role still lends nothing to the coordinator's scope.
        if role == "manager" {
            assert_eq!(
                ids(u).await,
                BTreeSet::from([in_a, in_b]),
                "a manager of the network lists every session (its own permit, not a lent scope)"
            );
            // ... and still changes none at site B: the coordinator's scope is not lent to its view.
            let fields = Record::from([
                ("title".to_string(), Value::Text("Lent".into())),
                ("version".to_string(), Value::Int(1)),
            ]);
            assert_eq!(
                k.update(&ctx(t.id, u), "occurrences", RecordId(in_b), fields)
                    .await
                    .map(|_| ()),
                Err(PortError::Forbidden),
                "coordinator of site A + manager of the network changed site B's session"
            );
            continue;
        }
        assert_eq!(
            ids(u).await,
            BTreeSet::from([in_a]),
            "coordinator of site A + {role} of the network lists site A's sessions only"
        );
        assert_eq!(
            k.get(&ctx(t.id, u), "occurrences", RecordId(in_b))
                .await
                .map(|_| ()),
            Err(PortError::NotFound),
            "coordinator of site A + {role} of the network reads site B's session"
        );
    }
}

/// Publishing (tenant policy sets): a policy may pair a role with that role's own scope; one that reads another
/// role's scope or children (guarded or not: refused statically, `access::roles`) and one that reads the removed
/// all-roles `principal.scope` are refused. The positive case on the same source first.
#[tokio::test]
async fn a_published_set_reads_each_roles_own_scope_only() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let t = seed_tenant(&admin, "public").await;
    add_tenant(&admin, t.id.0, "shared", None, None).await;
    let net_coord = Uuid::new_v4();
    let scope = serde_json::json!([t.org.net.to_string()]);
    // The admin role (`admin.roles`) is the manager: the network's coordinator holds it too.
    for role in ["coordinator", "manager"] {
        admin
            .execute(
                "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) VALUES ($1, $2, $3, $4, $5, $6)",
                &[&t.id.0, &Uuid::new_v4(), &net_coord, &t.org.net, &role, &scope],
            )
            .await
            .unwrap();
    }
    let k: Kernel = db
        .kernel(Arc::new(StaticDirectory::default()), NOW, 4, &[])
        .roles_from_tenant_data()
        .unwrap();
    // The pack's whole policy text (policies.cedar, then access/policies.d in file-name order).
    let source: &'static str = manifest::tutoring().policies.as_str();
    let publish = |extra: &str| {
        let src = format!("{source}\n{extra}\n");
        let k = &k;
        let c = ctx(t.id, net_coord);
        async move {
            k.publish_policies(&c, &src)
                .await
                .map(|v| format!("published v{v}"))
                .unwrap_or_else(|e| e.reason().code)
        }
    };
    assert_eq!(
        publish(
            "permit (principal in Role::\"referent\", action == Action::\"view\", resource is Classroom)\n\
             when { resource.tenant == principal.tenant && resource.site in Role::\"referent\".scope };"
        )
        .await,
        "published v1",
        "a role paired with its own scope"
    );
    for (extra, name, code) in [
        (
            "permit (principal in Role::\"referent\", action == Action::\"view\", resource is Classroom)\n\
             when { resource.tenant == principal.tenant && resource.site in Role::\"coordinator\".scope };",
            "a role paired with another role's scope",
            // Refused statically: a role's attributes are read only under that role's own head.
            "access.policy_invalid",
        ),
        (
            // Guarded: one role at a time, no probe would leave it unknown; still refused.
            "permit (principal in Role::\"coordinator\", action == Action::\"view\", resource is Classroom)\n\
             when { resource.tenant == principal.tenant && (resource.site in Role::\"coordinator\".scope || \
             (principal in Role::\"tutor\" && resource.site in Role::\"tutor\".scope)) };",
            "a guarded read of another role's scope",
            "access.policy_invalid",
        ),
        (
            "permit (principal in Role::\"tutor\", action == Action::\"view\", resource is Occurrence)\n\
             when { resource.tenant == principal.tenant && Role::\"parent\".children.contains(resource.beneficiary) };",
            "a role paired with another role's children",
            "access.policy_invalid",
        ),
        (
            "permit (principal in Role::\"referent\", action == Action::\"view\", resource is Classroom)\n\
             when { resource.tenant == principal.tenant && resource.site in principal.scope };",
            "the all-roles principal.scope",
            "access.policy_invalid",
        ),
    ] {
        assert_eq!(publish(extra).await, code, "{name} refused");
    }
}
