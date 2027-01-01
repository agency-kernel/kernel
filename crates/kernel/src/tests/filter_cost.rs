//! ADR 039 decision 9: the probe that times a filter reads what the caller's own list would read, and no row more: the
//! list's rows, and those of a linked record, each under the caller's view of them.
use std::sync::Arc;

use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::StaticDirectory;

#[tokio::test]
async fn a_probe_reads_only_what_its_caller_sees() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let t = seed_tenant(&admin, "public").await;
    add_tenant(&admin, t.id.0, "shared", None, None).await;
    let (site, other) = (t.org.sites[0][0], t.org.sites[0][1]);
    let coord = Uuid::new_v4();
    let scope = serde_json::json!([site.to_string()]);
    admin
        .execute(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope, children) \
             VALUES ($1, $2, $3, $4, 'coordinator', $5, '[]')",
            &[&t.id.0, &Uuid::new_v4(), &coord, &site, &scope],
        )
        .await
        .unwrap();
    // The catalogue is the agency admin's to read (a manager, `admin.roles`); the probe runs as the site coordinator.
    let boss = Uuid::new_v4();
    let whole = serde_json::json!([t.org.net.to_string()]);
    admin
        .execute(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope, children) \
             VALUES ($1, $2, $3, $4, 'manager', $5, '[]')",
            &[&t.id.0, &Uuid::new_v4(), &boss, &t.org.net, &whole],
        )
        .await
        .unwrap();
    // Four people: one led by a colleague of the same site, one led by someone of a site the coordinator does not see,
    // who is there too.
    let (near, far) = (Uuid::new_v4(), Uuid::new_v4());
    for (id, at, by) in [
        (near, site, None),
        (far, other, None),
        (Uuid::new_v4(), site, Some(near)),
        (Uuid::new_v4(), site, Some(far)),
    ] {
        admin
            .execute(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, \
                 establishment_other, managed_by) VALUES ($1, $2, $3, 'Ann', 'Byrd', 'staff', 'active', 'x', $4)",
                &[&t.id.0, &id, &at, &by],
            )
            .await
            .unwrap();
    }
    let k = db
        .kernel(Arc::new(StaticDirectory::default()), NOW, 4, &[])
        .roles_from_tenant_data()
        .unwrap();
    let (m, c) = (manifest::tutoring(), ctx(t.id, coord));
    let b = m.blueprint("individual").unwrap();
    let all = k
        .filter_catalogue(&ctx(t.id, boss), m, b, None)
        .await
        .unwrap();
    let read = async |field: &str| -> i64 {
        let e = all.iter().find(|e| e.field == field).expect("offered");
        let s = k.open(&c, false).await.unwrap();
        let probe = k.probe(&s, &c, m, b, e).await.unwrap();
        let rows = s.tx.query(&probe).await.unwrap();
        k.finish(s, Ok(rows[0].get(0))).await.unwrap()
    };
    assert_eq!(
        read("establishment_other").await,
        3,
        "A ROW THEY DO NOT SEE"
    );
    assert_eq!(
        read("managed_by.establishment_other").await,
        1,
        "A LINKED RECORD THEY DO NOT SEE"
    );
}
