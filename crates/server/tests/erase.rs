//! Erasing a person (ADR 048), as the server runs it. Real database.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{Clock, TenantId, Uuid};
use server::worker::{Jobs, Rounds};
use server::{AppState, DevAuth};

#[tokio::test]
async fn the_worker_erases_who_is_due() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let m = manifest::tutoring();
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel_on(clock.clone(), m)),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let (tenant, site) = (TenantId(Uuid::new_v4()), Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    db.add_org(tenant, &[(site, None)]).await;
    let (t, record) = (tenant.0, Uuid::new_v4());
    db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind) \
         VALUES ('{t}', '{record}', '{site}', 'Ann', 'Example', 'tutor'); \
         INSERT INTO erasures (tenant_id, id, person_id, record_id, asked_by, asked_at, due_at) \
         VALUES ('{t}', '{}', '{record}', '{record}', '{}', now() - interval '15 days', now() - interval '1 day')",
        Uuid::new_v4(),
        Uuid::new_v4()
    ))
    .await;

    let jobs = Jobs::new(&s).unwrap();
    assert_eq!(jobs.round().await, Vec::<String>::new());
    let left = "SELECT count(*) FROM individuals WHERE first_name = 'Ann'";
    assert_eq!(db.scalar(left).await, 0, "THE WORKER ERASES NOBODY");
    // The last look comes an hour after the start.
    let over = "SELECT count(*) FROM erasures WHERE ended_at IS NOT NULL";
    assert_eq!(db.scalar(over).await, 0);
    db.exec("UPDATE erasures SET started_at = started_at - interval '1 hour', next_at = NULL")
        .await;
    assert_eq!(jobs.round().await, Vec::<String>::new());
    assert_eq!(db.scalar(over).await, 1);
    drop((jobs, s));
    db.drop_db().await;
}
