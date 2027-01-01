//! Who may hand out a role (kernel `reach`, ADR 004): a user writes a membership only with a role at or below their
//! own highest one (`access.role_order`) and only inside their scope, on create and on update (before and after).
//! Each refusal is checked against an allowed write on the same data (GQ1).
use std::sync::Arc;

use kernel_api::{PortError, Record, RecordId, Records, RequestCtx, Value};
use tokio_postgres::Client;
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::{Kernel, StaticDirectory};

struct World {
    db: TestDb,
    admin: Client,
    k: Kernel,
    t: TenantFx,
    /// The coordinator of one site, and the network's coordinator.
    site_coord: RequestCtx,
    net_coord: RequestCtx,
    /// The tenant-wide admin: a manager and a coordinator of the network.
    net_admin: RequestCtx,
    site: Uuid,
    other_site: Uuid,
}

async fn seat(
    admin: &Client,
    t: &TenantFx,
    actor: Uuid,
    unit: Uuid,
    role: &str,
    scope: &[Uuid],
) -> Uuid {
    let id = Uuid::new_v4();
    let scope = serde_json::json!(scope.iter().map(|u| u.to_string()).collect::<Vec<_>>());
    admin
        .execute(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) VALUES ($1, $2, $3, $4, $5, $6)",
            &[&t.id.0, &id, &actor, &unit, &role, &scope],
        )
        .await
        .unwrap();
    id
}

async fn world() -> Option<World> {
    let db = TestDb::new().await?;
    let admin = db.admin().await;
    let t = seed_tenant(&admin, "public").await;
    add_tenant(&admin, t.id.0, "shared", None, None).await;
    let (site, other_site) = (t.org.sites[0][0], t.org.sites[1][0]);
    let (sc, nc) = (Uuid::new_v4(), Uuid::new_v4());
    seat(&admin, &t, sc, site, "coordinator", &[site]).await;
    seat(&admin, &t, nc, t.org.net, "coordinator", &[t.org.net]).await;
    // The tenant-wide admin (`admin.roles` is the manager), who also coordinates the network.
    let na = Uuid::new_v4();
    seat(&admin, &t, na, t.org.net, "manager", &[t.org.net]).await;
    seat(&admin, &t, na, t.org.net, "coordinator", &[t.org.net]).await;
    let k = db
        .kernel(Arc::new(StaticDirectory::default()), NOW, 4, &[])
        .roles_from_tenant_data()
        .unwrap();
    Some(World {
        site_coord: ctx(t.id, sc),
        net_coord: ctx(t.id, nc),
        net_admin: ctx(t.id, na),
        db,
        admin,
        k,
        t,
        site,
        other_site,
    })
}

fn membership(unit: Uuid, role: &str, scope: &[Uuid]) -> Record {
    Record::from([
        ("actor_id".into(), Value::Uuid(Uuid::new_v4())),
        ("org_unit_id".into(), Value::Uuid(unit)),
        ("role".into(), Value::Text(role.into())),
        (
            "scope".into(),
            Value::Json(serde_json::json!(
                scope.iter().map(|u| u.to_string()).collect::<Vec<_>>()
            )),
        ),
    ])
}

async fn create(w: &World, c: &RequestCtx, m: Record) -> Result<Record, PortError> {
    w.k.create(c, "memberships", m).await
}

fn code(r: Result<Record, PortError>) -> String {
    match r {
        Ok(_) => "created".into(),
        Err(e) => e.reason().code,
    }
}

#[tokio::test]
async fn a_coordinator_grants_roles_up_to_their_own_inside_their_scope() {
    let Some(w) = world().await else { return };
    // Allowed: a tutor of the site, a coordinator of the site (the same rank) by the network's coordinator.
    assert_eq!(
        code(create(&w, &w.site_coord, membership(w.site, "tutor", &[])).await),
        "created"
    );
    assert_eq!(
        code(
            create(
                &w,
                &w.net_coord,
                membership(w.site, "coordinator", &[w.site])
            )
            .await
        ),
        "created"
    );
    // Refused: a role above the coordinator's, a site membership managing the whole network, an unlisted role.
    assert_eq!(
        code(create(&w, &w.site_coord, membership(w.site, "manager", &[])).await),
        "membership.beyond_reach",
        "a manager seated at the coordinator's own site refused"
    );
    assert_eq!(
        code(
            create(
                &w,
                &w.site_coord,
                membership(w.site, "coordinator", &[w.t.org.net])
            )
            .await
        ),
        "field.ref_not_found",
        "a membership whose scope names a unit the coordinator cannot see refused"
    );
    assert_eq!(
        code(create(&w, &w.net_coord, membership(w.site, "night_nurse", &[])).await),
        "membership.beyond_reach",
        "an unranked role refused"
    );
    // Another site is outside the site coordinator's scope.
    assert!(
        create(&w, &w.site_coord, membership(w.other_site, "tutor", &[]))
            .await
            .is_err()
    );
    // G-PCA-9: `scope` is a list of `ref: org_unit`, so a scope unit outside the coordinator's org reach is refused by
    // the ref first (hidden = unknown), above. With a tenant set letting a coordinator see every unit, the network is
    // in view, the ref finds it and reach alone judges the scope: still refused.
    let set = format!(
        "{}\n@id(\"probe-coordinator-org-units\")\npermit (principal in Role::\"coordinator\", action == Action::\"view\", resource is OrgUnitRecord)\nwhen {{ resource.tenant == principal.tenant }};\n",
        manifest::tutoring().policies
    );
    w.k.publish_policies(&w.net_admin, &set)
        .await
        .expect("the network's admin publishes");
    assert_eq!(
        code(
            create(
                &w,
                &w.site_coord,
                membership(w.site, "coordinator", &[w.t.org.net])
            )
            .await
        ),
        "membership.beyond_reach",
        "a membership whose scope reaches beyond the coordinator's refused"
    );
}

#[tokio::test]
async fn an_update_stays_within_reach_before_and_after() {
    let Some(w) = world().await else { return };
    let tutor =
        w.k.create(
            &w.site_coord,
            "memberships",
            membership(w.site, "tutor", &[]),
        )
        .await
        .unwrap();
    let id = match tutor.get("id") {
        Some(Value::Uuid(u)) => *u,
        o => panic!("id {o:?}"),
    };
    let version = tutor.get("version").cloned().unwrap();
    let promote = Record::from([
        ("role".into(), Value::Text("manager".into())),
        ("version".into(), version.clone()),
    ]);
    let r =
        w.k.update(&w.site_coord, "memberships", RecordId(id), promote)
            .await;
    assert_eq!(
        code(r),
        "membership.beyond_reach",
        "promoting a membership above the coordinator's rank refused"
    );
    // A manager's membership at the site: the coordinator may not change it at all.
    let director = seat(
        &w.admin,
        &w.t,
        Uuid::new_v4(),
        w.site,
        "manager",
        &[w.t.org.net],
    )
    .await;
    let v: i64 = w
        .admin
        .query_one(
            "SELECT version FROM memberships WHERE id = $1",
            &[&director],
        )
        .await
        .unwrap()
        .get(0);
    let demote = Record::from([
        ("role".into(), Value::Text("tutor".into())),
        ("scope".into(), Value::Json(serde_json::json!([]))),
        ("version".into(), Value::Int(v)),
    ]);
    assert_eq!(
        code(
            w.k.update(&w.site_coord, "memberships", RecordId(director), demote)
                .await
        ),
        "membership.beyond_reach",
        "changing a membership above the coordinator's rank refused"
    );
    // Allowed on the same data: the tutor's own membership edited within reach.
    let keep = Record::from([
        ("role".into(), Value::Text("referent".into())),
        ("version".into(), version),
    ]);
    assert_eq!(
        code(
            w.k.update(&w.site_coord, "memberships", RecordId(id), keep)
                .await
        ),
        "created"
    );
}

/// A coordinator of one site who is also a tutor across the network: two memberships, two ranks, two scopes.
/// k-access-end: only the kernel's end cuts a role short. An update (or a command) that changes `ends_at` is refused,
/// so the end's checks (one's own role, the last admin) cannot be stepped around by module code or a pack that opens
/// updates of memberships on the edge.
#[tokio::test]
async fn a_plain_write_never_sets_a_roles_end() {
    let Some(w) = world().await else { return };
    let tutor = create(&w, &w.site_coord, membership(w.site, "tutor", &[]))
        .await
        .unwrap();
    let Some(Value::Uuid(id)) = tutor.get("id").cloned() else {
        panic!("{tutor:?}")
    };
    let end = Record::from([
        (
            "ends_at".into(),
            Value::Time(chrono::DateTime::from_timestamp(NOW, 0).unwrap()),
        ),
        ("version".into(), tutor.get("version").cloned().unwrap()),
    ]);
    assert_eq!(
        code(
            w.k.update(&w.site_coord, "memberships", RecordId(id), end)
                .await
        ),
        "field.not_updatable",
        "a plain update never sets a role's end"
    );
}

async fn two_hats(w: &World) -> (RequestCtx, Uuid) {
    let u = Uuid::new_v4();
    let own = seat(&w.admin, &w.t, u, w.site, "coordinator", &[w.site]).await;
    seat(&w.admin, &w.t, u, w.t.org.net, "tutor", &[w.t.org.net]).await;
    (ctx(w.t.id, u), own)
}

#[tokio::test]
async fn rank_and_scope_come_from_one_membership() {
    let Some(w) = world().await else { return };
    let (c, own) = two_hats(&w).await;
    // Allowed on the same data: what the coordinator membership alone reaches.
    assert_eq!(
        code(create(&w, &c, membership(w.site, "tutor", &[])).await),
        "created"
    );
    // The coordinator's rank with the tutor's network scope: refused. G-PCA2-9b: the network unit is outside the
    // coordinator membership's org reach, so `ref: org_unit` answers first, as for a unit nobody holds (hidden =
    // unknown, policies.cedar "Org reach"); it was membership.beyond_reach. The update below still meets reach.
    let at_net = "SELECT count(*) FROM memberships WHERE tenant_id = $1 AND org_unit_id = $2 AND role = 'coordinator'";
    let before: i64 = w
        .admin
        .query_one(at_net, &[&w.t.id.0, &w.t.org.net])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        code(
            create(
                &w,
                &c,
                membership(w.t.org.net, "coordinator", &[w.t.org.net])
            )
            .await
        ),
        "field.ref_not_found",
        "one membership's rank with another's scope refused on create"
    );
    let after: i64 = w
        .admin
        .query_one(at_net, &[&w.t.id.0, &w.t.org.net])
        .await
        .unwrap()
        .get(0);
    assert_eq!(after, before, "the refused create wrote no membership");
    // The same rank-and-scope mix at a unit the coordinator sees (their own site): G-PCA-9, its scope names the
    // network, outside the coordinator membership's org reach, so `ref: org_unit` on scope answers first (hidden =
    // unknown); it was membership.beyond_reach. The probe with every unit in view, at the end, meets reach.
    assert_eq!(
        code(create(&w, &c, membership(w.site, "coordinator", &[w.t.org.net])).await),
        "field.ref_not_found",
        "one membership's rank with another's scope refused on create, at a unit in reach"
    );
    // Cedar allows it (the union of scopes holds the other site); only the tutor membership manages that site.
    // G-PCA2-9b: that site is outside the coordinator membership's org reach, so `ref: org_unit` answers first (hidden
    // = unknown); it was membership.beyond_reach.
    let at_other = "SELECT count(*) FROM memberships WHERE tenant_id = $1 AND org_unit_id = $2 AND role = 'coordinator'";
    let before: i64 = w
        .admin
        .query_one(at_other, &[&w.t.id.0, &w.other_site])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        code(create(&w, &c, membership(w.other_site, "coordinator", &[])).await),
        "field.ref_not_found",
        "a unit only a lower-ranked membership manages refused"
    );
    let after: i64 = w
        .admin
        .query_one(at_other, &[&w.t.id.0, &w.other_site])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        after, before,
        "the refused create at the other site wrote no membership"
    );
    // Self-promotion: the writer's own site membership widened to the network.
    let v: i64 = w
        .admin
        .query_one("SELECT version FROM memberships WHERE id = $1", &[&own])
        .await
        .unwrap()
        .get(0);
    let widen = Record::from([
        (
            "scope".into(),
            Value::Json(serde_json::json!([w.t.org.net.to_string()])),
        ),
        ("version".into(), Value::Int(v)),
    ]);
    // G-PCA-9: the network is outside the coordinator membership's org reach, so `ref: org_unit` on scope answers
    // first (hidden = unknown); it was membership.self_grant. The probe with every unit in view, at the end, meets it.
    assert_eq!(
        code(w.k.update(&c, "memberships", RecordId(own), widen).await),
        "field.ref_not_found",
        "self-promotion through another membership's scope refused"
    );
    // G-PCA2-9b: with a tenant set letting a tutor see every unit, the other site is in the writer's view, so the ref
    // finds it and reach alone judges the unit: still refused (only the tutor membership manages it).
    let set = format!(
        "{}\n@id(\"probe-tutor-org-units\")\npermit (principal in Role::\"tutor\", action == Action::\"view\", resource is OrgUnitRecord)\nwhen {{ resource.tenant == principal.tenant }};\n",
        manifest::tutoring().policies
    );
    w.k.publish_policies(&w.net_admin, &set)
        .await
        .expect("the network's admin publishes");
    assert_eq!(
        code(create(&w, &c, membership(w.other_site, "coordinator", &[])).await),
        "membership.beyond_reach",
        "a unit in view that only a lower-ranked membership manages refused"
    );
    assert_eq!(
        code(create(&w, &c, membership(w.site, "coordinator", &[w.t.org.net])).await),
        "membership.beyond_reach",
        "one membership's rank with another's scope refused, every unit in view"
    );
    let v: i64 = w
        .admin
        .query_one("SELECT version FROM memberships WHERE id = $1", &[&own])
        .await
        .unwrap()
        .get(0);
    let widen = Record::from([
        (
            "scope".into(),
            Value::Json(serde_json::json!([w.t.org.net.to_string()])),
        ),
        ("version".into(), Value::Int(v)),
    ]);
    assert_eq!(
        code(w.k.update(&c, "memberships", RecordId(own), widen).await),
        "membership.self_grant",
        "self-promotion through another membership's scope refused, every unit in view"
    );
}

#[tokio::test]
async fn a_command_on_a_membership_stays_within_reach() {
    let Some(w) = world().await else { return };
    // A pack whose memberships move by command (tutoring has none today): role as the lifecycle field.
    const MEMBERSHIP: &str = "packs/tutoring/blueprints/membership.yaml";
    let m = super::commands::pack_with(&[
        (
            MEMBERSHIP,
            "access:\n  entity_type: Membership",
            "lifecycle:\n  field: role\n  initial: tutor\n  states:\n    - { id: tutor, label: field.membership.role }\n    - { id: coordinator, label: field.membership.role }\n    - { id: manager, label: field.membership.role }\n  transitions: []\ncommands:\n  appoint: { label: field.membership.role, from: [tutor], to: coordinator, by: [user] }\n  promote: { label: field.membership.role, from: [tutor], to: manager, by: [user] }\n  hand_over: { label: field.membership.role, from: [coordinator], to: tutor, by: [user] }\n  step_down: { label: field.membership.role, from: [manager], to: tutor, by: [user] }\naccess:\n  entity_type: Membership",
        ),
        (
            MEMBERSHIP,
            "fields: [actor_id, org_unit_id, role, scope, children, groups, areas, annual_goal]",
            "fields: [actor_id, org_unit_id, scope, children, groups, areas, annual_goal]",
        ),
    ]);
    let k =
        w.db.kernel_for(Arc::new(StaticDirectory::default()), NOW, m)
            .roles_from_tenant_data()
            .unwrap();
    let tutor = seat(&w.admin, &w.t, Uuid::new_v4(), w.site, "tutor", &[]).await;
    let peer = seat(&w.admin, &w.t, Uuid::new_v4(), w.site, "coordinator", &[]).await;
    let run = |id: Uuid, name: &'static str| {
        k.command(
            &w.site_coord,
            "memberships",
            RecordId(id),
            name,
            Record::new(),
            Record::new(),
        )
    };
    assert_eq!(
        code(run(tutor, "promote").await),
        "membership.beyond_reach",
        "a command promoting above the writer's rank refused"
    );
    assert_eq!(code(run(peer, "hand_over").await), "created");
    // A manager seated at the coordinator's site stepped down to tutor: the result would be within reach, the
    // membership as it stands is not (refused by the before check alone).
    let manager = seat(&w.admin, &w.t, Uuid::new_v4(), w.site, "manager", &[]).await;
    assert_eq!(
        code(run(manager, "step_down").await),
        "membership.beyond_reach",
        "a command on a membership above the writer's rank refused"
    );
}

#[tokio::test]
async fn a_role_order_listing_a_role_twice_stops_the_kernel() {
    let Some(w) = world().await else { return };
    let m = super::commands::pack_with(&[(
        "packs/tutoring/config.yaml",
        "access.role_order: [learner, parent, tutor,",
        "access.role_order: [learner, parent, tutor, learner,",
    )]);
    let r =
        w.db.kernel_for(Arc::new(StaticDirectory::default()), NOW, m)
            .roles_from_tenant_data();
    assert!(r.is_err(), "a duplicate role in the order refused at load");
}

fn guardian(unit: Uuid, children: &[Uuid]) -> Record {
    let mut m = membership(unit, "parent", &[]);
    m.insert(
        "children".into(),
        Value::Json(serde_json::json!(
            children.iter().map(|u| u.to_string()).collect::<Vec<_>>()
        )),
    );
    m
}

#[tokio::test]
async fn guardian_authority_only_over_children_the_writer_manages() {
    let Some(w) = world().await else { return };
    // A learner of the site, a learner of another site, and a child the agency does not know.
    let (here, there, unknown) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    seat(&w.admin, &w.t, here, w.site, "learner", &[]).await;
    seat(&w.admin, &w.t, there, w.other_site, "learner", &[]).await;
    let ok = create(&w, &w.site_coord, guardian(w.site, &[here])).await;
    assert_eq!(code(ok.clone()), "created");
    assert_eq!(
        code(create(&w, &w.site_coord, guardian(w.site, &[here, there])).await),
        "membership.beyond_reach",
        "a guardian over a child outside the writer's scope refused"
    );
    assert_eq!(
        code(create(&w, &w.site_coord, guardian(w.site, &[unknown])).await),
        "membership.beyond_reach",
        "a child unknown to the agency refused"
    );
    // A learner of the site who is the beneficiary of another site's session: no guardian membership over them.
    let visiting = Uuid::new_v4();
    seat(&w.admin, &w.t, visiting, w.site, "learner", &[]).await;
    insert_occ(
        &w.admin,
        "public",
        w.t.id,
        &Occ {
            site: w.other_site,
            provider: Uuid::new_v4(),
            beneficiary: visiting,
            substitute: None,
            status: "planned",
            starts_at: NOW + 3600,
        },
    )
    .await;
    assert_eq!(
        code(create(&w, &w.site_coord, guardian(w.site, &[visiting])).await),
        "membership.beyond_reach",
        "a guardian over a child named on another site's records refused"
    );
    // Adding an outside child to an existing guardian membership.
    let rec = ok.unwrap();
    let id = match rec.get("id") {
        Some(Value::Uuid(u)) => *u,
        o => panic!("id {o:?}"),
    };
    let add = Record::from([
        (
            "children".into(),
            Value::Json(serde_json::json!([here.to_string(), there.to_string()])),
        ),
        ("version".into(), rec.get("version").cloned().unwrap()),
    ]);
    assert_eq!(
        code(
            w.k.update(&w.site_coord, "memberships", RecordId(id), add)
                .await
        ),
        "membership.beyond_reach",
        "adding a child outside the writer's scope refused"
    );
}

#[tokio::test]
async fn only_a_tenant_wide_admin_publishes_policies_and_no_policy_names_a_person() {
    let Some(w) = world().await else { return };
    // The pack's whole policy text (policies.cedar, then access/policies.d in file-name order).
    let source: &'static str = manifest::tutoring().policies.as_str();
    async fn publish(w: &World, c: &RequestCtx, src: String) -> String {
        w.k.publish_policies(c, &src)
            .await
            .map(|v| format!("published v{v}"))
            .unwrap_or_else(|e| e.reason().code)
    }
    // The admin role (`admin.roles`) is the manager: both coordinators hold it too.
    seat(
        &w.admin,
        &w.t,
        w.site_coord.actor.0,
        w.site,
        "manager",
        &[w.site],
    )
    .await;
    let (nc, net) = (w.net_coord.actor.0, w.t.org.net);
    seat(&w.admin, &w.t, nc, net, "manager", &[net]).await;
    // A coordinator of one site holds the admin role but manages one site: refused.
    assert_eq!(
        publish(&w, &w.site_coord, source.to_string()).await,
        "access.not_admin",
        "a site coordinator publishing policies for the tenant refused"
    );
    // The network's coordinator manages every unit: allowed.
    assert_eq!(
        publish(&w, &w.net_coord, source.to_string()).await,
        "published v1"
    );
    // One membership, never the union, and only an admin role: a site coordinator who is also a tutor scoped to
    // the root, and a coordinator of every region (two memberships) without the root, are both refused.
    let (two_hats, regions) = (Uuid::new_v4(), Uuid::new_v4());
    seat(&w.admin, &w.t, two_hats, w.site, "coordinator", &[w.site]).await;
    seat(&w.admin, &w.t, two_hats, w.site, "manager", &[w.site]).await;
    seat(
        &w.admin,
        &w.t,
        two_hats,
        w.t.org.net,
        "tutor",
        &[w.t.org.net],
    )
    .await;
    let (first, rest) = w.t.org.regions.split_at(1);
    seat(&w.admin, &w.t, regions, first[0], "coordinator", first).await;
    seat(&w.admin, &w.t, regions, rest[0], "coordinator", rest).await;
    seat(&w.admin, &w.t, regions, first[0], "manager", first).await;
    seat(&w.admin, &w.t, regions, rest[0], "manager", rest).await;
    for (who, name) in [
        (
            two_hats,
            "a coordinator whose root scope comes from a tutor membership",
        ),
        (
            regions,
            "coordinator memberships that cover every region but not the root",
        ),
    ] {
        assert_eq!(
            publish(&w, &ctx(w.t.id, who), source.to_string()).await,
            "access.not_admin",
            "{name} refused"
        );
    }
    // Publishing while acting for someone else (a delegation lets the coordinator act for them): refused.
    let subject = Uuid::new_v4();
    w.admin
        .execute(
            "INSERT INTO delegations (tenant_id, id, actor_id, subject_id, org_unit_id) VALUES ($1, $2, $3, $4, $5)",
            &[&w.t.id.0, &Uuid::new_v4(), &w.net_coord.actor.0, &subject, &w.t.org.net],
        )
        .await
        .unwrap();
    let mut acting = w.net_coord;
    acting.subject = kernel_api::ActorId(subject);
    assert_eq!(
        publish(&w, &acting, source.to_string()).await,
        "access.not_admin",
        "publishing while acting for someone else refused"
    );
    // A policy naming a person by id: refused, whatever the spacing.
    let named = format!(
        "{source}\npermit (principal == User :: \"{}\", action, resource);\n",
        Uuid::new_v4()
    );
    assert_eq!(
        publish(&w, &w.net_coord, named).await,
        "access.policy_invalid",
        "a policy naming a person by id refused"
    );
    // Comments cannot hide one (Cedar skips them between tokens), nor can a set, a record or a namespace.
    let id = Uuid::new_v4();
    for (form, name) in [
        (
            format!("permit (principal == User // x\n  :: \"{id}\", action, resource);"),
            "a comment before ::",
        ),
        (
            format!("permit (principal == User :: // x\n\"{id}\", action, resource);"),
            "a comment after ::",
        ),
        (
            format!(
                "permit (principal, action, resource) when {{ [User::\"{id}\"].contains(principal) }};"
            ),
            "a literal inside a set",
        ),
        (
            format!(
                "permit (principal, action, resource) when {{ {{ who: User::\"{id}\" }}.who == principal }};"
            ),
            "a literal inside a record",
        ),
        (
            format!("permit (principal == Agency::User::\"{id}\", action, resource);"),
            "a namespaced person type",
        ),
    ] {
        assert_eq!(
            publish(&w, &w.net_coord, format!("{source}\n{form}\n")).await,
            "access.policy_invalid",
            "{name} refused"
        );
    }
}

#[tokio::test]
async fn narrowing_a_guardian_over_a_child_named_elsewhere_needs_full_reach() {
    let Some(w) = world().await else { return };
    // A learner of the site who is the beneficiary of another site's session.
    let visiting = Uuid::new_v4();
    seat(&w.admin, &w.t, visiting, w.site, "learner", &[]).await;
    insert_occ(
        &w.admin,
        "public",
        w.t.id,
        &Occ {
            site: w.other_site,
            provider: Uuid::new_v4(),
            beneficiary: visiting,
            substitute: None,
            status: "planned",
            starts_at: NOW + 3600,
        },
    )
    .await;
    // A guardian membership of the site over that learner (made before the rule, forced here).
    let gid = Uuid::new_v4();
    w.admin
        .execute(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, children) VALUES ($1, $2, $3, $4, 'parent', $5)",
            &[&w.t.id.0, &gid, &Uuid::new_v4(), &w.site, &serde_json::json!([visiting.to_string()])],
        )
        .await
        .unwrap();
    async fn drop_children(w: &World, c: &RequestCtx, id: Uuid) -> String {
        let v: i64 = w
            .admin
            .query_one("SELECT version FROM memberships WHERE id = $1", &[&id])
            .await
            .unwrap()
            .get(0);
        let change = Record::from([
            ("children".into(), Value::Json(serde_json::json!([]))),
            ("version".into(), Value::Int(v)),
        ]);
        code(w.k.update(c, "memberships", RecordId(id), change).await)
    }
    // The site's coordinator cannot even narrow it: a narrowing would let them clear the way to invite the
    // guardian (lesson reach-4).
    assert_eq!(
        drop_children(&w, &w.site_coord, gid).await,
        "membership.beyond_reach",
        "a site coordinator removing a child named elsewhere refused"
    );
    // The network's coordinator, whose reach covers the other site's records, can.
    assert_eq!(
        drop_children(&w, &w.net_coord, gid).await,
        "created",
        "a coordinator with full reach removes the child"
    );
}

/// Reach side effect of the self profile's `actor` attribute (D1, G6): an individual linked to a person is a record
/// naming them (an access attribute of type `User`), so a guardian membership over that person is narrowed only by
/// someone whose reach covers the individual's site, as for a session naming them. Without the individual the site's
/// coordinator narrows it; with an individual of another site naming the child, the site's coordinator is refused.
#[tokio::test]
async fn an_individual_naming_a_child_counts_for_guardian_reach() {
    let Some(w) = world().await else { return };
    let kid = Uuid::new_v4();
    seat(&w.admin, &w.t, kid, w.site, "learner", &[]).await;
    let guardian = |id: Uuid| {
        let w = &w;
        async move {
            w.admin
                .execute(
                    "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, children) VALUES ($1, $2, $3, $4, 'parent', $5)",
                    &[&w.t.id.0, &id, &Uuid::new_v4(), &w.site, &serde_json::json!([kid.to_string()])],
                )
                .await
                .unwrap();
        }
    };
    async fn drop_children(w: &World, c: &RequestCtx, id: Uuid) -> String {
        let v: i64 = w
            .admin
            .query_one("SELECT version FROM memberships WHERE id = $1", &[&id])
            .await
            .unwrap()
            .get(0);
        let change = Record::from([
            ("children".into(), Value::Json(serde_json::json!([]))),
            ("version".into(), Value::Int(v)),
        ]);
        code(w.k.update(c, "memberships", RecordId(id), change).await)
    }
    let (g1, g2) = (Uuid::new_v4(), Uuid::new_v4());
    guardian(g1).await;
    assert_eq!(
        drop_children(&w, &w.site_coord, g1).await,
        "created",
        "nothing names the child outside the site"
    );
    w.admin
        .execute(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id) VALUES ($1, $2, $3, 'Kit', 'Bee', 'learner', $4)",
            &[&w.t.id.0, &Uuid::new_v4(), &w.other_site, &kid],
        )
        .await
        .unwrap();
    guardian(g2).await;
    assert_eq!(
        drop_children(&w, &w.site_coord, g2).await,
        "membership.beyond_reach",
        "an individual of another site names the child"
    );
}

/// A tenant value holds for every org unit: only a tenant-wide admin sets one (fix/settings-tenant-wide), like
/// publishing policies. A site coordinator sets values for their units only.
#[tokio::test]
async fn only_a_tenant_wide_admin_sets_a_tenant_value() {
    let Some(w) = world().await else { return };
    let set = |c: RequestCtx| {
        let k = &w.k;
        async move {
            k.set_tenant_setting(&c, "tenant.time_zone", serde_json::json!("Europe/Paris"))
                .await
                .map(|()| "set".to_string())
                .unwrap_or_else(|e| e.reason().code)
        }
    };
    // The admin role (`admin.roles`) is the manager: both coordinators hold it too.
    seat(
        &w.admin,
        &w.t,
        w.site_coord.actor.0,
        w.site,
        "manager",
        &[w.site],
    )
    .await;
    let (nc, net) = (w.net_coord.actor.0, w.t.org.net);
    seat(&w.admin, &w.t, nc, net, "manager", &[net]).await;
    assert_eq!(
        set(w.site_coord).await,
        "access.not_admin",
        "a site coordinator setting a tenant value refused"
    );
    assert_eq!(set(w.net_coord).await, "set");
}

/// Tenant-wide means one admin membership whose scope covers every root: in a forest, one membership per root is
/// not tenant-wide (no union), one membership over both roots is; and a membership with an empty scope manages
/// nothing, even in a tenant with no org units yet (where "no unit outside" would hold vacuously).
#[tokio::test]
async fn tenant_wide_needs_one_membership_over_every_root() {
    let Some(w) = world().await else { return };
    // The pack's whole policy text (policies.cedar, then access/policies.d in file-name order).
    let source: &'static str = manifest::tutoring().policies.as_str();
    let publish = |c: RequestCtx| {
        let k = &w.k;
        async move {
            k.publish_policies(&c, source)
                .await
                .map(|v| format!("published v{v}"))
                .unwrap_or_else(|e| e.reason().code)
        }
    };
    // A tenant without org units: an admin membership with an empty scope is not tenant-wide.
    let bare = kernel_api::TenantId(Uuid::new_v4());
    add_tenant(&w.admin, bare.0, "shared", None, None).await;
    let nobody = Uuid::new_v4();
    // The admin role (`admin.roles`) is the manager: each admin here holds it beside the coordinator role.
    for role in ["coordinator", "manager"] {
        w.admin
            .execute(
                "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) VALUES ($1, $2, $3, $4, $5, '[]')",
                &[&bare.0, &Uuid::new_v4(), &nobody, &Uuid::new_v4(), &role],
            )
            .await
            .unwrap();
    }
    assert_eq!(
        publish(ctx(bare, nobody)).await,
        "access.not_admin",
        "an admin membership with an empty scope refused"
    );
    // A forest of two roots.
    let forest = kernel_api::TenantId(Uuid::new_v4());
    add_tenant(&w.admin, forest.0, "shared", None, None).await;
    let (r1, r2) = (Uuid::new_v4(), Uuid::new_v4());
    for r in [r1, r2] {
        w.admin
            .execute(
                "INSERT INTO org_closure (tenant_id, ancestor, descendant) VALUES ($1, $2, $2)",
                &[&forest.0, &r],
            )
            .await
            .unwrap();
    }
    let (two, one) = (Uuid::new_v4(), Uuid::new_v4());
    for (actor, unit, scope) in [
        (two, r1, vec![r1]),
        (two, r2, vec![r2]),
        (one, r1, vec![r1, r2]),
    ] {
        let scope = serde_json::json!(scope.iter().map(|u| u.to_string()).collect::<Vec<_>>());
        for role in ["coordinator", "manager"] {
            w.admin
                .execute(
                    "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) VALUES ($1, $2, $3, $4, $5, $6)",
                    &[&forest.0, &Uuid::new_v4(), &actor, &unit, &role, &scope],
                )
                .await
                .unwrap();
        }
    }
    assert_eq!(
        publish(ctx(forest, two)).await,
        "access.not_admin",
        "one admin membership per root refused"
    );
    assert_eq!(publish(ctx(forest, one)).await, "published v1");
}

/// A list of references keeps what the record holds (ADR 035), but a membership's scope is a grant: writing it back
/// unchanged with another role, or shortened, is judged on the whole row.
#[tokio::test]
async fn a_scope_kept_as_it_was_still_answers_to_reach() {
    let Some(w) = world().await else { return };
    let tutor = Uuid::new_v4();
    let both = [w.site, w.other_site];
    let id = seat(&w.admin, &w.t, tutor, w.site, "tutor", &both).await;
    for scope in [vec![w.site, w.other_site], vec![w.other_site, w.site]] {
        let scope: Vec<String> = scope.iter().map(Uuid::to_string).collect();
        let change = Record::from([
            ("role".into(), Value::Text("coordinator".into())),
            ("version".into(), Value::Int(1)),
            ("scope".into(), Value::Json(serde_json::json!(scope))),
        ]);
        let r =
            w.k.update(&w.site_coord, "memberships", RecordId(id), change);
        assert_eq!(code(r.await), "membership.beyond_reach");
    }
}

/// The rank wall on its own (REV, kd4 #21 follow-up). In the pack, every role above a coordinator's is also one not
/// limited to a unit (a manager), so the tenant-wide guard refuses it first and a lost rank check went unseen. Here the
/// role order of a pack variant ranks `referent` above `coordinator`: a site coordinator, whom the policies let create
/// any membership in their scope, grants a referent at their own site, and only the rank refuses it. Each refusal
/// follows an allowed grant on the same data (a tutor there).
#[tokio::test]
async fn the_rank_alone_refuses_a_role_above_the_granter_s() {
    let Some(w) = world().await else { return };
    let m = super::commands::pack_with(&[(
        "packs/tutoring/config.yaml",
        "access.role_order: [learner, parent, tutor, referent, remote_coordinator, coordinator, manager]",
        "access.role_order: [learner, parent, tutor, remote_coordinator, coordinator, referent, manager]",
    )]);
    let k =
        w.db.kernel_for(Arc::new(StaticDirectory::default()), NOW, m)
            .roles_from_tenant_data()
            .unwrap();
    let grant = |role: &str| k.create(&w.site_coord, "memberships", membership(w.site, role, &[]));
    assert_eq!(
        code(grant("tutor").await),
        "created",
        "a coordinator grants a tutor at their own site"
    );
    assert_eq!(
        code(grant("referent").await),
        "membership.beyond_reach",
        "a role ranked above the coordinator's, at their own site, refused"
    );
}

/// Sets a membership's end, `secs` from the kernel clock's now (negative: already ended).
async fn end_in(w: &World, id: Uuid, secs: i64) {
    w.admin
        .execute(
            "UPDATE memberships SET ends_at = to_timestamp($3) WHERE tenant_id = $1 AND id = $2",
            &[&w.t.id.0, &id, &((NOW + secs) as f64)],
        )
        .await
        .unwrap();
}

/// An ended role reaches nothing, while a live one beside it still passes the policy (k-access-end): the granter's
/// memberships, the children a guardian may be given and the members a caller sees read live roles only. Each case
/// is also run with the end an hour ahead, where it is allowed.
#[tokio::test]
async fn an_ended_role_reaches_nothing_beside_a_live_one() {
    let Some(w) = world().await else { return };
    for (secs, when) in [(-3600, "ended"), (3600, "ending in an hour")] {
        let allowed = secs > 0;
        // A site coordinator whose second role, manager of the site, has ended: no manager granted there.
        let u = Uuid::new_v4();
        seat(&w.admin, &w.t, u, w.site, "coordinator", &[w.site]).await;
        let second = seat(&w.admin, &w.t, u, w.site, "manager", &[w.site]).await;
        end_in(&w, second, secs).await;
        assert_eq!(
            code(create(&w, &ctx(w.t.id, u), membership(w.site, "manager", &[])).await),
            if allowed {
                "created"
            } else {
                "membership.beyond_reach"
            },
            "a granter whose manager role is {when} grants a manager"
        );
        // A child whose only role has ended: no guardian over them.
        let child = Uuid::new_v4();
        let only = seat(&w.admin, &w.t, child, w.site, "learner", &[]).await;
        end_in(&w, only, secs).await;
        assert_eq!(
            code(create(&w, &w.site_coord, guardian(w.site, &[child])).await),
            if allowed {
                "created"
            } else {
                "membership.beyond_reach"
            },
            "a guardian over a child whose only role is {when}"
        );
        // A person whose only role has ended is no member the caller sees.
        let gone = Uuid::new_v4();
        let only = seat(&w.admin, &w.t, gone, w.site, "tutor", &[]).await;
        end_in(&w, only, secs).await;
        assert_eq!(
            w.k.visible_members(&w.net_coord, &[gone])
                .await
                .unwrap()
                .len(),
            usize::from(allowed),
            "a person whose only role is {when} is a visible member"
        );
    }
    // A site coordinator whose second role, coordinator of the network, has ended publishes no policies (last: a
    // publish changes the tenant's policies).
    let source: &'static str = manifest::tutoring().policies.as_str();
    for (secs, when, expect) in [
        (-3600, "ended", "access.not_admin"),
        (3600, "ending in an hour", "published v1"),
    ] {
        let u = Uuid::new_v4();
        seat(&w.admin, &w.t, u, w.site, "coordinator", &[w.site]).await;
        let net = seat(
            &w.admin,
            &w.t,
            u,
            w.t.org.net,
            "coordinator",
            &[w.t.org.net],
        )
        .await;
        end_in(&w, net, secs).await;
        let net_admin = seat(&w.admin, &w.t, u, w.t.org.net, "manager", &[w.t.org.net]).await;
        end_in(&w, net_admin, secs).await;
        assert_eq!(
            w.k.publish_policies(&ctx(w.t.id, u), source)
                .await
                .map(|v| format!("published v{v}"))
                .unwrap_or_else(|e| e.reason().code),
            expect,
            "a coordinator whose network role is {when} publishes the agency's policies"
        );
    }
}

/// A role lost with a person's record (`access.person_status`) reaches nothing, while another role of theirs still
/// passes the policy (k-closed-role-reach): what a member hands out, delegates and changes for the whole tenant reads
/// open roles only. The agency lets tutors do all three here, so only the reach stands in the way; each case is also
/// run with the record active, where it is allowed.
#[tokio::test]
async fn a_closed_role_reaches_nothing_beside_an_open_one() {
    let Some(w) = world().await else { return };
    let source = format!(
        "{}\n@id(\"tutors-grant\")\npermit (principal in Role::\"tutor\", action in [Action::\"view\", Action::\"create\"], resource is Membership)\nwhen {{ resource.tenant == principal.tenant && resource.org_unit in Role::\"tutor\".scope }};\n\
         @id(\"tutors-delegate\")\npermit (principal in Role::\"tutor\", action in [Action::\"view\", Action::\"create\"], resource is Delegation)\nwhen {{ resource.tenant == principal.tenant && resource.org_unit in Role::\"tutor\".scope }};\n\
         @id(\"tutors-see-units\")\npermit (principal in Role::\"tutor\", action == Action::\"view\", resource is OrgUnitRecord)\nwhen {{ resource.tenant == principal.tenant }};\n\
         @id(\"tutors-set\")\npermit (principal in Role::\"tutor\", action in [Action::\"view\", Action::\"edit\"], resource is Settings)\nwhen {{ resource.tenant == principal.tenant }};\n",
        manifest::tutoring().policies
    );
    w.k.publish_policies(&w.net_admin, &source)
        .await
        .expect("published");
    for status in ["active", "suspended", "archived"] {
        let open = status == "active";
        let expect = |refused: &'static str| if open { "created" } else { refused };
        // The network's coordinator, a tutor of one site too; their staff record is the one that closes.
        let u = Uuid::new_v4();
        seat(
            &w.admin,
            &w.t,
            u,
            w.t.org.net,
            "coordinator",
            &[w.t.org.net],
        )
        .await;
        seat(&w.admin, &w.t, u, w.t.org.net, "manager", &[w.t.org.net]).await;
        seat(&w.admin, &w.t, u, w.site, "tutor", &[w.site]).await;
        w.admin
            .execute(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, status) VALUES ($1, $2, $3, 'Kit', 'Bee', 'staff', $4, $5)",
                &[&w.t.id.0, &Uuid::new_v4(), &w.site, &u, &status],
            )
            .await
            .unwrap();
        let c = ctx(w.t.id, u);
        assert_eq!(
            code(create(&w, &c, membership(w.site, "referent", &[])).await),
            expect("membership.beyond_reach"),
            "A CLOSED ROLE GRANTS: a coordinator's record is {status}"
        );
        // What the open role reaches is theirs to give still.
        assert_eq!(
            code(create(&w, &c, membership(w.site, "learner", &[])).await),
            "created",
            "the open role grants, the staff record {status}"
        );
        let subject = Uuid::new_v4();
        seat(&w.admin, &w.t, subject, w.site, "referent", &[]).await;
        let delegation = Record::from([
            ("actor_id".into(), Value::Uuid(u)),
            ("subject_id".into(), Value::Uuid(subject)),
            ("org_unit_id".into(), Value::Uuid(w.site)),
        ]);
        assert_eq!(
            code(w.k.create(&c, "delegations", delegation).await),
            expect("membership.beyond_reach"),
            "A CLOSED ROLE DELEGATES: a coordinator's record is {status}"
        );
        assert_eq!(
            w.k.set_tenant_setting(&c, "tenant.time_zone", serde_json::json!("Europe/Paris"))
                .await
                .map(|()| "created".to_string())
                .unwrap_or_else(|e| e.reason().code),
            expect("access.not_admin"),
            "A CLOSED ROLE SETS a value for the whole tenant: a coordinator's record is {status}"
        );
    }
}
