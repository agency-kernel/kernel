//! Operators see the state of every tenant's provider connections and nothing else of them; a tenant whose database
//! does not answer never hides the others.
use std::sync::Arc;

use kernel_api::TenantId;
use kernel_api::connections::ConnectionState;
use uuid::Uuid;

use crate::platform::Operator;
use crate::testkit::TestDb;
use crate::{FixedClock, Kernel};

const ISS: &str = "https://id.example.test";

async fn operator(db: &TestDb, k: &Kernel, role: &str) -> Operator {
    db.exec(&format!(
        "INSERT INTO platform_operators (id, issuer, subject, email, role)
         VALUES (gen_random_uuid(), '{ISS}', '{role}', '{role}@example.test', '{role}')"
    ))
    .await;
    k.operator_sign_in(ISS, role).await.expect("operator")
}

async fn connect(db: &TestDb, t: TenantId, kind: &str, state: &str, failure: &str) {
    db.exec(&format!(
        "INSERT INTO tenant_connections (tenant_id, id, kind, provider, state, settings, version, proven, last_failure, changed_by)
         VALUES ('{}', gen_random_uuid(), '{kind}', '{kind}-one', '{state}', '{{\"host\": \"kept-private\"}}', 3, true, \
         nullif('{failure}', ''), gen_random_uuid())",
        t.0
    ))
    .await;
}

#[tokio::test]
async fn operators_see_the_state_of_every_tenants_connections_and_no_more() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (a, b) = (TenantId(Uuid::new_v4()), TenantId(Uuid::new_v4()));
    db.add_tenant(a, true).await;
    db.add_tenant(b, true).await;
    connect(&db, a, "email", "failing", "connection.refused").await;
    connect(&db, a, "sms", "testing", "").await;
    connect(&db, b, "email", "on", "").await;
    db.exec(&format!(
        "UPDATE tenants SET suspended_at = now() WHERE id = '{}'",
        b.0
    ))
    .await;
    let k = db.kernel(Arc::new(FixedClock(0)));
    let mut any = None;
    for role in ["platform_admin", "support", "read_only"] {
        let by = operator(&db, &k, role).await;
        let l = k.provider_health(&by).await.expect("the list");
        let of = |t: TenantId| {
            let h = l.iter().find(|h| h.tenant.id == t.0).expect("listed");
            h.connections.as_ref().expect("reachable")
        };
        let seen: Vec<_> = of(a)
            .iter()
            .map(|(kind, c)| (kind.as_str(), c.state, c.last_failure.as_deref()))
            .collect();
        assert_eq!(
            seen,
            [
                (
                    "email",
                    ConnectionState::Failing,
                    Some("connection.refused")
                ),
                ("sms", ConnectionState::Testing, None),
            ]
        );
        assert_eq!(of(b)["email"].state, ConnectionState::On, "a suspended one");
        assert_eq!(
            of(b).len(),
            1,
            "ANOTHER TENANT'S CONNECTION in a tenant's list"
        );
        assert!(
            !format!("{l:?}").contains("kept-private"),
            "A SETTING SHOWN"
        );
        any = Some(by);
    }
    let by = any.unwrap().with_role("owner");
    assert_eq!(
        k.provider_health(&by)
            .await
            .map(|l| l.len())
            .map_err(|e| e.reason().code),
        Err("platform.not_allowed".into()),
        "the connections answered a role without the view action"
    );
    db.drop_db().await;
}

#[tokio::test]
async fn a_tenant_whose_database_is_down_hides_no_other() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let a = TenantId(Uuid::new_v4());
    db.add_tenant(a, true).await;
    connect(&db, a, "email", "on", "").await;
    let k = db.kernel(Arc::new(FixedClock(0)));
    let by = operator(&db, &k, "read_only").await;
    let away = Uuid::new_v4();
    db.exec(&format!(
        "INSERT INTO tenants (id, name, environment, placement, database_key) VALUES ('{away}', 'away', 'test', 'own_database', 'away')"
    ))
    .await;
    let l = k
        .provider_health(&by)
        .await
        .expect("ONE DATABASE DOWN hid every tenant");
    let of = |id: Uuid| l.iter().find(|h| h.tenant.id == id).expect("listed");
    let why = of(away).connections.as_ref().expect_err("down");
    assert!(why.contains("no pool"), "WHY IT IS DOWN is not told: {why}");
    assert_eq!(of(a.0).connections.as_ref().unwrap().len(), 1);
    db.drop_db().await;
}

/// Down without saying so: the address takes the connection and nothing ever answers.
#[tokio::test]
async fn a_database_that_never_answers_stalls_no_list() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let a = TenantId(Uuid::new_v4());
    db.add_tenant(a, true).await;
    connect(&db, a, "email", "on", "").await;
    let silent = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = |key: String| {
        let at = silent.local_addr().unwrap();
        (key, format!("postgres://x@{at}/x"))
    };
    // Four databases of three tenants each: 4 s at the same time, 16 s in turn.
    let keys = (1..=4).map(|n| url(format!("silent{n}")));
    let k = db.kernel_with(Arc::new(FixedClock(0)), keys.collect());
    let by = operator(&db, &k, "read_only").await;
    db.exec(
        "INSERT INTO tenants (id, name, environment, placement, database_key)
         SELECT gen_random_uuid(), 'silent ' || n, 'test', 'own_database', 'silent' || (1 + n % 4) FROM generate_series(1, 12) n",
    )
    .await;
    let (started, wait) = (
        std::time::Instant::now(),
        std::time::Duration::from_secs(30),
    );
    let l = tokio::time::timeout(wait, k.provider_health(&by))
        .await
        .expect("A SILENT DATABASE stalled the whole list")
        .expect("the list");
    assert!(
        started.elapsed().as_secs() < 10,
        "ONE SILENT DATABASE AFTER ANOTHER was waited for"
    );
    let why: Vec<&String> = l
        .iter()
        .filter_map(|h| h.connections.as_ref().err())
        .collect();
    let told = |w: &str| why.iter().filter(|y| y.contains(w)).count();
    assert_eq!((l.len(), why.len()), (13, 12));
    assert_eq!(
        (told("in time"), told("before")),
        (8, 4),
        "A DATABASE THAT IS DOWN was waited for once per tenant: {why:?}"
    );
    drop(silent);
    db.drop_db().await;
}
