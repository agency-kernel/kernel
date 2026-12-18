//! G-PCA-9: a membership's `scope` (the org units a scoped role manages) is a list of org-unit references (G79), not
//! a bare uuid list naming no target. Every id written is checked as a reference is: an org unit the writer sees,
//! listed once (`field.ref_not_found`, `field.repeated_option`); kernel `reach` still holds the scope inside the
//! writer's own. Probed through the public kernel API on the tutoring pack. Positive cases first, on the same data
//! (GQ1).
#![cfg(feature = "testkit")]

use std::sync::Arc;

use kernel::testkit::TestDb;
use kernel::{Kernel, SystemClock};
use kernel_api::{ActorId, PortError, Record, Records, RequestCtx, TenantId, Uuid, Value};

struct World {
    _db: TestDb,
    k: Kernel,
    tenant: TenantId,
    net: Uuid,
    site_a: Uuid,
    site_b: Uuid,
}

const MANAGER: u128 = 1;
const SITE_COORD: u128 = 2;

fn who(n: u128) -> ActorId {
    ActorId(Uuid::from_u128(0xbcd0_0000 + n))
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
    db.bootstrap_member(tenant, who(MANAGER), net, "manager", &[net])
        .await;
    db.bootstrap_member(tenant, who(SITE_COORD), site_a, "coordinator", &[site_a])
        .await;
    let k = db.kernel(Arc::new(SystemClock));
    Some(World {
        _db: db,
        k,
        tenant,
        net,
        site_a,
        site_b,
    })
}

impl World {
    /// `by` grants a coordinator membership at `unit` to a fresh person, managing `scope`; the reason code, or
    /// "created" with the scope read back.
    async fn grant(&self, by: u128, unit: Uuid, scope: serde_json::Value) -> String {
        self.grant_to(by, Uuid::new_v4(), unit, scope).await
    }

    /// The same grant to `actor` (the writer themself for a self-grant).
    async fn grant_to(
        &self,
        by: u128,
        actor: Uuid,
        unit: Uuid,
        scope: serde_json::Value,
    ) -> String {
        let m = Record::from([
            ("actor_id".into(), Value::Uuid(actor)),
            ("org_unit_id".into(), Value::Uuid(unit)),
            ("role".into(), Value::Text("coordinator".into())),
            ("scope".into(), Value::Json(scope)),
        ]);
        code(
            self.k
                .create(&RequestCtx::user(self.tenant, who(by)), "memberships", m)
                .await,
        )
    }
}

fn code(r: Result<Record, PortError>) -> String {
    r.map_or_else(
        |e| e.reason().code,
        |rec| match rec.get("scope") {
            Some(Value::Json(s)) => format!("created {s}"),
            other => format!("created, scope {other:?}"),
        },
    )
}

#[tokio::test]
async fn a_membership_scope_names_org_units_the_writer_sees_once_each() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.site_a.to_string(), w.site_b.to_string());
    // Positive: a manager grants one site, both sites, or none (a role that manages nothing); a site coordinator
    // grants their own site.
    assert_eq!(
        w.grant(MANAGER, w.site_a, serde_json::json!([a])).await,
        format!("created [\"{a}\"]")
    );
    assert_eq!(
        w.grant(MANAGER, w.net, serde_json::json!([a, b])).await,
        format!("created [\"{a}\",\"{b}\"]")
    );
    assert_eq!(
        w.grant(MANAGER, w.site_a, serde_json::json!([])).await,
        "created []"
    );
    assert_eq!(
        w.grant(SITE_COORD, w.site_a, serde_json::json!([a])).await,
        format!("created [\"{a}\"]")
    );
    // An id that is no org unit is refused as a reference, whoever writes it.
    let ghost = Uuid::new_v4().to_string();
    assert_eq!(
        w.grant(MANAGER, w.site_a, serde_json::json!([a, ghost]))
            .await,
        "field.ref_not_found",
        "SCOPE REF CHECKED"
    );
    // An org unit listed twice is refused.
    assert_eq!(
        w.grant(MANAGER, w.site_a, serde_json::json!([a, a])).await,
        "field.repeated_option",
        "SCOPE LISTED ONCE"
    );
    // Same answer: to a site coordinator the other site is hidden, and naming it reads exactly as naming no org unit
    // at all, alone or next to their own site; so does granting it to themself (self-grant).
    for scope in [serde_json::json!([b]), serde_json::json!([a, b])] {
        assert_eq!(
            w.grant(SITE_COORD, w.site_a, scope).await,
            "field.ref_not_found",
            "HIDDEN SCOPE UNIT READS AS UNKNOWN"
        );
    }
    assert_eq!(
        w.grant(SITE_COORD, w.site_a, serde_json::json!([ghost]))
            .await,
        "field.ref_not_found"
    );
    assert_eq!(
        w.grant_to(
            SITE_COORD,
            who(SITE_COORD).0,
            w.site_a,
            serde_json::json!([a, b])
        )
        .await,
        "field.ref_not_found",
        "self-grant of the other site"
    );
}

/// Cross-tenant: another agency's org unit is no org unit here, even for a tenant-wide manager. The other agency and
/// its unit live in the same database as ours (a separate database would make this the "id nobody holds" case, which
/// could not fail on a tenant leak); the control grant shows the unit is a real, usable unit in its own agency.
#[tokio::test]
async fn a_membership_scope_never_names_another_agencys_org_unit() {
    let Some(w) = world().await else { return };
    let t2 = TenantId(Uuid::new_v4());
    w._db.add_tenant(t2, true).await;
    let (root2, foreign) = (Uuid::new_v4(), Uuid::new_v4());
    w._db
        .add_org_named(
            t2,
            &[
                (root2, None, "Elsewhere"),
                (foreign, Some(root2), "Elsewhere site"),
            ],
        )
        .await;
    w._db
        .bootstrap_member(t2, who(MANAGER), root2, "manager", &[root2])
        .await;
    let control = Record::from([
        ("actor_id".into(), Value::Uuid(Uuid::new_v4())),
        ("org_unit_id".into(), Value::Uuid(foreign)),
        ("role".into(), Value::Text("coordinator".into())),
        (
            "scope".into(),
            Value::Json(serde_json::json!([foreign.to_string()])),
        ),
    ]);
    assert_eq!(
        code(
            w.k.create(&RequestCtx::user(t2, who(MANAGER)), "memberships", control)
                .await
        ),
        format!("created [\"{foreign}\"]"),
        "control: the unit is usable as a scope in its own agency, in this same database"
    );
    assert_eq!(
        w.grant(MANAGER, w.site_a, serde_json::json!([foreign.to_string()]))
            .await,
        "field.ref_not_found",
        "FOREIGN SCOPE UNIT REFUSED"
    );
}
