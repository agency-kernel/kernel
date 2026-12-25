//! The operators' home page: counts that agree with the lists behind them, for whoever may see those lists.
use std::sync::Arc;

use kernel_api::TenantId;
use uuid::Uuid;

use crate::platform::Operator;
use crate::platform::overview::Overview;
use crate::testkit::TestDb;
use crate::{FixedClock, Kernel};

const ISS: &str = "https://id.example.test";

async fn operator(db: &TestDb, k: &Kernel, name: &str, role: &str) -> Operator {
    db.exec(&format!(
        "INSERT INTO platform_operators (id, issuer, subject, email, role)
         VALUES (gen_random_uuid(), '{ISS}', '{name}', '{name}@example.test', '{role}')"
    ))
    .await;
    k.operator_sign_in(ISS, name).await.expect("operator")
}

#[tokio::test]
async fn the_overview_counts_what_the_lists_show() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let k = db.kernel(Arc::new(FixedClock(0)));
    let ann = operator(&db, &k, "ann", "platform_admin").await;
    let ben = operator(&db, &k, "ben", "platform_admin").await;
    let (a, b) = (TenantId(Uuid::new_v4()), TenantId(Uuid::new_v4()));
    let none = k.platform_overview(&ann).await.expect("empty");
    assert_eq!(none, Overview::default());
    db.add_tenant(a, true).await;
    db.add_tenant(b, true).await;
    // Per tenant: one that runs, one ended, one over, one that waits, one nobody answered in time.
    for t in [a, b] {
        for (minutes, then) in [
            (10, ""),
            (
                10,
                "ended_at = now(), ended_by = id, ended_by_operator = true",
            ),
            (
                10,
                "starts_at = now() - interval '1 hour', ends_at = now() - interval '50 minutes'",
            ),
            (60, ""),
            (60, "lapses_at = now() - interval '1 minute'"),
        ] {
            let g = k
                .request_support(&ann, t, minutes, "r")
                .await
                .expect("asked");
            if !then.is_empty() {
                db.exec(&format!(
                    "UPDATE support_grants SET {then} WHERE id = '{}'",
                    g.id
                ))
                .await;
            }
        }
    }
    // Of the requests one waits; the others are confirmed, ended, lapsed or used.
    let ask = async |email: &str| {
        k.invite_operator(&ann, email, "support", "r")
            .await
            .expect("asked")
            .id
    };
    ask("waits@example.test").await;
    let live = ask("live@example.test").await;
    let ended = ask("ended@example.test").await;
    let late = ask("late@example.test").await;
    let used = ask("used@example.test").await;
    for id in [live, used] {
        k.countersign_operator(&ben, id, "r")
            .await
            .expect("confirmed");
    }
    k.join_operators(used, ISS, "used", Some("used@example.test"))
        .await
        .expect("joined");
    k.end_operator_request(&ben, ended, "r")
        .await
        .expect("ended");
    db.exec(&format!(
        "UPDATE operator_requests SET lapses_at = now() - interval '1 minute' WHERE id = '{late}'"
    ))
    .await;
    // A suspended tenant's grants still count: they are in the list, and still to be ended.
    k.set_tenant_suspended(&ann, b, true, "r")
        .await
        .expect("suspended");

    let want = Overview {
        tenants_active: 1,
        tenants_suspended: 1,
        support_live: 2,
        support_waiting: 2,
        operator_requests_waiting: 1,
        unreachable: 0,
    };
    for role in ["platform_admin", "support", "read_only"] {
        let o = k.platform_overview(&ann.clone().with_role(role)).await;
        assert_eq!(o.expect("the numbers"), want, "THE COUNTS are wrong");
    }
    let grants = k.support_grants(&ann, None).await.expect("the list");
    let requests = k.operator_requests(&ann).await.expect("the list");
    let of = |s: &str| grants.iter().filter(|g| g.state == s).count() as i64;
    assert_eq!(
        (of("live"), of("waiting")),
        (want.support_live, want.support_waiting),
        "THE LIST of grants says otherwise"
    );
    let waiting = requests.iter().filter(|q| q.state == "waiting").count();
    assert_eq!(waiting as i64, want.operator_requests_waiting);
    assert_eq!(
        k.platform_overview(&ann.with_role("owner"))
            .await
            .map_err(|e| e.reason().code),
        Err("platform.not_allowed".into()),
        "the overview answered a role without the view action"
    );
    db.drop_db().await;
}

#[tokio::test]
async fn a_tenant_whose_database_is_down_is_said_and_hides_no_count() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    // One database this server has no address for, and one that takes the connection and never answers.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("postgres://x@{}/x", silent.local_addr().unwrap());
    let k = db.kernel_with(
        Arc::new(FixedClock(0)),
        [("silent".to_string(), url)].into(),
    );
    let ann = operator(&db, &k, "ann", "support").await;
    let a = TenantId(Uuid::new_v4());
    db.add_tenant(a, true).await;
    k.request_support(&ann, a, 10, "r").await.expect("asked");
    db.exec(
        "INSERT INTO tenants (id, name, environment, placement, database_key)
         VALUES (gen_random_uuid(), 'away', 'test', 'own_database', 'away'),
           (gen_random_uuid(), 'silent', 'test', 'own_database', 'silent')",
    )
    .await;
    let wait = std::time::Duration::from_secs(10);
    let o = tokio::time::timeout(wait, k.platform_overview(&ann))
        .await
        .expect("A SILENT DATABASE stalled the numbers")
        .expect("ONE DATABASE DOWN hid every number");
    assert_eq!((o.tenants_active, o.support_live), (3, 1));
    assert_eq!(o.unreachable, 2, "A TENANT LEFT OUT and nothing says so");
    db.drop_db().await;
}
