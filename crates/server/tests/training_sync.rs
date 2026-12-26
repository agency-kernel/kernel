//! Who is enrolled on an agency's training platform, and when (ADR 044, c-training-platform part 2), on the real kernel
//! with the simulated platform: only the people the pack names, once each, that a person who leaves is removed, and that
//! no removal is lost.
#![cfg(feature = "testkit")]

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use adapter_training::simulator::{self, KEY, Simulator};
use adapter_training::{Gate, Service};
use base64::Engine;
use kernel::connections::ConnectionPut;
use kernel::secrets::{Keyring, SecretValue};
use kernel::testkit::TestDb;
use kernel::training::{Enrolment, EnrolmentReport};
use kernel::{Kernel, SystemClock};
use kernel_api::training::{Trainee, Training};
use kernel_api::{
    ActorId, Clock, DateTime, PortError, PortResult, Reason, RequestCtx, TenantId, TimeDelta, Utc,
    Uuid,
};
use serde_json::{Value as J, json};

/// The gate, whose platform can be out of reach, or do the work and lose the answer.
struct Shaky {
    gate: Gate<Arc<Kernel>>,
    down: AtomicBool,
    mute: AtomicBool,
    enrolled: AtomicUsize,
    withdrawn: AtomicUsize,
}

impl Shaky {
    fn no_answer() -> PortResult<()> {
        Err(PortError::Unavailable(Reason::new("training.unavailable")))
    }
    async fn answer(&self, call: impl Future<Output = PortResult<()>>) -> PortResult<()> {
        if self.down.load(Ordering::SeqCst) {
            return Self::no_answer();
        }
        let done = call.await;
        if self.mute.load(Ordering::SeqCst) {
            return Self::no_answer();
        }
        done
    }
}

struct Platform(Arc<Shaky>);

impl Training for Platform {
    async fn enrol(&self, ctx: &RequestCtx, person: &Trainee) -> PortResult<()> {
        self.0.enrolled.fetch_add(1, Ordering::SeqCst);
        self.0.answer(self.0.gate.enrol(ctx, person)).await
    }
    async fn withdraw(&self, ctx: &RequestCtx, key: Uuid) -> PortResult<()> {
        self.0.withdrawn.fetch_add(1, Ordering::SeqCst);
        self.0.answer(self.0.gate.withdraw(ctx, key)).await
    }
}

struct W {
    db: TestDb,
    k: Arc<Kernel>,
    clock: Arc<testkit::ControlledClock>,
    platform: Simulator,
    shaky: Arc<Shaky>,
    sync: Enrolment<Platform>,
}

struct Agency {
    tenant: TenantId,
    net: Uuid,
    admin: RequestCtx,
}

fn at(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let key = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
    let k = Arc::new(
        db.kernel(clock.clone())
            .with_manifest(manifest::tutoring())
            .with_providers(vec![simulator::DECLARATION])
            .unwrap()
            .with_secrets(Keyring::parse(&format!("k1:{key}")).unwrap()),
    );
    let platform = Simulator::default();
    let services: Vec<Box<dyn Service>> = vec![Box::new(platform.clone())];
    let shaky = Arc::new(Shaky {
        gate: Gate::new(k.clone(), services),
        down: Default::default(),
        mute: Default::default(),
        enrolled: Default::default(),
        withdrawn: Default::default(),
    });
    let sync = Enrolment::new(k.clone(), Platform(shaky.clone()));
    Some(W {
        db,
        k,
        clock,
        platform,
        shaky,
        sync,
    })
}

impl W {
    async fn set(&self, a: &Agency, key: &str, v: J) {
        self.k.set_tenant_setting(&a.admin, key, v).await.unwrap();
    }

    /// An agency that enrols who teaches remotely or on site, at noon (UTC) on 1 March.
    async fn agency(&self, key: &str) -> Agency {
        let tenant = TenantId(Uuid::new_v4());
        self.db.add_tenant(tenant, true).await;
        let net = Uuid::new_v4();
        self.db
            .add_org_named(tenant, &[(net, None, "Network")])
            .await;
        let who = ActorId(Uuid::new_v4());
        self.db
            .bootstrap_member(tenant, who, net, "coordinator", &[net])
            .await;
        let a = Agency {
            tenant,
            net,
            admin: RequestCtx::user(tenant, who),
        };
        self.clock.set(tenant, at("2027-03-01T12:00:00Z"));
        let put = ConnectionPut {
            provider: simulator::ID.into(),
            settings: Default::default(),
            off: None,
        };
        self.k
            .put_connection(&a.admin, "training", put)
            .await
            .unwrap();
        self.k
            .set_secret(&a.admin, KEY.0, SecretValue::new(key))
            .await
            .unwrap();
        let t = tenant.0;
        self.db
            .exec(&format!(
                "UPDATE tenant_connections SET state = 'on' WHERE tenant_id = '{t}'"
            ))
            .await;
        self.set(
            &a,
            "training.groups",
            json!(["remote=online", "in_person=site"]),
        )
        .await;
        self.set(&a, "training.enrol", json!(true)).await;
        a
    }

    async fn person(&self, a: &Agency, first: &str, kind: &str) -> Uuid {
        let (t, net, id) = (a.tenant.0, a.net, Uuid::new_v4());
        self.db
            .exec(&format!(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, email, modes) VALUES \
                 ('{t}', '{id}', '{net}', '{first}', 'Martin', '{kind}', '{first}@example.test', '[\"remote\"]')"
            ))
            .await;
        id
    }

    async fn update(&self, person: Uuid, set: &str) {
        self.db
            .exec(&format!(
                "UPDATE individuals SET {set} WHERE id = '{person}'"
            ))
            .await;
    }

    async fn rows(&self, a: &Agency, which: &str) -> i64 {
        let t = a.tenant.0;
        self.db
            .scalar(&format!(
                "SELECT count(*) FROM training_people WHERE tenant_id = '{t}' AND {which}"
            ))
            .await
    }

    async fn run(&self, a: &Agency) -> EnrolmentReport {
        self.sync.run_once(a.tenant).await.unwrap()
    }

    /// The round of a day in March, each a little later than the day before: a day has passed.
    async fn day(&self, a: &Agency, day: u32) -> EnrolmentReport {
        self.clock
            .set(a.tenant, at(&format!("2027-03-{day:02}T12:{day:02}:00Z")));
        self.run(a).await
    }

    /// The name in the address and the groups of everyone on the platform of `key`.
    fn there(&self, key: &str) -> BTreeSet<String> {
        let people = self.platform.people(key);
        let of = |e: &simulator::Enrolled| {
            let groups: Vec<&str> = e.groups.iter().map(String::as_str).collect();
            let name = e.email.split('@').next().unwrap();
            format!("{name} {}", groups.join("+"))
        };
        people.values().map(of).collect()
    }
}

fn set_of(v: &[&str]) -> BTreeSet<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn calls(n: &AtomicUsize) -> usize {
    n.swap(0, Ordering::SeqCst)
}

#[tokio::test]
async fn the_people_of_the_pack_are_enrolled_once_and_the_ones_who_left_removed() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.agency("key-a").await, w.agency("key-b").await);
    let ana = w.person(&a, "ana", "tutor").await;
    let leo = w.person(&a, "leo", "tutor").await;
    w.person(&a, "mia", "learner").await;
    let old = w.person(&a, "old", "tutor").await;
    w.update(old, "status = 'archived'").await;
    w.person(&b, "bea", "tutor").await;
    let r = w.run(&a).await;
    assert_eq!(w.there("key-a"), set_of(&["ana online", "leo online"]));
    assert_eq!(
        (r.enrolled, r.removed, r.failed),
        (2, 0, 0),
        "SOMEONE THE PACK DOES NOT NAME WAS QUEUED"
    );
    assert!(w.there("key-b").is_empty(), "ANOTHER AGENCY'S PEOPLE");
    w.run(&b).await;
    assert_eq!(w.there("key-b"), set_of(&["bea online"]));
    // The platform knows no record's id.
    let keys = w.platform.people("key-a");
    assert!(!keys.contains_key(&ana) && !keys.contains_key(&leo));
    // Nothing is due an hour later.
    w.clock
        .set(a.tenant, w.clock.now(a.tenant) + TimeDelta::hours(1));
    assert_eq!(
        w.run(&a).await,
        EnrolmentReport::default(),
        "ASKED AGAIN AT EVERY ROUND"
    );
    // A new mode and a departure reach the platform the day after.
    w.update(ana, "modes = '[\"in_person\"]'").await;
    w.update(leo, "status = 'archived'").await;
    let r = w.day(&a, 2).await;
    assert_eq!(
        (r.enrolled, r.removed),
        (1, 1),
        "A PERSON WHO LEFT STAYED ON THE PLATFORM: {r:?}"
    );
    assert_eq!(w.there("key-a"), set_of(&["ana site"]));
    assert_eq!(w.rows(&a, "true").await, 1);
    w.db.drop_db().await;
}

#[tokio::test]
async fn nobody_new_is_enrolled_while_it_is_off_and_who_leaves_is_still_removed() {
    let Some(w) = world().await else { return };
    let a = w.agency("key-a").await;
    let ana = w.person(&a, "ana", "tutor").await;
    w.set(&a, "training.enrol", json!(false)).await;
    w.run(&a).await;
    assert_eq!(w.rows(&a, "true").await, 0, "SOMEONE IS QUEUED WHILE OFF");
    w.set(&a, "training.enrol", json!(true)).await;
    w.run(&a).await;
    assert_eq!(w.there("key-a"), set_of(&["ana online"]));
    w.set(&a, "training.enrol", json!(false)).await;
    w.person(&a, "leo", "tutor").await;
    calls(&w.shaky.enrolled);
    let r = w.day(&a, 2).await;
    assert_eq!(
        (r.left, calls(&w.shaky.enrolled)),
        (1, 0),
        "THE PLATFORM WAS ASKED WHILE OFF"
    );
    assert_eq!(w.there("key-a"), set_of(&["ana online"]));
    w.update(ana, "kind = 'staff'").await;
    assert_eq!(w.day(&a, 3).await.removed, 1);
    assert!(
        w.there("key-a").is_empty(),
        "A PERSON WHO LEFT STAYED ENROLLED BECAUSE ENROLMENT IS OFF"
    );
    w.db.drop_db().await;
}

/// Switching enrolment on must not write to everyone who has taught for years.
#[tokio::test]
async fn people_taken_on_already_are_enrolled_only_when_the_agency_asks() {
    let Some(w) = world().await else { return };
    let a = w.agency("key-a").await;
    let ana = w.person(&a, "ana", "tutor").await;
    let leo = w.person(&a, "leo", "tutor").await;
    w.update(leo, "record_validated_on = '2025-09-01'").await;
    w.run(&a).await;
    assert_eq!(w.there("key-a"), set_of(&["ana online"]));
    assert_eq!(
        w.rows(&a, "true").await,
        1,
        "A PERSON VALIDATED LONG AGO WAS QUEUED"
    );
    // Validated since: she keeps her place, and is not asked for again.
    w.update(ana, "record_validated_on = '2027-03-01'").await;
    calls(&w.shaky.enrolled);
    assert_eq!(w.day(&a, 2).await.left, 1);
    assert_eq!(calls(&w.shaky.enrolled), 0);
    assert_eq!(w.there("key-a"), set_of(&["ana online"]));
    w.set(&a, "training.enrol_settled", json!(true)).await;
    w.day(&a, 3).await;
    assert_eq!(w.there("key-a"), set_of(&["ana online", "leo online"]));
    w.db.drop_db().await;
}

#[tokio::test]
async fn a_mode_without_a_group_takes_the_person_out() {
    let Some(w) = world().await else { return };
    let a = w.agency("key-a").await;
    let ana = w.person(&a, "ana", "tutor").await;
    let leo = w.person(&a, "leo", "tutor").await;
    w.update(leo, "email = ''").await;
    w.run(&a).await;
    assert_eq!(w.there("key-a"), set_of(&["ana online"]));
    let why = |code: &str| format!("NOT enrolled AND reason->>'code' = '{code}'");
    assert_eq!(
        w.rows(&a, &why("training.no_email")).await,
        1,
        "NOBODY CAN SEE WHY A PERSON IS NOT ENROLLED"
    );
    w.set(&a, "training.groups", json!(["remote=online"])).await;
    w.update(ana, "modes = '[\"in_person\"]'").await;
    let r = w.day(&a, 2).await;
    assert!(
        w.there("key-a").is_empty(),
        "A PERSON WITH NO GROUP LEFT STAYED ENROLLED: {r:?}"
    );
    assert_eq!(w.rows(&a, &why("training.no_group")).await, 1);
    // Nobody is taken out twice.
    calls(&w.shaky.withdrawn);
    w.day(&a, 3).await;
    assert_eq!(calls(&w.shaky.withdrawn), 0);
    // The group is back: so is she.
    w.set(
        &a,
        "training.groups",
        json!(["remote=online", "in_person=site"]),
    )
    .await;
    w.day(&a, 4).await;
    assert_eq!(w.there("key-a"), set_of(&["ana site"]));
    assert_eq!(w.rows(&a, "enrolled AND reason IS NULL").await, 1);
    w.db.drop_db().await;
}

#[tokio::test]
async fn a_lost_answer_or_a_platform_down_for_days_loses_no_removal() {
    let Some(w) = world().await else { return };
    let a = w.agency("key-a").await;
    let ana = w.person(&a, "ana", "tutor").await;
    // Enrolled there, and the answer never came.
    w.shaky.mute.store(true, Ordering::SeqCst);
    assert_eq!(w.run(&a).await.failed, 1);
    w.shaky.mute.store(false, Ordering::SeqCst);
    assert_eq!(w.there("key-a"), set_of(&["ana online"]));
    w.update(ana, "status = 'archived'").await;
    // The platform is down for longer than the tries last.
    w.shaky.down.store(true, Ordering::SeqCst);
    for hour in 13..24 {
        w.clock
            .set(a.tenant, at(&format!("2027-03-01T{hour}:59:00Z")));
        w.run(&a).await;
    }
    assert_eq!(
        w.rows(&a, "state = 'dead'").await,
        1,
        "A REMOVAL WAS LOST AFTER A LOST ANSWER"
    );
    w.shaky.down.store(false, Ordering::SeqCst);
    for day in 2..4 {
        w.day(&a, day).await;
    }
    assert!(w.there("key-a").is_empty());
    assert_eq!(w.rows(&a, "true").await, 0);
    w.db.drop_db().await;
}

/// The row says nothing of the person, whatever happened to it.
#[tokio::test]
async fn the_queue_holds_nothing_of_the_person() {
    let Some(w) = world().await else { return };
    let a = w.agency("key-a").await;
    w.person(&a, "ana", "tutor").await;
    let leaked =
        "(training_people.*)::text ILIKE '%ana%' OR (training_people.*)::text ILIKE '%martin%'";
    for down in [true, false] {
        w.shaky.down.store(down, Ordering::SeqCst);
        w.day(&a, 2 + u32::from(!down)).await;
        assert_eq!(w.rows(&a, "true").await, 1);
        assert_eq!(w.rows(&a, &format!("({leaked})")).await, 0);
    }
    w.db.drop_db().await;
}

/// Whoever has not finished is reminded after the days the agency sets, a number of times, and not once they have.
#[tokio::test]
async fn who_has_not_finished_is_reminded_and_not_for_ever() {
    let Some(w) = world().await else { return };
    let a = w.agency("key-a").await;
    let ana = w.person(&a, "ana", "tutor").await;
    let user = ActorId(Uuid::new_v4());
    w.db.bootstrap_member(a.tenant, user, a.net, "tutor", &[])
        .await;
    w.update(ana, &format!("actor_id = '{}'", user.0)).await;
    let sent = async || {
        let t = a.tenant.0;
        let runner = kernel::Automations::new(w.k.clone());
        runner.drain(a.tenant).await.unwrap();
        let q = format!(
            "SELECT count(*) FROM deliveries WHERE tenant_id = '{t}' AND recipient_id = '{}' \
             AND template = 'message.training.reminder'",
            user.0
        );
        w.db.scalar(&q).await
    };
    w.run(&a).await;
    let since = "individuals WHERE training_since = '2027-03-01' AND training_reminders IS NULL";
    let n = w.db.scalar(&format!("SELECT count(*) FROM {since}")).await;
    assert_eq!(n, 1, "the day of the enrolment is noted");
    w.day(&a, 9).await;
    assert_eq!(sent().await, 0, "REMINDED THOUGH NO REMINDER IS SET");
    w.set(&a, "training.remind_days", json!(10)).await;
    w.set(&a, "training.remind_times", json!(2)).await;
    w.day(&a, 10).await;
    assert_eq!(sent().await, 0, "REMINDED TOO EARLY");
    w.day(&a, 11).await;
    assert_eq!(sent().await, 1, "NO REMINDER AFTER THE DAYS SET");
    w.day(&a, 20).await;
    assert_eq!(sent().await, 1, "REMINDED TOO EARLY");
    w.day(&a, 21).await;
    assert_eq!(sent().await, 2);
    w.day(&a, 31).await;
    assert_eq!(
        sent().await,
        2,
        "REMINDED MORE OFTEN THAN THE AGENCY ALLOWS"
    );
    // Finished in between: nothing more, whatever the agency allows.
    w.set(&a, "training.remind_times", json!(5)).await;
    w.update(ana, "trained_on = '2027-03-31'").await;
    w.clock.set(a.tenant, at("2027-04-20T12:00:00Z"));
    w.run(&a).await;
    assert_eq!(sent().await, 2, "REMINDED AFTER THE TRAINING");
    w.db.drop_db().await;
}
