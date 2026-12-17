//! Cross-tenant attacks and access through the real kernel path (the same five attacks as spike S1, plus Cedar).
use std::sync::Arc;

use kernel_api::{ListQuery, PortError, Record, RecordId, Records, TenantId, Utc, Value};
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::db::tx::TenantTx;
use crate::{PrincipalInfo, StaticDirectory};

fn coord(scope: Vec<Uuid>) -> PrincipalInfo {
    PrincipalInfo::single("coordinator", scope, vec![])
}

fn new_occ(site: Uuid, provider: Uuid, beneficiary: Uuid) -> Record {
    let now = Utc::now();
    let mut r = Record::new();
    r.insert("site_id".into(), Value::Uuid(site));
    r.insert("provider_id".into(), Value::Uuid(provider));
    r.insert("beneficiary_id".into(), Value::Uuid(beneficiary));
    r.insert("status".into(), Value::Text("planned".into()));
    r.insert("title".into(), Value::Text("Maths".into()));
    r.insert("starts_at".into(), Value::Time(now));
    r.insert(
        "ends_at".into(),
        Value::Time(now + chrono::TimeDelta::hours(1)),
    );
    r
}

#[tokio::test]
async fn tenants_cannot_reach_each_other() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let a = seed_tenant(&admin, "public").await;
    let b = seed_tenant(&admin, "public").await;
    add_tenant(&admin, a.id.0, "shared", None, None).await;
    add_tenant(&admin, b.id.0, "shared", None, None).await;
    let (ca, cb, tutor, parent, nobody) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        a.tutors[0],
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let dir = Arc::new(StaticDirectory::default());
    dir.insert(a.id, kernel_api::ActorId(ca), coord(vec![a.org.regions[0]]));
    dir.insert(b.id, kernel_api::ActorId(cb), coord(vec![b.org.net]));
    dir.insert(
        a.id,
        kernel_api::ActorId(tutor),
        PrincipalInfo {
            roles: vec!["tutor".into()],
            ..Default::default()
        },
    );
    dir.insert(
        a.id,
        kernel_api::ActorId(parent),
        PrincipalInfo {
            roles: vec!["parent".into()],
            children: [("parent".to_string(), vec![a.children[0]])].into(),
            ..Default::default()
        },
    );
    let k = db.kernel(dir, NOW, 4, &[]);
    let (xa, xb) = (ctx(a.id, ca), ctx(b.id, cb));

    // Coordinator of region 0 creates in a site of region 0; not in region 1.
    let rec = k
        .create(
            &xa,
            "occurrences",
            new_occ(a.org.sites[0][1], tutor, a.children[0]),
        )
        .await
        .unwrap();
    let id = RecordId(kernel_api::read::uuid(&rec, "id").unwrap());
    assert_eq!(
        rec["tenant_id"],
        Value::Uuid(a.id.0),
        "the kernel stamps the tenant"
    );
    assert_eq!(
        k.create(
            &xa,
            "occurrences",
            new_occ(a.org.sites[1][0], tutor, a.children[0])
        )
        .await,
        // G-PCA2-9b: a site outside the coordinator's org reach is a unit they cannot see, so `ref: org_unit` answers
        // first, as for a unit nobody holds (hidden = unknown, policies.cedar "Org reach"); it was Forbidden.
        Err(PortError::Invalid(
            kernel_api::Reason::new("field.ref_not_found").with("field", "site_id")
        )),
        "outside the coordinator's scope"
    );
    let at: i64 = admin
        .query_one(
            "SELECT count(*) FROM occurrences WHERE tenant_id = $1 AND site_id = $2",
            &[&a.id.0, &a.org.sites[1][0]],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(at, 0, "the refused create outside the scope wrote no row");
    k.create(
        &xb,
        "occurrences",
        new_occ(b.org.sites[2][3], b.tutors[0], b.children[0]),
    )
    .await
    .unwrap();

    // Attack 1: read another tenant's record by id.
    assert_eq!(
        k.get(&xb, "occurrences", id).await,
        Err(PortError::NotFound)
    );
    // Attack 2: update another tenant's record.
    let mut patch = Record::new();
    patch.insert("title".into(), Value::Text("attack".into()));
    patch.insert("version".into(), Value::Int(1));
    assert_eq!(
        k.update(&xb, "occurrences", id, patch.clone()).await,
        Err(PortError::NotFound)
    );
    // Attack 3: stamp a row with another tenant.
    let mut bad = new_occ(b.org.sites[0][0], b.tutors[0], b.children[0]);
    bad.insert("tenant_id".into(), Value::Uuid(a.id.0));
    assert!(matches!(
        k.create(&xb, "occurrences", bad).await,
        Err(PortError::Invalid(_))
    ));
    // Attack 4: lists only ever hold the caller's tenant.
    let lb = k
        .list(&xb, "occurrences", ListQuery::default())
        .await
        .unwrap();
    assert_eq!(lb.len(), 1);
    assert!(lb.iter().all(|r| r["tenant_id"] == Value::Uuid(b.id.0)));
    // Attack 5: unknown tenant, unknown actor, internal table.
    let ghost = ctx(TenantId(Uuid::new_v4()), cb);
    assert_eq!(
        k.list(&ghost, "occurrences", ListQuery::default()).await,
        Err(PortError::Forbidden)
    );
    assert_eq!(
        k.list(&ctx(a.id, nobody), "occurrences", ListQuery::default())
            .await,
        Err(PortError::Forbidden)
    );
    assert!(matches!(
        k.list(&xa, "org_closure", ListQuery::default()).await,
        Err(PortError::Invalid(_))
    ));

    // Second wall: inside B's transaction, RLS alone hides A and refuses A-stamped rows.
    let (pool, _) = k.router.route(b.id).await.unwrap();
    let tx = TenantTx::begin(pool, b.id, false).await.unwrap();
    let n: i64 = tx
        .raw()
        .query_one("SELECT count(*) FROM occurrences", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(n, 1, "RLS-only count sees B's single row");
    let err = tx
        .raw()
        .execute(
            "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title, starts_at, ends_at)
             VALUES ($1, $2, $2, $2, $2, 'planned', 'attack', now(), now())",
            &[&a.id.0, &Uuid::new_v4()],
        )
        .await
        .unwrap_err();
    assert_eq!(
        err.code(),
        Some(&tokio_postgres::error::SqlState::INSUFFICIENT_PRIVILEGE)
    );
    drop(tx);

    // Access inside a tenant: tutor sees own, parent sees the child's, both cannot create.
    let lt = k
        .list(&ctx(a.id, tutor), "occurrences", ListQuery::default())
        .await
        .unwrap();
    assert_eq!(lt.len(), 1);
    let lp = k
        .list(&ctx(a.id, parent), "occurrences", ListQuery::default())
        .await
        .unwrap();
    assert_eq!(lp.len(), 1);
    assert_eq!(
        k.create(
            &ctx(a.id, tutor),
            "occurrences",
            new_occ(a.org.sites[0][0], tutor, a.children[1])
        )
        .await,
        Err(PortError::Forbidden)
    );
    // Tutor edits own; parent cannot edit.
    assert!(
        k.update(&ctx(a.id, tutor), "occurrences", id, patch.clone())
            .await
            .is_ok()
    );
    // Visible to the parent (their child's), so refused with 403; a record they cannot see stays 404.
    patch.insert("version".into(), Value::Int(2));
    assert_eq!(
        k.update(&ctx(a.id, parent), "occurrences", id, patch).await,
        Err(PortError::Forbidden)
    );
    // A coordinator cannot move a record out of their own scope.
    let mut mv = Record::new();
    mv.insert("site_id".into(), Value::Uuid(a.org.sites[2][0]));
    mv.insert("version".into(), Value::Int(2));
    // G-PCA2-9b: the new site is outside the coordinator's org reach, so `ref: org_unit` answers first, as for a unit
    // nobody holds (hidden = unknown); it was Forbidden. The row stays where it was (`still` below).
    assert_eq!(
        k.update(&xa, "occurrences", id, mv).await,
        Err(PortError::Invalid(
            kernel_api::Reason::new("field.ref_not_found").with("field", "site_id")
        ))
    );
    let still: Uuid = admin
        .query_one("SELECT site_id FROM occurrences WHERE id = $1", &[&id.0])
        .await
        .unwrap()
        .get(0);
    assert_eq!(still, a.org.sites[0][1], "the refused move was rolled back");
    // Archiving hides it from the tutor but not from the coordinator. A planned occurrence is cancelled first
    // (the lifecycle has no planned -> archived step).
    let why = Record::from([("reason".to_string(), Value::Text("site_closed".into()))]);
    k.command(&xa, "occurrences", id, "cancel", why, Record::new())
        .await
        .unwrap();
    let mut ar = Record::new();
    ar.insert("status".into(), Value::Text("archived".into()));
    ar.insert("version".into(), Value::Int(3));
    k.update(&xa, "occurrences", id, ar).await.unwrap();
    assert!(
        k.list(&ctx(a.id, tutor), "occurrences", ListQuery::default())
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        k.list(&xa, "occurrences", ListQuery::default())
            .await
            .unwrap()
            .len(),
        1
    );

    drop(k);
    db.drop_all(&[]).await;
}
