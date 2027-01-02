//! What every sync with an outside service has from its shared round (kernel `sync.rs`), shown on the training platform's: a
//! row is one worker's, a failed one waits, and a worker that stops leaves nothing held.
#![cfg(feature = "testkit")]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kernel::Stop;
use kernel::testkit::TestDb;
use kernel::training::Enrolment;
use kernel_api::training::{Trainee, Training};
use kernel_api::{
    ActorId, Clock, PortError, PortResult, Reason, RequestCtx, TenantId, TimeDelta, Uuid,
};
use serde_json::json;

/// What happens while the platform is asked.
enum During {
    Nothing,
    /// Another worker takes every other row.
    Taken,
    Stop(Stop),
    /// No answer comes.
    Hang,
    Fail,
}

struct Platform {
    db: Arc<TestDb>,
    during: Mutex<During>,
    asked: AtomicUsize,
}

#[derive(Clone)]
struct Asked(Arc<Platform>);

impl Training for Asked {
    async fn enrol(&self, _: &RequestCtx, person: &Trainee) -> PortResult<()> {
        self.ask(person.key).await
    }
    async fn withdraw(&self, _: &RequestCtx, key: Uuid) -> PortResult<()> {
        self.ask(key).await
    }
}

impl Asked {
    async fn ask(&self, mine: Uuid) -> PortResult<()> {
        let p = &self.0;
        p.asked.fetch_add(1, Ordering::SeqCst);
        let during = std::mem::replace(&mut *p.during.lock().unwrap(), During::Nothing);
        match during {
            During::Nothing => {}
            During::Taken => {
                let other = Uuid::new_v4();
                p.db.exec(&format!(
                    "UPDATE training_people SET lease_owner = '{other}' WHERE id <> '{mine}'"
                ))
                .await;
            }
            During::Stop(s) => s.request(),
            During::Hang => std::future::pending().await,
            During::Fail => {
                return Err(PortError::Unavailable(Reason::new("training.unavailable")));
            }
        }
        Ok(())
    }
}

struct W {
    db: Arc<TestDb>,
    clock: Arc<testkit::ControlledClock>,
    tenant: TenantId,
    platform: Arc<Platform>,
    sync: Enrolment<Asked>,
    stop: Stop,
}

/// An agency with two people to enrol.
async fn world() -> Option<W> {
    let db = Arc::new(TestDb::new().await?);
    let clock = Arc::new(testkit::ControlledClock::new(Arc::new(kernel::SystemClock)));
    let k = Arc::new(db.kernel(clock.clone()).with_manifest(manifest::tutoring()));
    let (tenant, net) = (TenantId(Uuid::new_v4()), Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    db.add_org_named(tenant, &[(net, None, "Network")]).await;
    let who = ActorId(Uuid::new_v4());
    for role in ["manager", "coordinator"] {
        db.bootstrap_member(tenant, who, net, role, &[net]).await;
    }
    clock.set(tenant, "2027-03-01T12:00:00Z".parse().unwrap());
    let admin = RequestCtx::user(tenant, who);
    k.set_tenant_setting(&admin, "training.enrol", json!(true))
        .await
        .unwrap();
    for first in ["ana", "bo"] {
        let (t, id) = (tenant.0, Uuid::new_v4());
        db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, email, modes) VALUES \
             ('{t}', '{id}', '{net}', '{first}', 'Martin', 'tutor', '{first}@example.test', '[\"remote\"]')"
        ))
        .await;
    }
    let platform = Arc::new(Platform {
        db: db.clone(),
        during: Mutex::new(During::Nothing),
        asked: Default::default(),
    });
    let stop = Stop::default();
    let sync = Enrolment::new(k, Asked(platform.clone())).with_stop(stop.clone());
    Some(W {
        db,
        clock,
        tenant,
        platform,
        sync,
        stop,
    })
}

impl W {
    fn during(&self, d: During) {
        *self.platform.during.lock().unwrap() = d;
    }

    /// How many times the platform was asked in all.
    fn asked(&self) -> usize {
        self.platform.asked.load(Ordering::SeqCst)
    }

    async fn held(&self) -> i64 {
        let sql = "SELECT count(*) FROM training_people WHERE state = 'sending'";
        self.db.scalar(sql).await
    }
}

#[tokio::test]
async fn a_row_another_worker_took_is_left_to_it() {
    let Some(w) = world().await else { return };
    w.during(During::Taken);
    let r = w.sync.run_once(w.tenant).await.unwrap();
    assert_eq!(
        w.asked(),
        1,
        "A ROW ANOTHER WORKER HAS WAS WORKED ON TOO: {r:?}"
    );
    assert_eq!((r.enrolled, r.failed), (1, 0), "{r:?}");
    assert_eq!(w.held().await, 1, "the other worker's row was touched");
}

/// A removal writes nothing before it asks: only the round's own look at the lease keeps two workers apart.
#[tokio::test]
async fn a_removal_another_worker_took_is_left_to_it() {
    let Some(w) = world().await else { return };
    let r = w.sync.run_once(w.tenant).await.unwrap();
    assert_eq!((w.asked(), r.enrolled), (2, 2), "{r:?}");
    w.db.exec("UPDATE individuals SET status = 'archived'")
        .await;
    let later = w.clock.now(w.tenant) + TimeDelta::days(2);
    w.clock.set(w.tenant, later);
    w.during(During::Taken);
    let r = w.sync.run_once(w.tenant).await.unwrap();
    assert_eq!(
        w.asked(),
        3,
        "A ROW ANOTHER WORKER HAS WAS REMOVED TOO: {r:?}"
    );
    assert_eq!((r.removed, r.failed), (1, 0), "{r:?}");
}

#[tokio::test]
async fn a_worker_told_to_stop_starts_no_other_row_and_holds_none() {
    let Some(w) = world().await else { return };
    w.during(During::Stop(w.stop.clone()));
    w.sync.run_once(w.tenant).await.unwrap();
    assert_eq!(w.asked(), 1, "A STOPPED WORKER WENT ON TO THE NEXT ROW");
    assert_eq!(w.held().await, 0, "A STOPPED WORKER KEPT A ROW");
    assert!(w.sync.run_all().await.is_empty(), "A STOPPED WORKER BEGAN");
}

#[tokio::test]
async fn a_worker_cut_in_a_call_gives_back_what_it_held() {
    let Some(w) = world().await else { return };
    w.during(During::Hang);
    let round = tokio::time::timeout(Duration::from_secs(3), w.sync.run_once(w.tenant));
    assert!(round.await.is_err());
    assert_eq!(w.held().await, 2);
    let given = w.sync.release_held().await;
    assert!(
        matches!(&given[..], [(t, Ok(2))] if *t == w.tenant),
        "{given:?}"
    );
    assert_eq!(w.held().await, 0, "ROWS STAY HELD BY A WORKER THAT ENDED");
}

#[tokio::test]
async fn a_failed_row_says_why_and_waits_before_the_next_try() {
    let Some(w) = world().await else { return };
    w.during(During::Fail);
    let r = w.sync.run_once(w.tenant).await.unwrap();
    assert_eq!((r.enrolled, r.failed), (1, 1), "{r:?}");
    let why = "SELECT count(*) FROM training_people WHERE state = 'pending' \
               AND reason->>'code' = 'training.unavailable'";
    assert_eq!(w.db.scalar(why).await, 1, "WHY IT FAILED IS NOT KEPT");
    // Under the shortest wait there is by default, and past what two readings of the clock differ by.
    let soon = w.clock.now(w.tenant) + TimeDelta::seconds(5);
    w.clock.set(w.tenant, soon);
    w.sync.run_once(w.tenant).await.unwrap();
    assert_eq!(w.asked(), 2, "A FAILED ROW WAS TRIED AGAIN AT ONCE");
    let later = w.clock.now(w.tenant) + TimeDelta::hours(2);
    w.clock.set(w.tenant, later);
    let r = w.sync.run_once(w.tenant).await.unwrap();
    assert_eq!((w.asked(), r.enrolled), (3, 1), "NEVER TRIED AGAIN: {r:?}");
}
