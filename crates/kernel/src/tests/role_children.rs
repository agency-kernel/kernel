//! Children belong to their role (rsp-2): the principal carries one set of children per role, the union of that
//! role's own memberships (system-role rows give none), and the pack's parent policies read the parent's own
//! (`Role::"parent".children`). Children a staff membership lists make nobody a parent of them. Acting for someone
//! stays role-independent by design (ADR 004): any of the caller's non-system memberships listing the subject counts.
use std::collections::BTreeSet;
use std::sync::Arc;

use kernel_api::{ActorId, ListQuery, Records, RequestCtx, TenantId};
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::access::{ACTIONS, AccessEngine, PrincipalInfo};
use crate::catalog::Catalog;
use crate::{Kernel, StaticDirectory};

/// Staff and other roles of the tutoring pack a parent may also hold.
const OTHER_ROLES: [&str; 6] = [
    "coordinator",
    "manager",
    "remote_coordinator",
    "referent",
    "tutor",
    "learner",
];

/// A parent of `own` who also holds `role` on a membership that lists `listed` as children.
fn parent_with(own: Uuid, role: &str, listed: Uuid) -> PrincipalInfo {
    PrincipalInfo {
        roles: vec!["parent".into(), role.into()],
        scopes: Default::default(),
        children: [
            ("parent".to_string(), vec![own]),
            (role.to_string(), vec![listed]),
        ]
        .into(),
        units: Default::default(),
        paired: Default::default(),
        ..Default::default()
    }
}

/// For every exposed entity and action: the residual of a parent who also holds another role whose membership lists
/// a child names that child only where the other role alone already does. Positive cases first: a parent of that
/// child gets it in every parent family, and the mixed caller keeps their own child.
#[test]
fn a_role_never_lends_its_children_to_another_role() {
    let eng = AccessEngine::builtin().unwrap();
    let cat = Catalog::builtin();
    let (tenant, actor) = (TenantId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
    let (own, listed) = (Uuid::new_v4(), Uuid::new_v4());
    let names = |p: &PrincipalInfo, map, action, who: Uuid| -> bool {
        let r = eng.residual(map, tenant, actor, p, action, NOW).unwrap();
        format!("{r:?}").contains(&who.to_string())
    };
    let (mut families, mut probed) = (BTreeSet::new(), 0);
    for t in cat.tables().filter(|t| t.exposed) {
        let map = t.access.as_ref().unwrap();
        for action in ACTIONS {
            let parent_reads = names(
                &PrincipalInfo::single("parent", vec![], vec![listed]),
                map,
                action,
                listed,
            );
            if parent_reads {
                families.insert(t.name);
            }
            for role in OTHER_ROLES {
                let mixed = parent_with(own, role, listed);
                if parent_reads {
                    assert!(
                        names(&mixed, map, action, own),
                        "{role}: the parent keeps their own child on {} {action}",
                        t.name
                    );
                }
                let alone = names(
                    &PrincipalInfo::single(role, vec![], vec![listed]),
                    map,
                    action,
                    listed,
                );
                if !alone {
                    assert!(
                        !names(&mixed, map, action, listed),
                        "parent of one child + {role} listing another: {} {action} reads the {role}'s children",
                        t.name
                    );
                    probed += 1;
                }
            }
        }
    }
    for f in ["occurrences", "series", "reports", "engagements"] {
        assert!(
            families.contains(f),
            "parent family {f} reached: {families:?}"
        );
    }
    assert!(probed > 100, "probes run: {probed}");
}

async fn seat(
    admin: &tokio_postgres::Client,
    t: &TenantFx,
    actor: Uuid,
    unit: Uuid,
    role: &str,
    children: &[Uuid],
) {
    let children = serde_json::json!(children.iter().map(|u| u.to_string()).collect::<Vec<_>>());
    admin
        .execute(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope, children) \
             VALUES ($1, $2, $3, $4, $5, '[]', $6)",
            &[&t.id.0, &Uuid::new_v4(), &actor, &unit, &role, &children],
        )
        .await
        .unwrap();
}

/// From real membership rows: a parent who is also a tutor whose membership lists another child sees their own
/// child's sessions only; a child listed on a system-role row gives nothing, not even acting for; a child listed on
/// the staff membership still lets the caller act for them (role-independent by design), and what they then see is
/// still their own policies' answer.
#[tokio::test]
async fn memberships_give_each_role_its_own_children() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let t = seed_tenant(&admin, "public").await;
    add_tenant(&admin, t.id.0, "shared", None, None).await;
    let site = t.org.sites[0][0];
    let (own, listed, system_listed) = (t.children[0], t.children[1], t.children[2]);
    let occ = |beneficiary| Occ {
        site,
        provider: t.tutors[0],
        beneficiary,
        substitute: None,
        status: "planned",
        starts_at: NOW + 86_400,
    };
    let of_own = insert_occ(&admin, "public", t.id, &occ(own)).await;
    let of_listed = insert_occ(&admin, "public", t.id, &occ(listed)).await;
    let of_system = insert_occ(&admin, "public", t.id, &occ(system_listed)).await;
    let (parent, mixed) = (Uuid::new_v4(), Uuid::new_v4());
    let (parent_of_listed, parent_of_system) = (Uuid::new_v4(), Uuid::new_v4());
    seat(&admin, &t, parent, site, "parent", &[own]).await;
    seat(&admin, &t, parent_of_listed, site, "parent", &[listed]).await;
    seat(
        &admin,
        &t,
        parent_of_system,
        site,
        "parent",
        &[system_listed],
    )
    .await;
    seat(&admin, &t, mixed, site, "parent", &[own]).await;
    seat(&admin, &t, mixed, site, "tutor", &[listed]).await;
    seat(&admin, &t, mixed, site, "system_flow", &[system_listed]).await;
    // The children themselves are members (acting for them opens their own principal).
    for c in [own, listed, system_listed] {
        seat(&admin, &t, c, site, "learner", &[]).await;
    }
    let k: Kernel = db
        .kernel(Arc::new(StaticDirectory::default()), NOW, 4, &[])
        .roles_from_tenant_data()
        .unwrap();
    let ids = |c: RequestCtx| {
        let k = &k;
        async move {
            k.list(&c, "occurrences", ListQuery::default())
                .await
                .map(|rows| {
                    rows.iter()
                        .map(|r| kernel_api::read::uuid(r, "id").unwrap())
                        .collect::<BTreeSet<_>>()
                })
                .map_err(|e| e.reason().code)
        }
    };
    // Positive cases: each child's sessions are visible to that child's parent.
    for (who, rec) in [
        (parent, of_own),
        (parent_of_listed, of_listed),
        (parent_of_system, of_system),
    ] {
        assert_eq!(
            ids(ctx(t.id, who)).await,
            Ok(BTreeSet::from([rec])),
            "a parent alone"
        );
    }
    assert_eq!(
        ids(ctx(t.id, mixed)).await,
        Ok(BTreeSet::from([of_own])),
        "a parent who is also a tutor listing another child sees their own child's sessions only"
    );
    let acting = |subject: Uuid| {
        let mut c = ctx(t.id, mixed);
        c.subject = ActorId(subject);
        c
    };
    assert_eq!(
        ids(acting(own)).await,
        Ok(BTreeSet::from([of_own])),
        "acting for their own child"
    );
    assert_eq!(
        ids(acting(listed)).await,
        Ok(BTreeSet::from([of_own])),
        "acting for a child the staff membership lists is allowed (role-independent by design), and the caller's \
         own policies still answer: that child's sessions stay out"
    );
    assert_eq!(
        ids(acting(system_listed)).await,
        Err("auth.acting_for_not_allowed".to_string()),
        "a child listed on a system-role row gives no acting for"
    );
}
