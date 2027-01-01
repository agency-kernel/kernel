//! Reach follow-ups (kernel#21 review): guardian authority (`children`) on every membership door. Every change is
//! judged before and after in full, a narrowing too (lesson reach-4: a narrowing skip lets a site coordinator clear a
//! guardian's children and capture their identity by invitation); a
//! child counts as inside the writer's scope only when every membership of theirs is (any seat outside refuses), a
//! sub-unit counts through the org closure; rank and scope never come from two writer memberships, with children too;
//! the command door judges children like the update door; and a membership lists at most
//! `records.membership_children_max` children. Positive cases first on the same data (GQ1).
use std::sync::Arc;

use kernel_api::{PortError, Record, RecordId, Records, RequestCtx, Value};
use tokio_postgres::Client;
use uuid::Uuid;

use super::commands::pack_with;
use super::fixtures::*;
use super::harness::TestDb;
use crate::{Kernel, StaticDirectory};

const MEMBERSHIP: &str = "packs/tutoring/blueprints/membership.yaml";
const CONFIG: &str = "packs/tutoring/config.yaml";

struct World {
    db: TestDb,
    admin: Client,
    k: Kernel,
    t: TenantFx,
    /// Site A (the writer's), site B, and site A's region.
    site: Uuid,
    other: Uuid,
    region: Uuid,
    coord: RequestCtx,
}

fn ids(v: &[Uuid]) -> serde_json::Value {
    serde_json::json!(v.iter().map(|u| u.to_string()).collect::<Vec<_>>())
}

async fn seat(
    admin: &Client,
    t: &TenantFx,
    actor: Uuid,
    unit: Uuid,
    role: &str,
    scope: &[Uuid],
    children: &[Uuid],
) -> Uuid {
    let id = Uuid::new_v4();
    admin
        .execute(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope, children) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
            &[
                &t.id.0,
                &id,
                &actor,
                &unit,
                &role,
                &ids(scope),
                &ids(children),
            ],
        )
        .await
        .unwrap();
    id
}

/// A person seated as a learner at `unit` (a child the agency knows).
async fn child(admin: &Client, t: &TenantFx, unit: Uuid) -> Uuid {
    let c = Uuid::new_v4();
    seat(admin, t, c, unit, "learner", &[], &[]).await;
    c
}

fn membership(unit: Uuid, role: &str, children: &[Uuid]) -> Record {
    Record::from([
        ("actor_id".into(), Value::Uuid(Uuid::new_v4())),
        ("org_unit_id".into(), Value::Uuid(unit)),
        ("role".into(), Value::Text(role.into())),
        ("scope".into(), Value::Json(serde_json::json!([]))),
        ("children".into(), Value::Json(ids(children))),
    ])
}

fn code<T>(r: Result<T, PortError>) -> String {
    r.map_or_else(|e| e.reason().code, |_| "ok".into())
}

async fn world_on(m: Option<&'static manifest::Manifest>) -> Option<World> {
    let db = TestDb::new().await?;
    let admin = db.admin().await;
    let t = seed_tenant(&admin, "public").await;
    add_tenant(&admin, t.id.0, "shared", None, None).await;
    let (site, other, region) = (t.org.sites[0][0], t.org.sites[1][0], t.org.regions[0]);
    let c = Uuid::new_v4();
    seat(&admin, &t, c, site, "coordinator", &[site], &[]).await;
    let dir = Arc::new(StaticDirectory::default());
    let k = match m {
        Some(m) => db.kernel_for(dir, NOW, m),
        None => db.kernel(dir, NOW, 4, &[]),
    }
    .roles_from_tenant_data()
    .unwrap();
    Some(World {
        coord: ctx(t.id, c),
        db,
        admin,
        k,
        t,
        site,
        other,
        region,
    })
}

impl World {
    /// A session at `site` for `beneficiary` (a record naming the child there).
    async fn session_for(&self, site: Uuid, beneficiary: Uuid) {
        insert_occ(
            &self.admin,
            "public",
            self.t.id,
            &Occ {
                site,
                provider: self.t.tutors[0],
                beneficiary,
                substitute: None,
                status: "planned",
                starts_at: NOW + 3600,
            },
        )
        .await;
    }

    async fn set_children(&self, by: &RequestCtx, id: Uuid, fields: Record) -> String {
        let v = version_of(&self.admin, "memberships", id).await;
        code(
            self.k
                .update(by, "memberships", RecordId(id), at_version(fields, v))
                .await,
        )
    }
}

/// A parent seated at site A over two children, one of whom has since been named on a session at site B: the site
/// coordinator changes nothing of that row, neither a widening (one more child), nor a change of role, nor (reach-4)
/// a narrowing that removes the child named elsewhere; the row before is judged in full. The positive case: the
/// same coordinator updates a parent row whose children are all inside.
#[tokio::test]
async fn a_guardian_over_a_child_named_elsewhere_is_judged_in_full_on_every_change() {
    let Some(w) = world_on(None).await else {
        return;
    };
    let (c1, c2, c3) = (
        child(&w.admin, &w.t, w.site).await,
        child(&w.admin, &w.t, w.site).await,
        child(&w.admin, &w.t, w.site).await,
    );
    let kids = [c1, c2];
    let mut rows = vec![];
    for _ in 0..3 {
        rows.push(seat(&w.admin, &w.t, Uuid::new_v4(), w.site, "parent", &[], &kids).await);
    }
    let (shrunk, widened, recast) = (rows[0], rows[1], rows[2]);
    let inside = seat(&w.admin, &w.t, Uuid::new_v4(), w.site, "parent", &[], &[c2]).await;
    // Child 1 is named on a session at site B, outside the coordinator's scope.
    w.session_for(w.other, c1).await;
    let children = |v: &[Uuid]| Record::from([("children".into(), Value::Json(ids(v)))]);
    assert_eq!(
        w.set_children(&w.coord, inside, children(&[c2, c3])).await,
        "ok",
        "a parent row whose children are all inside"
    );
    assert_eq!(
        w.set_children(&w.coord, shrunk, children(&[c2])).await,
        "membership.beyond_reach",
        "removing the child named outside the scope (a narrowing, reach-4)"
    );
    assert_eq!(
        w.set_children(&w.coord, widened, children(&[c1, c2, c3]))
            .await,
        "membership.beyond_reach",
        "one more child on the same row (not a shrink)"
    );
    let mut role = children(&[c2]);
    role.insert("role".into(), Value::Text("tutor".into()));
    assert_eq!(
        w.set_children(&w.coord, recast, role).await,
        "membership.beyond_reach",
        "removing the child and changing the role (not a shrink)"
    );
    let _ = &w.db;
}

/// Children inside the scope: every membership of the child must be (any seat outside refuses); a child seated at a
/// site under the writer's region counts as inside through the org closure; rank and scope never come from two
/// writer memberships, children or not.
#[tokio::test]
async fn children_are_judged_on_every_seat_through_the_closure_with_one_membership() {
    // Referents may list children in this pack (the pack's own `access.children_roles` names parents only): the test
    // judges reach over children on a role ranked above a tutor.
    let m = pack_with(&[(
        CONFIG,
        "access.children_roles: [parent]",
        "access.children_roles: [parent, referent]",
    )]);
    let Some(w) = world_on(Some(m)).await else {
        return;
    };
    // Any seat outside: a child seated at site A and at site B.
    let inside = child(&w.admin, &w.t, w.site).await;
    let both = child(&w.admin, &w.t, w.site).await;
    seat(&w.admin, &w.t, both, w.other, "learner", &[], &[]).await;
    assert_eq!(
        code(
            w.k.create(
                &w.coord,
                "memberships",
                membership(w.site, "parent", &[inside])
            )
            .await
        ),
        "ok",
        "a child seated at site A only"
    );
    assert_eq!(
        code(
            w.k.create(
                &w.coord,
                "memberships",
                membership(w.site, "parent", &[both])
            )
            .await
        ),
        "membership.beyond_reach",
        "a child seated at site A and at site B"
    );
    // A sub-unit: a coordinator of region 0 seats a parent over a child seated at another site of the region.
    let rc = Uuid::new_v4();
    seat(
        &w.admin,
        &w.t,
        rc,
        w.region,
        "coordinator",
        &[w.region],
        &[],
    )
    .await;
    let rctx = ctx(w.t.id, rc);
    let (under, beyond) = (
        child(&w.admin, &w.t, w.t.org.sites[0][2]).await,
        child(&w.admin, &w.t, w.other).await,
    );
    assert_eq!(
        code(
            w.k.create(
                &rctx,
                "memberships",
                membership(w.t.org.sites[0][1], "parent", &[under])
            )
            .await
        ),
        "ok",
        "a child at a site under the region"
    );
    assert_eq!(
        code(
            w.k.create(
                &rctx,
                "memberships",
                membership(w.t.org.sites[0][1], "parent", &[beyond])
            )
            .await
        ),
        "membership.beyond_reach",
        "a child at a site of another region"
    );
    // Rank from one membership, scope from another: a coordinator of site A who is also a tutor of the network.
    let two = Uuid::new_v4();
    seat(&w.admin, &w.t, two, w.site, "coordinator", &[w.site], &[]).await;
    seat(
        &w.admin,
        &w.t,
        two,
        w.t.org.net,
        "tutor",
        &[w.t.org.net],
        &[],
    )
    .await;
    let tctx = ctx(w.t.id, two);
    let at_b = child(&w.admin, &w.t, w.other).await;
    assert_eq!(
        code(
            w.k.create(
                &tctx,
                "memberships",
                membership(w.site, "referent", &[inside])
            )
            .await
        ),
        "ok",
        "a referent over a child at site A (the coordinator membership alone)"
    );
    // G-PCA2-9b: site B is outside the coordinator membership's org reach, so `ref: org_unit` answers first, as for a
    // unit nobody holds (hidden = unknown, policies.cedar "Org reach"); it was membership.beyond_reach.
    let at_b_rows = "SELECT count(*) FROM memberships WHERE tenant_id = $1 AND org_unit_id = $2 AND role = 'referent'";
    let before: i64 = w
        .admin
        .query_one(at_b_rows, &[&w.t.id.0, &w.other])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        code(
            w.k.create(
                &tctx,
                "memberships",
                membership(w.other, "referent", &[at_b])
            )
            .await
        ),
        "field.ref_not_found",
        "a referent over a child at site B (the coordinator's rank with the tutor's scope)"
    );
    let after: i64 = w
        .admin
        .query_one(at_b_rows, &[&w.t.id.0, &w.other])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        after, before,
        "the refused referent at site B wrote no membership"
    );
    // The same child from a seat at site A (a unit the coordinator sees): reach still refuses it.
    assert_eq!(
        code(
            w.k.create(
                &tctx,
                "memberships",
                membership(w.site, "referent", &[at_b])
            )
            .await
        ),
        "membership.beyond_reach",
        "a referent at site A over a child at site B (the coordinator's rank with the tutor's scope)"
    );
}

/// The membership blueprint with a lifecycle on its role (same table) and two commands: `regrant` rewrites the
/// children (parent to parent), `promote` changes the role (parent to tutor).
fn membership_commands() -> &'static manifest::Manifest {
    pack_with(&[
        (
            MEMBERSHIP,
            "access:\n",
            "lifecycle:\n  field: role\n  initial: parent\n  states:\n    - { id: parent, label: field.membership.role }\n    - { id: tutor, label: field.membership.role }\n  transitions: []\ncommands:\n  regrant: { label: field.membership.role, from: [parent], to: parent, by: [user], fields: [children] }\n  promote: { label: field.membership.role, from: [parent], to: tutor, by: [user] }\naccess:\n",
        ),
        (
            MEMBERSHIP,
            "fields: [actor_id, org_unit_id, role, scope, children, groups, areas, annual_goal]",
            "fields: [actor_id, org_unit_id, scope, children, groups, areas, annual_goal]",
        ),
        // The promotion keeps its children: tutors may list them in this pack (judged here by reach alone).
        (
            CONFIG,
            "access.children_roles: [parent]",
            "access.children_roles: [parent, tutor]",
        ),
    ])
}

/// A membership lists at most `records.membership_children_max` children (a size limit, for every writer and
/// every door): at the limit it is written, one more is refused with its own code, on the create, the update, the
/// command (the test pack's `regrant`) and for a system writer (a flow, which reach does not judge, allowed to write
/// memberships by a published tenant set).
#[tokio::test]
async fn a_membership_lists_at_most_the_configured_number_of_children() {
    let Some(w) = world_on(None).await else {
        return;
    };
    // A tenant set letting the flow principal write memberships, published by a network coordinator, and see the
    // units (`ref: org_unit` on a membership's unit, G-PCA2-9b: an unseen unit is not found).
    let net = Uuid::new_v4();
    // The admin role (`admin.roles`) is the manager: the network's coordinator holds it too.
    for role in ["coordinator", "manager"] {
        seat(&w.admin, &w.t, net, w.t.org.net, role, &[w.t.org.net], &[]).await;
    }
    let set = format!(
        "{}\n@id(\"probe-flow-memberships\")\npermit (principal in Role::\"system_flow\", action in [Action::\"view\", Action::\"edit\", Action::\"create\"], resource is Membership)\nwhen {{ resource.tenant == principal.tenant }};\n\
         @id(\"probe-flow-org-units\")\npermit (principal in Role::\"system_flow\", action == Action::\"view\", resource is OrgUnitRecord)\nwhen {{ resource.tenant == principal.tenant }};\n",
        manifest::tutoring().policies
    );
    w.k.publish_policies(&ctx(w.t.id, net), &set)
        .await
        .expect("the network coordinator publishes");
    let max = w.k.limits.membership_children as usize;
    let mut kids = vec![];
    for _ in 0..=max {
        kids.push(child(&w.admin, &w.t, w.site).await);
    }
    let (at_max, over) = (&kids[..max], &kids[..]);
    let too_many = "membership.too_many_children";
    // The create door.
    let create = |by: RequestCtx, v: &[Uuid]| {
        let (k, rec) = (&w.k, membership(w.site, "parent", v));
        async move { code(k.create(&by, "memberships", rec).await) }
    };
    assert_eq!(
        create(w.coord, at_max).await,
        "ok",
        "create: {max} children"
    );
    assert_eq!(
        create(w.coord, over).await,
        too_many,
        "create: {} children",
        max + 1
    );
    // The update door.
    let row = seat(
        &w.admin,
        &w.t,
        Uuid::new_v4(),
        w.site,
        "parent",
        &[],
        &kids[..1],
    )
    .await;
    let children = |v: &[Uuid]| Record::from([("children".into(), Value::Json(ids(v)))]);
    assert_eq!(
        w.set_children(&w.coord, row, children(at_max)).await,
        "ok",
        "update: {max} children"
    );
    assert_eq!(
        w.set_children(&w.coord, row, children(over)).await,
        too_many,
        "update: {} children",
        max + 1
    );
    // A system writer (a flow: reach does not judge it, the limit does).
    let flow = RequestCtx::system(w.t.id, kernel_api::Cause::Flow);
    assert_eq!(
        create(flow, at_max).await,
        "ok",
        "a flow creates with {max} children"
    );
    assert_eq!(
        create(flow, over).await,
        too_many,
        "a flow creates with {} children",
        max + 1
    );
    // The command door: a kernel on the test pack with membership commands, over the same database.
    let k =
        w.db.kernel_for(
            Arc::new(StaticDirectory::default()),
            NOW,
            membership_commands(),
        )
        .roles_from_tenant_data()
        .unwrap();
    let parent = seat(
        &w.admin,
        &w.t,
        Uuid::new_v4(),
        w.site,
        "parent",
        &[],
        &kids[..1],
    )
    .await;
    let regrant = |v: &[Uuid]| {
        let (k, w) = (&k, &w);
        let v = v.to_vec();
        async move {
            let fields = at_version(
                children(&v),
                version_of(&w.admin, "memberships", parent).await,
            );
            code(
                k.command(
                    &w.coord,
                    "memberships",
                    RecordId(parent),
                    "regrant",
                    Record::new(),
                    fields,
                )
                .await,
            )
        }
    };
    assert_eq!(regrant(at_max).await, "ok", "command: {max} children");
    assert_eq!(
        regrant(over).await,
        too_many,
        "command: {} children",
        max + 1
    );
}

/// The command door judges children like the update door: a test pack gives memberships a lifecycle on their role
/// (same table) with a command that rewrites the children (`regrant`, parent to parent) and one that changes the
/// role (`promote`, parent to tutor). Over a child named outside the scope, a narrowing, a widening and a promotion
/// are all refused; a promotion over a child inside is allowed.
#[tokio::test]
async fn the_command_door_judges_children_like_the_update_door() {
    let m = membership_commands();
    let Some(w) = world_on(Some(m)).await else {
        return;
    };
    let (c1, c2, c3) = (
        child(&w.admin, &w.t, w.site).await,
        child(&w.admin, &w.t, w.site).await,
        child(&w.admin, &w.t, w.site).await,
    );
    let parent = |kids: Vec<Uuid>| {
        let w = &w;
        async move { seat(&w.admin, &w.t, Uuid::new_v4(), w.site, "parent", &[], &kids).await }
    };
    let (shrunk, widened, outside, clean) = (
        parent(vec![c1, c2]).await,
        parent(vec![c1, c2]).await,
        parent(vec![c1]).await,
        parent(vec![c2]).await,
    );
    w.session_for(w.other, c1).await;
    let run = |id: Uuid, name: &'static str, kids: Option<Vec<Uuid>>| {
        let w = &w;
        async move {
            let fields = match kids {
                Some(k) => at_version(
                    Record::from([("children".into(), Value::Json(ids(&k)))]),
                    version_of(&w.admin, "memberships", id).await,
                ),
                None => Record::new(),
            };
            code(
                w.k.command(
                    &w.coord,
                    "memberships",
                    RecordId(id),
                    name,
                    Record::new(),
                    fields,
                )
                .await,
            )
        }
    };
    assert_eq!(
        run(shrunk, "regrant", Some(vec![c2])).await,
        "membership.beyond_reach",
        "a narrowing by command (reach-4)"
    );
    assert_eq!(
        run(widened, "regrant", Some(vec![c1, c2, c3])).await,
        "membership.beyond_reach",
        "a widening by command"
    );
    assert_eq!(
        run(clean, "promote", None).await,
        "ok",
        "a promotion over a child inside"
    );
    assert_eq!(
        run(outside, "promote", None).await,
        "membership.beyond_reach",
        "a promotion over a child named outside the scope"
    );
}
