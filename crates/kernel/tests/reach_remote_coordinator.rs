//! The kernel#11 review finding, probed through the public kernel API: the tutoring pack ranks `remote_coordinator`
//! below `coordinator` (`access.role_order`), but its policies are tenant-wide (every site's staff memberships,
//! availability, capacity and org units; every remote engagement, session and proposal). A site coordinator must not
//! hand that role out, to themselves or to anyone, by a membership write or by an invitation, nor combine it with a
//! second membership. Closed by kernel `reach` (rsp-5, fix/role-scope-followups): a role whose own policies are not
//! limited to a unit, derived from the live policy set (`access::roles::unit_unlimited_roles`), is handed out only by
//! one granter membership that manages every unit, or holds such a role itself. Every door is probed: the create,
//! the update (the row before and after), the invitation and its redemption. Positive cases first, on the same data
//! (GQ1).
#![cfg(feature = "testkit")]

use std::sync::Arc;

use kernel::testkit::TestDb;
use kernel::{Kernel, SystemClock};
use kernel_api::{
    ActorId, PortError, Record, RecordId, Records, RequestCtx, TenantId, Uuid, Value,
};

struct World {
    db: TestDb,
    k: Kernel,
    tenant: TenantId,
    site_a: Uuid,
    site_b: Uuid,
}

const SITE_COORD: u128 = 1;
const NET_COORD: u128 = 2;
const MANAGER: u128 = 3;
/// Coordinator of site A who also holds remote_coordinator in a second membership, seated at site A with no scope.
const DUAL: u128 = 4;
/// Coordinator of site A who also holds remote_coordinator in a second membership over the whole network (one only a
/// tenant-wide granter could have made).
const DUAL_WIDE: u128 = 5;
/// Seated as remote_coordinator at site A, to be invited.
const INVITEE: u128 = 6;

fn who(n: u128) -> ActorId {
    ActorId(Uuid::from_u128(0xabc0_0000 + n))
}

async fn world() -> Option<World> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site_a, site_b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[
            (net, None, "Network"),
            (site_a, Some(net), "North site"),
            (site_b, Some(net), "South site"),
        ],
    )
    .await;
    for (n, unit, role, scope) in [
        (SITE_COORD, site_a, "coordinator", vec![site_a]),
        (NET_COORD, net, "coordinator", vec![net]),
        (MANAGER, net, "manager", vec![net]),
        (DUAL, site_a, "coordinator", vec![site_a]),
        (DUAL, site_a, "remote_coordinator", vec![]),
        (DUAL_WIDE, site_a, "coordinator", vec![site_a]),
        (DUAL_WIDE, net, "remote_coordinator", vec![net]),
        (INVITEE, site_a, "remote_coordinator", vec![]),
    ] {
        db.bootstrap_member(tenant, who(n), unit, role, &scope)
            .await;
    }
    let k = db.kernel(Arc::new(SystemClock));
    Some(World {
        db,
        k,
        tenant,
        site_a,
        site_b,
    })
}

impl World {
    fn c(&self, n: u128) -> RequestCtx {
        RequestCtx::user(self.tenant, who(n))
    }

    /// A membership row for `actor` (a fresh person unless given).
    fn membership(&self, actor: Option<ActorId>, unit: Uuid, role: &str) -> Record {
        Record::from([
            (
                "actor_id".into(),
                Value::Uuid(actor.unwrap_or(ActorId(Uuid::new_v4())).0),
            ),
            ("org_unit_id".into(), Value::Uuid(unit)),
            ("role".into(), Value::Text(role.into())),
            ("scope".into(), Value::Json(serde_json::json!([]))),
        ])
    }

    async fn grant(&self, by: u128, m: Record) -> String {
        code(self.k.create(&self.c(by), "memberships", m).await)
    }

    async fn invite(&self, by: u128, unit: Uuid) -> String {
        let rec = Record::from([
            ("org_unit_id".into(), Value::Uuid(unit)),
            ("actor_id".into(), Value::Uuid(who(INVITEE).0)),
            ("email".into(), Value::Text("remote@example.test".into())),
        ]);
        code(self.k.create(&self.c(by), "invitations", rec).await)
    }
}

fn code(r: Result<Record, PortError>) -> String {
    r.map_or_else(|e| e.reason().code, |_| "created".into())
}

/// A membership write: a site coordinator grants unit-limited roles at their site, a network coordinator grants a
/// remote coordinator; the site coordinator granting one (to someone else or to themselves) is beyond reach.
#[tokio::test]
async fn a_site_coordinator_cannot_grant_remote_coordinator() {
    let Some(w) = world().await else { return };
    // Positive cases on the same data.
    for role in ["tutor", "referent"] {
        assert_eq!(
            w.grant(SITE_COORD, w.membership(None, w.site_a, role))
                .await,
            "created",
            "a site coordinator grants a {role} at their site"
        );
    }
    assert_eq!(
        w.grant(
            NET_COORD,
            w.membership(None, w.site_a, "remote_coordinator")
        )
        .await,
        "created",
        "a network coordinator grants a remote coordinator"
    );
    // Refused: to someone else, and to themselves.
    assert_eq!(
        w.grant(
            SITE_COORD,
            w.membership(None, w.site_a, "remote_coordinator")
        )
        .await,
        "membership.beyond_reach",
        "a site coordinator grants a remote coordinator"
    );
    assert_eq!(
        w.grant(
            SITE_COORD,
            w.membership(Some(who(SITE_COORD)), w.site_a, "remote_coordinator")
        )
        .await,
        "membership.beyond_reach",
        "a site coordinator grants themselves remote coordinator"
    );
}

/// An invitation: the invitee is seated as remote coordinator at site A; the network coordinator may invite them,
/// the site coordinator may not.
#[tokio::test]
async fn a_site_coordinator_cannot_invite_a_remote_coordinator() {
    let Some(w) = world().await else { return };
    assert_eq!(w.invite(NET_COORD, w.site_a).await, "created");
    assert_eq!(
        w.invite(SITE_COORD, w.site_a).await,
        "identity.invitee_out_of_scope",
        "a site coordinator invites a remote coordinator"
    );
}

/// A manager (tenant-wide) is accepted by reach. The pack lets a manager grant staff roles only (no family role), so
/// a tenant policy set (published by the manager, the tenant-wide admin: `admin.roles`) widens that first; then the
/// manager's grant of a remote coordinator passes, while the site coordinator's is still beyond reach under the same
/// set.
#[tokio::test]
async fn a_manager_is_within_reach_once_the_policies_let_them_write() {
    let Some(w) = world().await else { return };
    // Under the pack's own set a family role is refused to the manager by the policies, not by reach.
    assert_eq!(
        w.grant(MANAGER, w.membership(None, w.site_a, "parent"))
            .await,
        "access.forbidden",
        "the pack lets no manager grant a family role"
    );
    let set = format!(
        "{}\n@id(\"probe-manager-memberships\")\npermit (principal in Role::\"manager\", action in [Action::\"view\", Action::\"edit\", Action::\"create\"], resource is Membership)\nwhen {{ resource.tenant == principal.tenant }};\n",
        manifest::tutoring().policies
    );
    w.k.publish_policies(&w.c(MANAGER), &set)
        .await
        .expect("the manager, the tenant-wide admin, publishes");
    assert_eq!(
        w.grant(MANAGER, w.membership(None, w.site_b, "remote_coordinator"))
            .await,
        "created",
        "a manager grants a remote coordinator"
    );
    assert_eq!(
        w.grant(
            SITE_COORD,
            w.membership(None, w.site_a, "remote_coordinator")
        )
        .await,
        "membership.beyond_reach",
        "a site coordinator grants a remote coordinator under the published set"
    );
}

/// A coordinator of site A who also holds remote coordinator in a second membership: each membership is judged on
/// its own (one membership must reach the whole grant). The coordinator membership is not tenant-wide, and the
/// remote coordinator membership seated at site A with no scope manages nothing, so neither grants a remote
/// coordinator, and the two never combine into a cross-site grant. A remote coordinator membership over the whole
/// network (which only a tenant-wide granter could have made) does grant one: that role is not limited to a unit
/// itself, so it hands out nothing its holder does not already have.
#[tokio::test]
async fn a_second_remote_coordinator_membership_lends_nothing() {
    let Some(w) = world().await else { return };
    // Positive cases: the dual holder's coordinator membership still grants at site A.
    assert_eq!(
        w.grant(DUAL, w.membership(None, w.site_a, "tutor")).await,
        "created",
        "the dual holder grants a tutor at site A"
    );
    assert_eq!(
        w.grant(
            DUAL_WIDE,
            w.membership(None, w.site_a, "remote_coordinator")
        )
        .await,
        "created",
        "a network-wide remote coordinator membership grants a remote coordinator"
    );
    // Refused: a remote coordinator at site A, a coordinator or tutor at site B (the coordinator rank from one
    // membership, the network from none).
    for (unit, role, name) in [
        (
            w.site_a,
            "remote_coordinator",
            "a remote coordinator at site A",
        ),
        (w.site_b, "coordinator", "a coordinator at site B"),
        (w.site_b, "tutor", "a tutor at site B"),
    ] {
        assert_eq!(
            w.grant(DUAL, w.membership(None, unit, role)).await,
            "membership.beyond_reach",
            "the dual holder grants {name}"
        );
    }
    // The wide remote coordinator membership ranks below coordinator: it grants no coordinator anywhere.
    assert_eq!(
        w.grant(DUAL_WIDE, w.membership(None, w.site_b, "coordinator"))
            .await,
        "membership.beyond_reach",
        "a remote coordinator membership grants a coordinator"
    );
}

/// The update door: a site coordinator may not turn a tutor of their site into a remote coordinator (the row after),
/// nor change a remote coordinator's membership (the row before); the network coordinator may do both. The refusals
/// come first here, against GQ1's usual order, because the positive writes change the rows (the role moves): run
/// first, they would leave the refusals nothing to refuse on the same data. A refused write leaves the row as it was,
/// so the positive cases still run on the same rows.
#[tokio::test]
async fn a_site_coordinator_cannot_make_or_change_a_remote_coordinator_by_update() {
    let Some(w) = world().await else { return };
    let tutor =
        w.k.create(
            &w.c(SITE_COORD),
            "memberships",
            w.membership(None, w.site_a, "tutor"),
        )
        .await
        .expect("the site coordinator seats a tutor");
    let remote =
        w.k.create(
            &w.c(NET_COORD),
            "memberships",
            w.membership(None, w.site_a, "remote_coordinator"),
        )
        .await
        .expect("the network coordinator seats a remote coordinator");
    let update = |by: u128, rec: &Record, role: &str| {
        let fields = Record::from([
            ("role".into(), Value::Text(role.into())),
            ("version".into(), rec["version"].clone()),
        ]);
        let id = match &rec["id"] {
            Value::Uuid(u) => RecordId(*u),
            other => panic!("id {other:?}"),
        };
        let (k, c) = (&w.k, w.c(by));
        async move { code(k.update(&c, "memberships", id, fields).await) }
    };
    assert_eq!(
        update(SITE_COORD, &tutor, "remote_coordinator").await,
        "membership.beyond_reach",
        "a site coordinator turns a tutor into a remote coordinator"
    );
    assert_eq!(
        update(SITE_COORD, &remote, "tutor").await,
        "membership.beyond_reach",
        "a site coordinator changes a remote coordinator's membership"
    );
    assert_eq!(
        update(NET_COORD, &tutor, "remote_coordinator").await,
        "created",
        "the network coordinator turns the tutor into a remote coordinator"
    );
    assert_eq!(
        update(NET_COORD, &remote, "tutor").await,
        "created",
        "the network coordinator changes the remote coordinator's membership"
    );
}

/// The redemption: an invitation of a person seated as remote coordinator, created by the network coordinator,
/// redeems; one the site coordinator created (reaching the table some other way) is refused at redeem, where the
/// invitee is judged again against its creator. The refusal comes first, against GQ1's usual order, because a
/// redemption links the person's account: after the positive case, the same person's second invitation would be
/// refused as already linked, not as out of scope. A refused redemption links nothing, so the positive case still
/// runs on the same person.
#[tokio::test]
async fn a_remote_coordinator_invitation_redeems_only_from_a_tenant_wide_creator() {
    let Some(w) = world().await else { return };
    const ISS: &str = "https://id.example.test";
    const EMAIL: &str = "remote@example.test";
    // Created and sent by the network coordinator.
    let rec =
        w.k.create(
            &w.c(NET_COORD),
            "invitations",
            Record::from([
                ("org_unit_id".into(), Value::Uuid(w.site_a)),
                ("actor_id".into(), Value::Uuid(who(INVITEE).0)),
                ("email".into(), Value::Text(EMAIL.into())),
            ]),
        )
        .await
        .expect("the network coordinator invites");
    let id = match &rec["id"] {
        Value::Uuid(u) => *u,
        other => panic!("id {other:?}"),
    };
    w.k.command(
        &w.c(NET_COORD),
        "invitations",
        RecordId(id),
        "invite",
        Record::from([("valid_hours".into(), Value::Int(24))]),
        Record::new(),
    )
    .await
    .expect("sent");
    // The same invitee, an open invitation whose creator (its create trail row) is the site coordinator.
    let by_site = Uuid::new_v4();
    w.db.exec(&format!(
        "INSERT INTO invitations (tenant_id, id, org_unit_id, actor_id, email, status, expires_at) \
         VALUES ('{t}', '{by_site}', '{site}', '{inv}', '{EMAIL}', 'open', now() + interval '1 day'); \
         INSERT INTO trail (tenant_id, id, entity, record_id, action, actor_id, subject_id, cause) \
         VALUES ('{t}', '{trail}', 'invitations', '{by_site}', 'create', '{c}', '{c}', 'user');",
        t = w.tenant.0,
        site = w.site_a,
        inv = who(INVITEE).0,
        trail = Uuid::new_v4(),
        c = who(SITE_COORD).0,
    ))
    .await;
    let accept = |inv: Uuid, sub: &'static str| {
        let (k, t) = (&w.k, w.tenant);
        async move {
            k.accept_invitation(t, inv, ISS, sub, Some(EMAIL))
                .await
                .map(|_| "redeemed".to_string())
                .map_err(|e| PortError::from(e).reason().code)
        }
    };
    assert_eq!(
        accept(by_site, "sub-by-site").await,
        Err("identity.invitee_out_of_scope".to_string()),
        "a site coordinator's invitation of a remote coordinator redeems"
    );
    assert_eq!(
        accept(id, "sub-by-net").await,
        Ok("redeemed".to_string()),
        "the network coordinator's invitation redeems"
    );
}
