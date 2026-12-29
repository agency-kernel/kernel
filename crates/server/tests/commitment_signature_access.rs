//! Who reads a signature of the commitments (`packs/tutoring/access/policies.d/commitment_signature.cedar`, ADR 050)
//! on the kernel port, with rows at two sites: a guardian and a tutor read their own only, each coordinator role the
//! rows of its own sites, the manager all of them, the system timer none. Rows are put in the table directly: only a
//! module creates one.
#![cfg(feature = "testkit")]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Cause, ListQuery, Records, RequestCtx, TenantId, Uuid, Value};

#[tokio::test]
async fn each_reader_sees_their_own_or_their_sites_signatures() {
    let Some(db) = TestDb::new().await else {
        return;
    };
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
    let people = [
        "manager", "coord_a", "remote_a", "coord_b", "remote_b", "gina", "gus", "tess",
    ];
    let id: BTreeMap<&str, Uuid> = people.iter().map(|p| (*p, Uuid::new_v4())).collect();
    let members: [(&str, Uuid, &str, Vec<Uuid>); 8] = [
        ("manager", net, "manager", vec![]),
        ("coord_a", site_a, "coordinator", vec![site_a]),
        ("remote_a", site_a, "remote_coordinator", vec![site_a]),
        ("coord_b", site_b, "coordinator", vec![site_b]),
        ("remote_b", site_b, "remote_coordinator", vec![site_b]),
        ("gina", site_a, "parent", vec![]),
        ("gus", site_a, "parent", vec![]),
        ("tess", site_b, "tutor", vec![]),
    ];
    for (who, unit, role, scope) in &members {
        db.bootstrap_member(tenant, ActorId(id[who]), *unit, role, scope)
            .await;
    }
    // Gina and Gus signed at site A, Tess at site B.
    let mut rows = BTreeMap::new();
    for (who, site) in [("gina", site_a), ("gus", site_a), ("tess", site_b)] {
        let row = Uuid::new_v4();
        db.exec(&format!(
            "INSERT INTO commitment_signatures (tenant_id, id, individual_id, person_id, site_id, \
             commitments_version, initials, signed_on) VALUES ('{}', '{row}', '{}', '{}', '{site}', 1, 'AB', \
             '2026-12-01')",
            tenant.0,
            Uuid::new_v4(),
            id[who]
        ))
        .await;
        rows.insert(row, who);
    }
    let kernel = db.kernel(Arc::new(SystemClock));
    let seen = async |who: &str| -> BTreeSet<&str> {
        let ctx = RequestCtx::user(tenant, ActorId(id[who]));
        let list = Records::list(&kernel, &ctx, "commitment_signatures", ListQuery::default())
            .await
            .unwrap();
        list.iter()
            .map(|r| match r["id"] {
                Value::Uuid(u) => rows[&u],
                ref v => panic!("{v:?}"),
            })
            .collect()
    };
    let set = |s: &[&'static str]| s.iter().copied().collect::<BTreeSet<&str>>();
    assert_eq!(
        seen("gina").await,
        set(&["gina"]),
        "OWN GUARDIAN: a guardian reads another's signature"
    );
    assert_eq!(seen("gus").await, set(&["gus"]));
    assert_eq!(
        seen("tess").await,
        set(&["tess"]),
        "OWN TUTOR: a tutor reads another's signature"
    );
    for who in ["coord_a", "coord_b"] {
        let site = if who == "coord_a" {
            set(&["gina", "gus"])
        } else {
            set(&["tess"])
        };
        assert_eq!(
            seen(who).await,
            site,
            "SITE COORDINATOR: {who} reads a signature of another site"
        );
    }
    for who in ["remote_a", "remote_b"] {
        let site = if who == "remote_a" {
            set(&["gina", "gus"])
        } else {
            set(&["tess"])
        };
        assert_eq!(
            seen(who).await,
            site,
            "SITE REMOTE COORDINATOR: {who} reads a signature of another site"
        );
    }
    assert_eq!(seen("manager").await, set(&["gina", "gus", "tess"]));
    // The pack lets the timer read an agency's records; a signature is not one of them.
    let timer = RequestCtx::system(tenant, Cause::Timer);
    let list = Records::list(
        &kernel,
        &timer,
        "commitment_signatures",
        ListQuery::default(),
    )
    .await
    .unwrap();
    assert!(
        list.is_empty(),
        "NO SYSTEM READER: the timer reads a signature"
    );
}
