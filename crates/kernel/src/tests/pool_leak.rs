//! One-connection pool: a session-level leftover (the S1 hazard) must show nothing, and an unfinished tenant
//! transaction must never go back to the pool.
use std::sync::Arc;

use kernel_api::{ActorId, ListQuery, Records, Value};
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::db::tx::TenantTx;
use crate::{PrincipalInfo, StaticDirectory};

// The hazard under test: session-level settings. The only place they may appear (marked for the lint scan).
const LEFTOVER_TENANT: &str = "SELECT set_config('app.tenant_id', $1, false)"; // lint-allow
const LEFTOVER_STAMP: &str =
    "SELECT set_config('app.tenant_at', extract(epoch FROM now())::text, false)"; // lint-allow

#[tokio::test]
async fn session_leftover_returns_zero_rows() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let a = seed_tenant(&admin, "public").await;
    let b = seed_tenant(&admin, "public").await;
    for t in [&a, &b] {
        add_tenant(&admin, t.id.0, "shared", None, None).await;
        for i in 0..3 {
            let o = Occ {
                site: t.org.sites[0][0],
                provider: t.tutors[0],
                beneficiary: t.children[0],
                substitute: None,
                status: "planned",
                starts_at: NOW + i,
            };
            insert_occ(&admin, "public", t.id, &o).await;
        }
    }
    // The naive policy from S1, for contrast: it trusts any value of app.tenant_id.
    admin
        .batch_execute(&format!(
            "CREATE TABLE hazard_naive (tenant_id uuid NOT NULL);
             ALTER TABLE hazard_naive ENABLE ROW LEVEL SECURITY; ALTER TABLE hazard_naive FORCE ROW LEVEL SECURITY;
             CREATE POLICY naive ON hazard_naive USING (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
             GRANT SELECT ON hazard_naive TO kernel_app;
             INSERT INTO hazard_naive VALUES ('{}');",
            a.id
        ))
        .await
        .unwrap();

    let cb = Uuid::new_v4();
    let dir = Arc::new(StaticDirectory::default());
    dir.insert(
        b.id,
        ActorId(cb),
        PrincipalInfo {
            roles: vec!["coordinator".into()],
            scope: vec![b.org.net],
            children: vec![],
        },
    );
    let k = db.kernel(dir, NOW, 1, &[]);
    let pool = k.router.pool(crate::placement::SHARED);

    // A buggy caller leaves tenant A in the session, stamp included, and returns the connection.
    let leftover_pid: i32 = {
        let c = pool.get().await.unwrap();
        let tid = a.id.to_string();
        c.query(LEFTOVER_TENANT, &[&tid]).await.unwrap();
        c.batch_execute(LEFTOVER_STAMP).await.unwrap();
        c.query_one("SELECT pg_backend_pid()", &[])
            .await
            .unwrap()
            .get(0)
    };

    let count = |sql: &'static str| async move {
        let c = pool.get().await.unwrap();
        let pid: i32 = c
            .query_one("SELECT pg_backend_pid()", &[])
            .await
            .unwrap()
            .get(0);
        let n: i64 = c.query_one(sql, &[]).await.unwrap().get(0);
        let left: Option<String> = c
            .query_one("SELECT current_setting('app.tenant_id', true)", &[])
            .await
            .unwrap()
            .get(0);
        (pid, n, left)
    };
    let (pid, naive, left) = count("SELECT count(*) FROM hazard_naive").await;
    assert_eq!(pid, leftover_pid, "one-connection pool: same connection");
    assert_eq!(
        left.as_deref(),
        Some(a.id.to_string().as_str()),
        "the leftover is really there"
    );
    assert_eq!(naive, 1, "the naive policy leaks tenant A's row");
    let (_, n, _) = count("SELECT count(*) FROM occurrences").await;
    assert_eq!(n, 0, "the fail-closed policy shows nothing");

    // The kernel on the same connection sees exactly tenant B, and the leftover still shows nothing afterwards.
    let rows = k
        .list(&ctx(b.id, cb), "occurrences", ListQuery::default())
        .await
        .unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|r| r["tenant_id"] == Value::Uuid(b.id.0)));
    let (pid, n, _) = count("SELECT count(*) FROM occurrences").await;
    assert_eq!((pid, n), (leftover_pid, 0));

    // An unfinished TenantTx is discarded, not returned mid-transaction.
    let (p, _) = k.router.route(b.id).await.unwrap();
    let tx = TenantTx::begin(p, b.id, false).await.unwrap();
    let in_tx: i32 = tx
        .raw()
        .query_one("SELECT pg_backend_pid()", &[])
        .await
        .unwrap()
        .get(0);
    drop(tx);
    let (pid, n, left) = count("SELECT count(*) FROM occurrences").await;
    assert_ne!(pid, in_tx, "a dropped transaction's connection is closed");
    assert_eq!((n, left), (0, None));

    drop(k);
    db.drop_all(&[]).await;
}

/// One server connection, reached either through the kernel's own pool of one (transaction pooling simulated) or
/// through PgBouncer in transaction mode with a server pool of one (`KERNEL_TEST_PGBOUNCER`).
enum Conn {
    Pooled(deadpool_postgres::Object),
    Direct(tokio_postgres::Client),
}

impl std::ops::Deref for Conn {
    type Target = tokio_postgres::Client;
    fn deref(&self) -> &tokio_postgres::Client {
        match self {
            Conn::Pooled(o) => o,
            Conn::Direct(c) => c,
        }
    }
}

/// (backend pid, tenant setting, stamp setting) as a raw client of the shared connection sees them.
async fn context(c: &Conn) -> (i32, Option<String>, Option<String>) {
    let r = c
        .query_one(
            "SELECT pg_backend_pid(), nullif(current_setting('app.tenant_id', true), ''), \
                    nullif(current_setting('app.tenant_at', true), '')",
            &[],
        )
        .await
        .unwrap();
    (r.get(0), r.get(1), r.get(2))
}

/// Two tenants' requests, interleaved and concurrent, over one server connection: each sees exactly its own rows,
/// and after every kernel transaction the connection carries no tenant context (it was transaction-local). Then a
/// session-level leftover of tenant A on that connection: the kernel still serves B exactly, and a raw query sees
/// nothing.
async fn two_tenants_over_one_connection(
    db: &TestDb,
    k: Arc<crate::Kernel>,
    a: &TenantFx,
    b: &TenantFx,
    actors: (Uuid, Uuid),
    raw: impl AsyncFn() -> Conn,
) {
    let want = |t: &TenantFx| if t.id == a.id { 3 } else { 5 };
    let mut runs = vec![];
    for i in 0..24 {
        let (t, actor) = if i % 2 == 0 {
            (a, actors.0)
        } else {
            (b, actors.1)
        };
        let (k, id, n) = (k.clone(), t.id, want(t));
        runs.push(tokio::spawn(async move {
            let rows = k
                .list(&ctx(id, actor), "occurrences", ListQuery::default())
                .await
                .unwrap();
            assert_eq!(rows.len(), n, "tenant {id} saw {} rows", rows.len());
            assert!(
                rows.iter().all(|r| r["tenant_id"] == Value::Uuid(id.0)),
                "tenant {id} saw another tenant's row"
            );
        }));
    }
    for r in runs {
        r.await.unwrap();
    }
    let c = raw().await;
    let (pid, tenant, stamp) = context(&c).await;
    assert_eq!(
        (tenant, stamp),
        (None, None),
        "the pooled connection carries a tenant context after the kernel's transactions"
    );
    drop(c);
    let pids: Vec<i32> = {
        let mut v = vec![];
        for _ in 0..3 {
            v.push(context(&raw().await).await.0);
        }
        v
    };
    assert!(
        pids.iter().all(|p| *p == pid),
        "one server connection: {pid} {pids:?}"
    );
    let backends = db
        .admin()
        .await
        .query_one(
            "SELECT count(*) FROM pg_stat_activity WHERE usename = 'kernel_app' AND datname = current_database()",
            &[],
        )
        .await
        .unwrap()
        .get::<_, i64>(0);
    assert_eq!(backends, 1, "the app role used one server connection");

    // A buggy client leaves tenant A in the session of that connection.
    let c = raw().await;
    let tid = a.id.to_string();
    c.query(LEFTOVER_TENANT, &[&tid]).await.unwrap();
    c.batch_execute(LEFTOVER_STAMP).await.unwrap();
    drop(c);
    let c = raw().await;
    let (p, left, _) = context(&c).await;
    assert_eq!(
        (p, left.as_deref()),
        (pid, Some(tid.as_str())),
        "the leftover is really there"
    );
    let n: i64 = c
        .query_one("SELECT count(*) FROM occurrences", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(n, 0, "a raw query on the leftover sees nothing");
    drop(c);
    let rows = k
        .list(&ctx(b.id, actors.1), "occurrences", ListQuery::default())
        .await
        .unwrap();
    assert_eq!(rows.len(), 5);
    assert!(rows.iter().all(|r| r["tenant_id"] == Value::Uuid(b.id.0)));
}

/// Tenants A (3 rows) and B (5 rows) and a coordinator of each.
async fn two_tenants(db: &TestDb) -> (TenantFx, TenantFx, Arc<StaticDirectory>, (Uuid, Uuid)) {
    let admin = db.admin().await;
    let a = seed_tenant(&admin, "public").await;
    let b = seed_tenant(&admin, "public").await;
    let dir = Arc::new(StaticDirectory::default());
    let mut actors = vec![];
    for (t, n) in [(&a, 3), (&b, 5)] {
        add_tenant(&admin, t.id.0, "shared", None, None).await;
        for i in 0..n {
            let o = Occ {
                site: t.org.sites[0][0],
                provider: t.tutors[0],
                beneficiary: t.children[0],
                substitute: None,
                status: "planned",
                starts_at: NOW + i,
            };
            insert_occ(&admin, "public", t.id, &o).await;
        }
        let actor = Uuid::new_v4();
        dir.insert(
            t.id,
            ActorId(actor),
            PrincipalInfo {
                roles: vec!["coordinator".into()],
                scope: vec![t.org.net],
                children: vec![],
            },
        );
        actors.push(actor);
    }
    (a, b, dir, (actors[0], actors[1]))
}

/// Transaction pooling simulated: the kernel's pool has one connection, so every transaction of both tenants runs
/// on it, one after the other.
#[tokio::test]
async fn two_tenants_over_one_pooled_connection_never_share_context() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (a, b, dir, actors) = two_tenants(&db).await;
    let k = Arc::new(db.kernel(dir, NOW, 1, &[]));
    let pool = k.router.pool(crate::placement::SHARED).clone();
    two_tenants_over_one_connection(&db, k.clone(), &a, &b, actors, async || {
        Conn::Pooled(pool.get().await.unwrap())
    })
    .await;
    drop(k);
    db.drop_all(&[]).await;
}

/// The same through a real PgBouncer in transaction mode whose server pool has one connection
/// (`KERNEL_TEST_PGBOUNCER`, host:port in front of `KERNEL_TEST_DB`, `tools/cloud-test/setup.sh pgbouncer`). The
/// kernel keeps eight client connections, so transactions of both tenants interleave on the one server
/// connection as they would in production.
#[tokio::test]
async fn two_tenants_through_pgbouncer_never_share_context() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let Some(url) = db.pooler_url(&db.name) else {
        db.drop_all(&[]).await;
        return;
    };
    let (a, b, dir, actors) = two_tenants(&db).await;
    let k = Arc::new(db.kernel_at(&url, dir, NOW, 8));
    let cfg: tokio_postgres::Config = url.parse().unwrap();
    two_tenants_over_one_connection(&db, k.clone(), &a, &b, actors, async || {
        Conn::Direct(super::harness::connect(&cfg).await)
    })
    .await;
    drop(k);
    db.drop_all(&[]).await;
}
