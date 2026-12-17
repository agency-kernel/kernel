//! Placement router: shared, own schema, own database, and the write freeze while a tenant moves.
use std::sync::Arc;

use kernel_api::{ActorId, ListQuery, PortError, Record, Records, Utc, Value};
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::{PrincipalInfo, StaticDirectory};

fn occ(site: Uuid) -> Record {
    let now = Utc::now();
    let mut r = Record::new();
    for f in ["provider_id", "beneficiary_id"] {
        r.insert(f.into(), Value::Uuid(Uuid::new_v4()));
    }
    r.insert("site_id".into(), Value::Uuid(site));
    r.insert("status".into(), Value::Text("planned".into()));
    r.insert("title".into(), Value::Text("t".into()));
    r.insert("starts_at".into(), Value::Time(now));
    r.insert(
        "ends_at".into(),
        Value::Time(now + chrono::TimeDelta::hours(1)),
    );
    r
}

async fn count(c: &tokio_postgres::Client, sql: &str, t: Uuid) -> i64 {
    c.query_one(sql, &[&t]).await.unwrap().get(0)
}

#[tokio::test]
async fn routes_by_placement() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let eu = format!("{}_eu", db.name);
    db.create_database(&eu).await;
    let admin = db.admin().await;
    let admin_eu = db.admin_on(&eu).await;
    admin
        .batch_execute("SELECT kernel_create_tenant_schema('tenant_big')")
        .await
        .unwrap();

    let shared = seed_tenant(&admin, "public").await;
    let big = seed_tenant(&admin, "tenant_big").await;
    let euro = seed_tenant(&admin_eu, "public").await;
    add_tenant(&admin, shared.id.0, "shared", None, None).await;
    add_tenant(&admin, big.id.0, "own_schema", Some("tenant_big"), None).await;
    add_tenant(&admin, euro.id.0, "own_database", None, Some("eu")).await;
    // Each database holds the placement rows of the tenants it serves (`tenant_ctx` reads them there).
    add_tenant(&admin_eu, euro.id.0, "own_database", None, Some("eu")).await;

    let dir = Arc::new(StaticDirectory::default());
    let mut actors = vec![];
    for t in [&shared, &big, &euro] {
        let a = Uuid::new_v4();
        dir.insert(
            t.id,
            ActorId(a),
            PrincipalInfo::single("coordinator", vec![t.org.net], vec![]),
        );
        actors.push(ctx(t.id, a));
    }
    let k = db.kernel(dir, NOW, 2, &[("eu", eu.as_str())]);
    for (i, t) in [&shared, &big, &euro].iter().enumerate() {
        k.create(&actors[i], "occurrences", occ(t.org.sites[0][0]))
            .await
            .unwrap();
        assert_eq!(
            k.list(&actors[i], "occurrences", ListQuery::default())
                .await
                .unwrap()
                .len(),
            1
        );
    }
    let q_pub = "SELECT count(*) FROM public.occurrences WHERE tenant_id = $1";
    let q_big = "SELECT count(*) FROM tenant_big.occurrences WHERE tenant_id = $1";
    assert_eq!(count(&admin, q_pub, shared.id.0).await, 1);
    assert_eq!(
        (
            count(&admin, q_pub, big.id.0).await,
            count(&admin, q_big, big.id.0).await
        ),
        (0, 1),
        "own schema"
    );
    assert_eq!(
        (
            count(&admin, q_pub, euro.id.0).await,
            count(&admin_eu, q_pub, euro.id.0).await
        ),
        (0, 1),
        "own database"
    );

    // Moving: reads continue at the old location, writes pause.
    admin
        .execute(
            "UPDATE tenants SET placement = 'moving' WHERE id = $1",
            &[&big.id.0],
        )
        .await
        .unwrap();
    k.refresh_placements().await.unwrap();
    assert!(matches!(
        k.create(&actors[1], "occurrences", occ(big.org.sites[0][0]))
            .await,
        Err(PortError::Unavailable(_))
    ));
    assert_eq!(
        k.list(&actors[1], "occurrences", ListQuery::default())
            .await
            .unwrap()
            .len(),
        1
    );

    // A corrupt placement makes that tenant unreachable (fail closed), not the others.
    admin
        .execute(
            "UPDATE tenants SET placement = 'own_schema', schema_name = NULL WHERE id = $1",
            &[&big.id.0],
        )
        .await
        .unwrap();
    k.refresh_placements().await.unwrap();
    assert_eq!(
        k.list(&actors[1], "occurrences", ListQuery::default())
            .await,
        Err(PortError::Forbidden)
    );
    assert_eq!(
        k.list(&actors[0], "occurrences", ListQuery::default())
            .await
            .unwrap()
            .len(),
        1
    );

    drop(k);
    db.drop_all(&[&eu]).await;
}

/// One shared tenant with a coordinator, its kernel and the admin connection.
async fn one_tenant(
    db: &TestDb,
) -> (
    crate::Kernel,
    super::fixtures::TenantFx,
    kernel_api::RequestCtx,
    tokio_postgres::Client,
) {
    let admin = db.admin().await;
    let t = seed_tenant(&admin, "public").await;
    add_tenant(&admin, t.id.0, "shared", None, None).await;
    let dir = Arc::new(StaticDirectory::default());
    let a = Uuid::new_v4();
    dir.insert(
        t.id,
        ActorId(a),
        PrincipalInfo::single("coordinator", vec![t.org.net], vec![]),
    );
    let c = ctx(t.id, a);
    (db.kernel(dir, NOW, 2, &[]), t, c, admin)
}

/// S1c: the schema comes from the live placement row, not from the app cache. A tenant moved to its own schema
/// while the cache still says "shared" is served from the new schema at once.
#[tokio::test]
async fn stale_cache_does_not_pick_the_schema() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (k, t, c, admin) = one_tenant(&db).await;
    k.create(&c, "occurrences", occ(t.org.sites[0][0]))
        .await
        .unwrap();
    assert_eq!(
        k.list(&c, "occurrences", ListQuery::default())
            .await
            .unwrap()
            .len(),
        1
    );
    // Switch the row to an own schema holding only the org tree (no occurrences yet); the kernel's cache is
    // fresh for 60 s and still says shared.
    admin
        .batch_execute("SELECT kernel_create_tenant_schema('tenant_moved')")
        .await
        .unwrap();
    admin
        .execute(
            "INSERT INTO tenant_moved.org_closure SELECT * FROM public.org_closure WHERE tenant_id = $1",
            &[&t.id.0],
        )
        .await
        .unwrap();
    // The units move with the closure (a site is a `ref: org_unit`, G-PCA2-9b).
    admin
        .execute(
            "INSERT INTO tenant_moved.org_units SELECT * FROM public.org_units WHERE tenant_id = $1",
            &[&t.id.0],
        )
        .await
        .unwrap();
    admin
        .execute(
            "UPDATE tenants SET placement = 'own_schema', schema_name = 'tenant_moved' WHERE id = $1",
            &[&t.id.0],
        )
        .await
        .unwrap();
    {
        let tx = k.begin(t.id, false).await.unwrap();
        let n: i64 = tx
            .raw()
            .query_one(
                "SELECT count(*) FROM occurrences WHERE tenant_id = $1",
                &[&t.id.0],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(n, 0, "raw read in the live schema");
        tx.rollback().await.unwrap();
    }
    assert_eq!(
        k.list(&c, "occurrences", ListQuery::default())
            .await
            .unwrap()
            .len(),
        0,
        "served from the live placement"
    );
    k.create(&c, "occurrences", occ(t.org.sites[0][0]))
        .await
        .unwrap();
    let n: i64 = admin
        .query_one(
            "SELECT count(*) FROM tenant_moved.occurrences WHERE tenant_id = $1",
            &[&t.id.0],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(n, 1, "the write landed in the new schema");
    drop(k);
    db.drop_all(&[]).await;
}

/// S1c: a move holds the tenant's advisory lock EXCLUSIVE; writes are refused at once with `tenant.moving`,
/// reads go on, and writes resume when the lock is released. No cache refresh is involved.
#[tokio::test]
async fn move_lock_refuses_writes_without_waiting() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (k, t, c, admin) = one_tenant(&db).await;
    k.create(&c, "occurrences", occ(t.org.sites[0][0]))
        .await
        .unwrap();
    admin.batch_execute("BEGIN").await.unwrap();
    admin
        .execute(
            "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text, 0))",
            &[&t.id.0],
        )
        .await
        .unwrap();
    let started = std::time::Instant::now();
    let r = k.create(&c, "occurrences", occ(t.org.sites[0][0])).await;
    match r {
        Err(PortError::Unavailable(reason)) => assert_eq!(reason.code, "tenant.moving"),
        other => panic!("expected tenant.moving, got {other:?}"),
    }
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "refused without waiting"
    );
    assert_eq!(
        k.list(&c, "occurrences", ListQuery::default())
            .await
            .unwrap()
            .len(),
        1
    );
    admin.batch_execute("COMMIT").await.unwrap();
    k.create(&c, "occurrences", occ(t.org.sites[0][0]))
        .await
        .unwrap();
    drop(k);
    db.drop_all(&[]).await;
}

/// The own-schema search path is the schema only: no `public` fallback inside a tenant transaction.
#[tokio::test]
async fn own_schema_search_path_has_no_public_fallback() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    admin
        .batch_execute("SELECT kernel_create_tenant_schema('tenant_solo')")
        .await
        .unwrap();
    let t = seed_tenant(&admin, "tenant_solo").await;
    add_tenant(&admin, t.id.0, "own_schema", Some("tenant_solo"), None).await;
    let k = db.kernel(Arc::new(StaticDirectory::default()), NOW, 1, &[]);
    for write in [false, true] {
        let tx = k.begin(t.id, write).await.unwrap();
        let sp: String = tx
            .raw()
            .query_one("SHOW search_path", &[])
            .await
            .unwrap()
            .get(0);
        assert_eq!(sp, "tenant_solo", "write={write}");
        tx.rollback().await.unwrap();
    }
    drop(k);
    db.drop_all(&[]).await;
}
