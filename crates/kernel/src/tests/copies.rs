//! ADR 048 decision 3: how the values of an ended bulk job go (`crate::copies`). What the routes answer afterwards is in
//! the server's `bulk` and `bulk_create` tests.
use kernel_api::TenantId;
use serde_json::{Value as J, json};
use uuid::Uuid;

use crate::testkit::TestDb;

async fn owner(db: &TestDb) -> tokio_postgres::Client {
    super::harness::connect(&db.owner_url().parse().unwrap()).await
}

/// An ended bulk job of `t`, with `more` in its spec.
async fn ended(db: &TestDb, t: TenantId, more: J) -> Uuid {
    let id = Uuid::now_v7();
    let mut spec = json!({
        "tenant": t.0, "actor": t.0, "subject": t.0, "cause": "user", "command": "cancel",
        "items": [{ "id": t.0, "inputs": { "detail": "Quillfeather" } }],
    });
    let spec_map = spec.as_object_mut().unwrap();
    spec_map.extend(more.as_object().unwrap().clone());
    owner(db)
        .await
        .execute(
            "INSERT INTO jobs (tenant_id, id, kind, flow, version, job_key, entity, spec, event, state, next_at, planned_at) \
             VALUES ($1, $2, 'bulk', 'bulk', 0, $3, 'occurrence', $4, '{}', 'done', now(), now())",
            &[&t.0, &id, &id.to_string(), &spec],
        )
        .await
        .unwrap();
    id
}

async fn spec(db: &TestDb, id: Uuid) -> J {
    owner(db)
        .await
        .query_one("SELECT spec FROM jobs WHERE id = $1", &[&id])
        .await
        .unwrap()
        .get(0)
}

/// Two workers find the same job: the one that comes second, or while the first is at it, leaves it alone. Emptied
/// twice, its digest would be one of nothing, and its own file would be refused.
#[tokio::test]
async fn a_job_is_emptied_once() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let t = TenantId(Uuid::new_v4());
    db.add_tenant(t, true).await;
    let k = db.kernel(std::sync::Arc::new(crate::SystemClock));
    let (a, b) = (
        ended(&db, t, json!({})).await,
        ended(&db, t, json!({})).await,
    );
    let other = db
        .hold(&format!("SELECT 1 FROM jobs WHERE id = '{a}' FOR UPDATE"))
        .await;
    let meanwhile =
        tokio::time::timeout(std::time::Duration::from_secs(2), k.k_empty_bulk(t, a)).await;
    assert!(
        matches!(meanwhile, Ok(Ok(0))),
        "A WORKER WAITS FOR THE JOB ANOTHER ONE HAS: {meanwhile:?}"
    );
    other.release().await;
    assert_eq!(k.k_empty_bulk(t, a).await.unwrap(), 1);
    let first = spec(&db, a).await;
    assert_eq!(
        k.k_empty_bulk(t, a).await.unwrap(),
        0,
        "A JOB IS EMPTIED TWICE"
    );
    assert_eq!(spec(&db, a).await, first);
    k.k_empty_bulk(t, b).await.unwrap();
    assert_ne!(
        spec(&db, b).await["digest"],
        first["digest"],
        "THE DIGEST TELLS THAT TWO JOBS HAD THE SAME FILE"
    );
}

/// One job nobody can read (written by another version) is said, and the others still let their people go.
#[tokio::test]
async fn an_unreadable_job_does_not_keep_the_others() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let t = TenantId(Uuid::new_v4());
    db.add_tenant(t, true).await;
    let k = db.kernel(std::sync::Arc::new(crate::SystemClock));
    let odd = ended(&db, t, json!({ "unheard_of": 1 })).await;
    let good = ended(&db, t, json!({})).await;
    assert!(odd < good, "the unreadable one comes first");
    let said = k.purge_copies(t).await;
    assert_eq!(
        spec(&db, good).await["items"][0].get("inputs"),
        Some(&json!({})),
        "AN UNREADABLE JOB KEEPS THE OTHERS' PEOPLE"
    );
    assert!(said.is_err(), "AN UNREADABLE JOB IS NOT SAID");
}
