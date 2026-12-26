//! A suspended tenant is closed to all its people at once, whatever a server has cached, and says no more than an
//! unknown one. Every refusal comes after the positive case on the same data (GQ1).
use std::path::Path;
use std::sync::Arc;

use kernel_api::{ActorId, PortResult, RequestCtx, TenantId};
use serde_json::json;
use uuid::Uuid;

use crate::platform::Operator;
use crate::platform::audit::{AuditPage, AuditScope};
use crate::testkit::TestDb;
use crate::tests::harness;
use crate::{FixedClock, Kernel, SettingsChange, StaticDirectory};

const ISS: &str = "https://id.example.test";

fn code<T: std::fmt::Debug>(r: PortResult<T>) -> String {
    r.expect_err("refused").reason().code
}

fn kernel(db: &TestDb) -> Kernel {
    db.kernel(Arc::new(FixedClock(0)))
}

async fn operator(db: &TestDb, k: &Kernel, role: &str) -> Operator {
    db.exec(&format!(
        "INSERT INTO platform_operators (id, issuer, subject, email, role)
         VALUES (gen_random_uuid(), '{ISS}', '{role}', '{role}@example.test', '{role}')"
    ))
    .await;
    k.operator_sign_in(ISS, role).await.expect("operator")
}

/// A tenant with one admin, whose account signs in.
async fn tenant(db: &TestDb, subject: &str) -> RequestCtx {
    let id = TenantId(Uuid::new_v4());
    db.add_tenant(id, true).await;
    let (net, a) = (Uuid::new_v4(), ActorId(Uuid::new_v4()));
    db.add_org(id, &[(net, None)]).await;
    db.bootstrap_member(id, a, net, "coordinator", &[net]).await;
    db.exec(&format!(
        "WITH x AS (INSERT INTO accounts (id, issuer, subject) VALUES (gen_random_uuid(), '{ISS}', '{subject}') RETURNING id)
         INSERT INTO account_links (tenant_id, id, account_id, actor_id)
         SELECT '{}', gen_random_uuid(), id, '{}' FROM x",
        id.0, a.0
    ))
    .await;
    RequestCtx::user(id, a)
}

fn change(version: i64) -> SettingsChange {
    SettingsChange {
        version,
        values: [("tenant.time_zone".to_string(), Some(json!("Europe/Paris")))].into(),
        reason: None,
        confirmed: Default::default(),
    }
}

#[tokio::test]
async fn a_suspended_tenant_is_closed_at_once_and_opens_again() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (a, b) = (tenant(&db, "a").await, tenant(&db, "b").await);
    let k = kernel(&db);
    // Another server: it has read the tenants and trusts its cache for a minute.
    let other = kernel(&db);
    let by = operator(&db, &k, "platform_admin").await;
    for (ctx, who) in [(&a, "a"), (&b, "b")] {
        assert_eq!(other.sign_in(ctx.tenant, ISS, who).await, Ok(ctx.actor));
        other
            .change_settings(ctx, change(0), false)
            .await
            .expect("open");
    }
    assert_eq!(other.tenant_ids().await.unwrap().len(), 2);

    let t = k
        .set_tenant_suspended(&by, a.tenant, true, "unpaid")
        .await
        .expect("suspended");
    assert!(t.suspended_at.is_some());
    let stranger = tenant_nobody_has();
    for k in [&k, &other] {
        let closed = k.sign_in(a.tenant, ISS, "a").await;
        assert!(closed.is_err(), "SIGN-IN to a suspended tenant");
        assert_eq!(
            closed,
            k.sign_in(stranger.tenant, ISS, "a").await,
            "A SUSPENDED TENANT told apart from an unknown one"
        );
        for (what, got) in [
            ("read", k.settings(&a).await.map(|_| ())),
            (
                "write",
                k.change_settings(&a, change(1), false).await.map(|_| ()),
            ),
            (
                "the log",
                k.tenant_audit(&a, AuditPage::default()).await.map(|_| ()),
            ),
        ] {
            assert!(got.is_err(), "SUSPENDED TENANT OPENED: {what}");
        }
        // The other tenant is untouched.
        k.settings(&b).await.expect("the other tenant is open");
        assert_eq!(k.sign_in(b.tenant, ISS, "b").await, Ok(b.actor));
    }
    assert_eq!(
        other.tenant_ids().await.unwrap(),
        [b.tenant],
        "BACKGROUND WORK visits a suspended tenant"
    );

    k.set_tenant_suspended(&by, a.tenant, false, "paid")
        .await
        .expect("reopened");
    for k in [&k, &other] {
        k.settings(&a).await.expect("open again");
        assert_eq!(k.sign_in(a.tenant, ISS, "a").await, Ok(a.actor));
    }
    db.drop_db().await;
}

fn tenant_nobody_has() -> RequestCtx {
    RequestCtx::user(TenantId(Uuid::new_v4()), ActorId(Uuid::new_v4()))
}

#[tokio::test]
async fn only_a_platform_admin_suspends_and_each_change_has_its_row() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let a = tenant(&db, "a").await;
    let k = kernel(&db);
    let by = operator(&db, &k, "platform_admin").await;
    let row = "SELECT count(*) FROM audit_log";
    for role in ["support", "read_only"] {
        let o = operator(&db, &k, role).await;
        assert_eq!(k.tenants(&o).await.expect("the list").len(), 1);
        for on in [true, false] {
            assert_eq!(
                k.set_tenant_suspended(&o, a.tenant, on, "why")
                    .await
                    .map(|t| t.suspended_at)
                    .map_err(|e| e.reason().code),
                Err("platform.not_allowed".into()),
                "SUSPENDED by a {role} operator"
            );
        }
    }
    assert_eq!(
        k.tenants(&by.clone().with_role("owner"))
            .await
            .map(|l| l.len())
            .map_err(|e| e.reason().code),
        Err("platform.not_allowed".into()),
        "the tenants list answered a role without the view action"
    );
    assert_eq!(
        code(k.set_tenant_suspended(&by, a.tenant, true, " ").await),
        "field.missing"
    );
    let nobody = tenant_nobody_has().tenant;
    assert_eq!(
        code(k.set_tenant_suspended(&by, nobody, true, "why").await),
        "platform.unknown_tenant"
    );
    assert_eq!(db.scalar(row).await, 0, "a refused change left a row");

    // Twice each: the second changes nothing, keeps the first date and writes no row.
    let first = k
        .set_tenant_suspended(&by, a.tenant, true, "unpaid")
        .await
        .unwrap();
    let again = k
        .set_tenant_suspended(&by, a.tenant, true, "again")
        .await
        .unwrap();
    assert_eq!(first, again);
    // The operator reads the log of a suspended tenant.
    let log = k
        .platform_audit(&by, AuditScope::Tenant(a.tenant), AuditPage::default())
        .await
        .expect("the log of a suspended tenant");
    assert_eq!(
        log.len(),
        1,
        "A SUSPENSION WITHOUT its audit row, or with two"
    );
    for _ in 0..2 {
        k.set_tenant_suspended(&by, a.tenant, false, "paid")
            .await
            .unwrap();
    }
    let log = k
        .tenant_audit(&a, AuditPage::default())
        .await
        .expect("the tenant's own log");
    let told: Vec<_> = log
        .iter()
        .map(|e| {
            json!([
                e.action,
                e.object,
                e.from,
                e.to,
                e.reason,
                e.reason_generated,
                e.by_operator,
                e.actor == by.id(),
                e.actor_email
            ])
        })
        .collect();
    let (open, closed) = (json!({ "suspended": false }), json!({ "suspended": true }));
    let mail = "platform_admin@example.test";
    assert_eq!(
        told,
        [
            json!([
                "tenant.set_status",
                "tenant",
                closed,
                open,
                "paid",
                false,
                true,
                true,
                mail
            ]),
            json!([
                "tenant.set_status",
                "tenant",
                open,
                closed,
                "unpaid",
                false,
                true,
                true,
                mail
            ]),
        ],
        "SUSPENSION ROWS the tenant's admin reads"
    );
    db.drop_db().await;
}

/// An own-database tenant: its own row closes it, the shared one is what the list and the workers read.
#[tokio::test]
async fn a_tenant_in_its_own_database_is_suspended_there_too() {
    let Some(db) = harness::TestDb::new().await else {
        return;
    };
    let eu = format!("{}_eu", db.name);
    db.create_database(&eu).await;
    let (shared, own) = (db.admin().await, db.admin_on(&eu).await);
    let id = Uuid::new_v4();
    for c in [&shared, &own] {
        crate::tests::fixtures::add_tenant(c, id, "own_database", None, Some("eu")).await;
    }
    shared
        .batch_execute(&format!(
            "INSERT INTO platform_operators (id, issuer, subject, email, role)
             VALUES (gen_random_uuid(), '{ISS}', 'op', 'op@example.test', 'platform_admin')"
        ))
        .await
        .unwrap();
    let k = db.kernel(
        Arc::new(StaticDirectory::default()),
        crate::tests::fixtures::NOW,
        2,
        &[("eu", eu.as_str())],
    );
    let by = k.operator_sign_in(ISS, "op").await.unwrap();
    let t = TenantId(id);
    let q = "SELECT (SELECT count(*) FROM tenants WHERE suspended_at IS NOT NULL), (SELECT count(*) FROM audit_log)";
    for (on, want) in [(true, 1i64), (false, 0)] {
        let item = k
            .set_tenant_suspended(&by, t, on, "why")
            .await
            .expect("set");
        for (c, what) in [(&shared, "shared"), (&own, "own")] {
            let n: i64 = c.query_one(q, &[]).await.unwrap().get(0);
            assert_eq!(n, want, "SUSPENSION NOT SET in the {what} database");
        }
        assert_eq!(item.suspended_at.is_some(), on);
        assert_eq!(k.begin(t, false).await.is_err(), on);
    }
    let rows: i64 = own.query_one(q, &[]).await.unwrap().get(1);
    assert_eq!(rows, 2, "the tenant's log is with its data");
    // A run that stopped after the tenant's own database: asking again brings the shared row up to it.
    own.batch_execute("UPDATE tenants SET suspended_at = now()")
        .await
        .unwrap();
    let item = k
        .set_tenant_suspended(&by, t, true, "again")
        .await
        .expect("again");
    assert!(item.suspended_at.is_some(), "the shared row stayed behind");
    db.drop_all(&[&eu]).await;
}

/// The app role may set `suspended_at` of a tenant and nothing else: neither where it lives, on a new one too, nor its name.
#[tokio::test]
async fn the_app_role_changes_nothing_else_of_a_tenant() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let a = tenant(&db, "a").await;
    let k = kernel(&db);
    for (sql, ok) in [
        ("UPDATE public.tenants SET suspended_at = NULL", true),
        ("UPDATE public.tenants SET placement = 'moving'", false),
        ("UPDATE public.tenants SET environment = 'test'", false),
        ("UPDATE public.tenants SET name = 'x'", false),
        (
            "INSERT INTO public.tenants (id, name, placement) VALUES (gen_random_uuid(), 'x', 'moving')",
            false,
        ),
        ("DELETE FROM public.tenants", false),
    ] {
        let tx = k.begin(a.tenant, true).await.expect("transaction");
        let e = tx.raw().batch_execute(sql).await.err();
        let denied = e.is_some_and(|e| e.code().is_some_and(|c| c.code() == "42501"));
        assert_eq!(denied, !ok, "TENANT ROW changed by the app role: {sql}");
        let _ = tx.rollback().await;
    }
    db.drop_db().await;
}

/// The way into a suspended tenant, and the one that adds a tenant, are the platform module's alone.
#[test]
fn only_the_platform_module_opens_a_suspended_tenant() {
    fn walk(d: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(d).expect("source folder") {
            let p = e.expect("entry").path();
            if p.is_dir() {
                walk(&p, out);
            } else if std::fs::read_to_string(&p).is_ok_and(|s| {
                ["begin_as_operator", "tenant_ctx_for", "begin_new"]
                    .iter()
                    .any(|w| s.contains(w))
            }) {
                out.push(p.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = vec![];
    walk(&src, &mut found);
    let root = format!("{}/", src.to_string_lossy());
    let (inside, outside): (Vec<_>, Vec<_>) = found
        .iter()
        .map(|p| p.trim_start_matches(&root))
        .filter(|p| !p.starts_with("tests/"))
        .partition(|p| p.starts_with("platform/") || *p == "db/tx.rs");
    // Seven: the packs dry run (platform/packs.rs) reads a suspended tenant's config too, read-only.
    assert_eq!(inside.len(), 7, "the callers were not read: {inside:?}");
    assert_eq!(
        outside,
        Vec::<&str>::new(),
        "A SUSPENDED TENANT OPENED outside the platform module"
    );
}
