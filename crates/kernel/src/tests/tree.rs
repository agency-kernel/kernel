//! Kernel `tree` (back office D10) on a real database: a unit created through the record paths gets its closure rows
//! (its self link and every ancestor of its parent); a parent the tenant's closure does not hold is "not found" and
//! leaves no row behind. The server tests (`crates/server/tests/sites.rs`) cover the edge; this one reaches the
//! backstop behind `check_refs`, which a unit row without closure rows (never written by the record paths) needs.
use std::sync::Arc;

use kernel_api::{PortError, Record, Records, Value};
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::StaticDirectory;

#[tokio::test]
async fn a_parent_outside_the_closure_is_not_found() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let t = seed_tenant(&admin, "public").await;
    add_tenant(&admin, t.id.0, "shared", None, None).await;
    let (net, site) = (t.org.net, t.org.sites[0][0]);
    // The seed's closure holds the network and its sites; the orphan has a unit row and no closure row.
    let orphan = Uuid::new_v4();
    for (id, parent, name) in [
        (net, None, "Network"),
        (site, Some(net), "Site"),
        (orphan, Some(net), "Orphan"),
    ] {
        admin
            .execute(
                // Upsert: the shared fixture seeds the tenant's units (G-PCA2-9b); this test's own values win.
                "INSERT INTO org_units (tenant_id, id, parent_id, kind, name) VALUES ($1, $2, $3, 'site', $4) \
                 ON CONFLICT (tenant_id, id) DO UPDATE SET parent_id = EXCLUDED.parent_id, kind = EXCLUDED.kind, name = EXCLUDED.name",
                &[&t.id.0, &id, &parent, &name],
            )
            .await
            .expect("unit row");
    }
    let manager = Uuid::new_v4();
    admin
        .execute(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) \
             VALUES ($1, $2, $3, $4, 'manager', $5)",
            &[
                &t.id.0,
                &Uuid::new_v4(),
                &manager,
                &net,
                &serde_json::json!([net.to_string()]),
            ],
        )
        .await
        .expect("membership");
    let k = db
        .kernel_for(
            Arc::new(StaticDirectory::default()),
            NOW,
            manifest::tutoring(),
        )
        .roles_from_tenant_data()
        .unwrap();
    let c = ctx(t.id, manager);
    let unit = |parent: Uuid, name: &str| {
        Record::from([
            ("parent_id".into(), Value::Uuid(parent)),
            ("kind".into(), Value::Text("site".into())),
            ("name".into(), Value::Text(name.into())),
        ])
    };
    let closure_of = |id: Uuid| {
        let admin = &admin;
        async move {
            let mut a: Vec<Uuid> = admin
                .query(
                    "SELECT ancestor FROM org_closure WHERE tenant_id = $1 AND descendant = $2",
                    &[&t.id.0, &id],
                )
                .await
                .unwrap()
                .iter()
                .map(|r| r.get(0))
                .collect();
            a.sort();
            a
        }
    };
    // The positive case: under a site of the closure, the new unit sits under the site and all its ancestors.
    let made = k
        .create(&c, "org_units", unit(site, "Annex"))
        .await
        .expect("a unit under a site of the closure");
    let annex = match made["id"] {
        Value::Uuid(u) => u,
        ref v => panic!("id {v:?}"),
    };
    // Every ancestor of the site (the network, the site's region, the site) and the annex itself.
    let mut want = closure_of(site).await;
    assert!(
        want.contains(&net) && want.len() >= 2,
        "the seed's site closure: {want:?}"
    );
    want.push(annex);
    want.sort();
    assert_eq!(closure_of(annex).await, want, "the new unit's closure rows");
    // A parent row the closure does not hold: not found, and nothing written.
    let r = k.create(&c, "org_units", unit(orphan, "Lost")).await;
    assert!(
        matches!(r, Err(PortError::NotFound)),
        "a parent outside the closure must be not found: {r:?}"
    );
    let left = admin
        .query(
            "SELECT 1 FROM org_units WHERE tenant_id = $1 AND name = 'Lost'",
            &[&t.id.0],
        )
        .await
        .unwrap();
    assert!(left.is_empty(), "the refused create left a unit row");
}
