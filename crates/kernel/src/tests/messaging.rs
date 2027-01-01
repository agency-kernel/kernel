//! Messaging guarantees on a real database (docs/messaging.md): exactly once per key under replay, races and
//! crashes; transactional enqueue; recipients from contact points; the environment rule; retries and dead letters;
//! quiet hours and rate limits from config. Each test that proves a protection also shows it failing without it
//! (or names the unit test that does).
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use adapter_channels::{CaptureChannels, ProviderStub};
use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::messaging::{ChannelMode, Channels, DeliveryIntent, Environment, Targets};
use kernel_api::{
    ActorId, Cause, Clock, PortError, Record, RecordId, Records, RequestCtx, TenantId, TimerJob,
    Value, Write,
};
use mod_occurrences::derived::Derivation;
use uuid::Uuid;

use crate::testkit::{ContactPoint, TestDb};
use crate::{DispatchReport, Dispatcher, Kernel};

struct MutClock(Mutex<DateTime<Utc>>);

impl Clock for MutClock {
    fn now(&self, _: TenantId) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }
}

impl MutClock {
    fn set(&self, t: DateTime<Utc>) {
        *self.0.lock().unwrap() = t;
    }
    fn advance(&self, d: TimeDelta) {
        *self.0.lock().unwrap() += d;
    }
}

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

const NOON: &str = "2026-12-01T12:00:00Z";
const PROVIDER: &str = "provider_late.tell_provider";
const FAMILY: &str = "provider_late.tell_family";
const BENEFICIARY: &str = "provider_late.tell_beneficiary";
const PURPOSE: &[&str] = &["session_updates"];

fn sms_on(k: &Arc<Kernel>, p: &Arc<ProviderStub>) -> Dispatcher {
    let cap: Arc<dyn Channels> = Arc::new(CaptureChannels::new());
    let a: Arc<dyn Channels> = p.clone();
    Dispatcher::new(k.clone(), cap)
        .unwrap()
        .with_adapter("sms", a)
}

struct W {
    db: TestDb,
    k: Arc<Kernel>,
    clock: Arc<MutClock>,
    tenant: TenantId,
    net: Uuid,
    admin: ActorId,
}

async fn world(env: Environment) -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, env == Environment::Test).await;
    db.set_environment(tenant, env).await;
    let net = Uuid::new_v4();
    db.add_org(tenant, &[(net, None)]).await;
    let admin = ActorId(Uuid::new_v4());
    db.bootstrap_admin(tenant, admin, net, &[net]).await;
    let clock = Arc::new(MutClock(Mutex::new(at(NOON))));
    let k = Arc::new(db.kernel(clock.clone()));
    Some(W {
        db,
        k,
        clock,
        tenant,
        net,
        admin,
    })
}

fn sys(t: TenantId) -> RequestCtx {
    RequestCtx::system(t, Cause::Timer)
}

/// Every read of one's messages holds a connection while it works out what to show: on a second one for the agency's
/// zone, as many readers at once as there are connections would all wait for ever. Here there is one.
#[tokio::test]
async fn reading_ones_messages_takes_one_connection() {
    let Some(w) = world(Environment::Test).await else {
        return;
    };
    let one = w.db.kernel_of(w.clock.clone(), manifest::tutoring(), 1);
    let ctx = RequestCtx::user(w.tenant, w.admin);
    let soon = std::time::Duration::from_secs(10);
    let wall = "INBOX CONNECTION: READING ONE'S MESSAGES WAITS FOR A SECOND CONNECTION";
    let page = tokio::time::timeout(soon, one.inbox(&ctx, false)).await;
    page.expect(wall).unwrap();
    let marked = tokio::time::timeout(soon, one.read_inbox(&ctx, None)).await;
    marked.expect(wall).unwrap();
    let failed = tokio::time::timeout(soon, one.failed_messages(&ctx)).await;
    failed.expect(wall).unwrap();
}

fn params(step: &str) -> serde_json::Value {
    if step == PROVIDER {
        serde_json::json!({ "starts_at": "2026-12-01T16:00:00+00:00" })
    } else {
        serde_json::json!({ "title": "Maths", "starts_at": "2026-12-01T16:00:00+00:00" })
    }
}

fn intent(step: &str, to: Uuid, record: Uuid, occurrence: &str) -> DeliveryIntent {
    DeliveryIntent {
        flow: "occurrence".into(),
        step: step.into(),
        recipient: to,
        record: RecordId(record),
        occurrence: occurrence.into(),
        params: params(step),
        targets: Targets::default(),
    }
}

impl W {
    async fn enqueue(&self, i: DeliveryIntent) -> Result<Record, PortError> {
        let mut v = self
            .k
            .batch(&sys(self.tenant), vec![Write::Deliver(Box::new(i))])
            .await?;
        Ok(v.remove(0))
    }
    async fn phone(&self, party: Uuid, number: &str) {
        self.db
            .add_contact_point(
                self.tenant,
                ContactPoint::verified(party, "sms", number, PURPOSE),
            )
            .await;
    }
    fn capture_dispatcher(&self) -> (Dispatcher, Arc<CaptureChannels>) {
        let c = Arc::new(CaptureChannels::new());
        let cap: Arc<dyn Channels> = c.clone();
        (Dispatcher::new(self.k.clone(), cap).unwrap(), c)
    }
    fn with_sms(&self, p: Arc<ProviderStub>) -> (Dispatcher, Arc<CaptureChannels>) {
        let (d, c) = self.capture_dispatcher();
        let a: Arc<dyn Channels> = p;
        (d.with_adapter("sms", a), c)
    }
    async fn setting(&self, key: &str, v: serde_json::Value) {
        self.k
            .set_tenant_setting(&RequestCtx::user(self.tenant, self.admin), key, v)
            .await
            .unwrap();
    }
    /// A second kernel on the same database with its own clock and platform settings (another instance).
    fn kernel_with(
        &self,
        clock: Arc<MutClock>,
        settings: &[(&str, serde_json::Value)],
    ) -> Arc<Kernel> {
        let mut k = self.db.kernel(clock);
        for (key, v) in settings {
            k = k.with_platform_setting(key, v.clone()).unwrap();
        }
        Arc::new(k)
    }
    async fn id_of(&self, i: DeliveryIntent) -> Uuid {
        match self.enqueue(i).await.unwrap()["id"] {
            Value::Uuid(u) => u,
            ref other => panic!("{other:?}"),
        }
    }
    async fn done(self) {
        self.db.drop_db().await;
    }
}

/// GM2: the same intent replayed N times is one row and one captured message; the unique key is what does it.
#[tokio::test]
async fn replay_is_one_row_and_one_send() {
    let Some(w) = world(Environment::Test).await else {
        return;
    };
    let (tutor, occ) = (Uuid::new_v4(), Uuid::new_v4());
    w.phone(tutor, "+15550100").await;
    let first = w.enqueue(intent(PROVIDER, tutor, occ, "t1")).await.unwrap();
    assert_eq!(first["duplicate"], Value::Bool(false));
    for _ in 0..4 {
        let again = w.enqueue(intent(PROVIDER, tutor, occ, "t1")).await.unwrap();
        assert_eq!(again["duplicate"], Value::Bool(true));
    }
    assert_eq!(w.db.deliveries(w.tenant).await.len(), 1);
    let (d, cap) = w.capture_dispatcher();
    assert_eq!(d.drain(w.tenant).await.unwrap().sent, 1);
    // Replaying after the send changes nothing either.
    for _ in 0..3 {
        w.enqueue(intent(PROVIDER, tutor, occ, "t1")).await.unwrap();
    }
    assert_eq!(d.drain(w.tenant).await.unwrap().sent, 0);
    let rows = w.db.deliveries(w.tenant).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, "sent");
    let got = cap.captured(w.tenant);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].address.as_deref(), Some("+15550100"));
    assert_eq!(
        got[0].idempotency_key,
        format!("{}/{}", w.tenant, rows[0].id)
    );
    // Another occurrence of the step, another recipient or another channel are other messages.
    w.enqueue(intent(PROVIDER, tutor, occ, "t2")).await.unwrap();
    w.enqueue(intent(FAMILY, tutor, occ, "t1")).await.unwrap();
    assert_eq!(w.db.deliveries(w.tenant).await.len(), 3);
    w.done().await;
}

/// The replay check can fail: without the unique index the same replay writes one row per call.
#[tokio::test]
async fn exactly_once_depends_on_the_unique_key() {
    let Some(w) = world(Environment::Test).await else {
        return;
    };
    w.db.drop_outbox_unique_key().await;
    let (tutor, occ) = (Uuid::new_v4(), Uuid::new_v4());
    for _ in 0..3 {
        w.enqueue(intent(PROVIDER, tutor, occ, "t1")).await.unwrap();
    }
    assert_eq!(
        w.db.deliveries(w.tenant).await.len(),
        3,
        "no code check stands in for the index"
    );
    w.done().await;
}

/// Transactional outbox: the row commits or rolls back with the command that causes it.
#[tokio::test]
async fn delivery_commits_with_its_command() {
    let Some(w) = world(Environment::Test).await else {
        return;
    };
    let (tutor, child) = (Uuid::new_v4(), Uuid::new_v4());
    let occ =
        w.k.create(
            &RequestCtx::user(w.tenant, w.admin),
            "occurrences",
            Record::from([
                ("site_id".into(), Value::Uuid(w.net)),
                ("provider_id".into(), Value::Uuid(tutor)),
                ("beneficiary_id".into(), Value::Uuid(child)),
                ("title".into(), Value::Text("Maths".into())),
                ("starts_at".into(), Value::Time(at("2026-12-01T16:00:00Z"))),
                ("ends_at".into(), Value::Time(at("2026-12-01T17:00:00Z"))),
            ]),
        )
        .await
        .unwrap();
    let id = match occ["id"] {
        Value::Uuid(u) => u,
        _ => panic!(),
    };
    let start = |status: &str| Write::Update {
        entity: "occurrences".into(),
        id: RecordId(id),
        // Created just above and never written since (the refused batch keeps nothing).
        fields: Record::from([
            ("status".into(), Value::Text(status.into())),
            ("version".into(), Value::Int(1)),
        ]),
    };
    // The delivery first, then a refused transition: nothing of the unit of work is kept.
    let r =
        w.k.batch(
            &sys(w.tenant),
            vec![
                Write::Deliver(Box::new(intent(PROVIDER, tutor, id, "a"))),
                start("archived"),
            ],
        )
        .await;
    assert!(matches!(r, Err(PortError::Refused(_))), "{r:?}");
    assert!(w.db.deliveries(w.tenant).await.is_empty());
    w.k.batch(
        &sys(w.tenant),
        vec![
            start("in_progress"),
            Write::Deliver(Box::new(intent(PROVIDER, tutor, id, "a"))),
        ],
    )
    .await
    .unwrap();
    assert_eq!(w.db.deliveries(w.tenant).await.len(), 1);
    w.done().await;
}

/// Only declared steps, typed payloads, declared targets and system principals enqueue.
#[tokio::test]
async fn enqueue_checks_step_payload_targets_and_principal() {
    let Some(w) = world(Environment::Test).await else {
        return;
    };
    let (p, r) = (Uuid::new_v4(), Uuid::new_v4());
    let code = |e: PortError| e.reason().code;
    let mut i = intent(PROVIDER, p, r, "x");
    i.step = "provider_late.tell_everyone".into();
    assert_eq!(
        code(w.enqueue(i).await.unwrap_err()),
        "messaging.unknown_step"
    );
    let mut i = intent(PROVIDER, p, r, "x");
    i.params = serde_json::json!({ "starts_at": 3 });
    assert_eq!(
        code(w.enqueue(i).await.unwrap_err()),
        "messaging.payload_invalid"
    );
    let mut i = intent(PROVIDER, p, r, "x");
    i.targets.mode = Some("hybrid".into());
    assert_eq!(
        code(w.enqueue(i).await.unwrap_err()),
        "config.unknown_target"
    );
    let user = RequestCtx::user(w.tenant, w.admin);
    let e =
        w.k.batch(
            &user,
            vec![Write::Deliver(Box::new(intent(PROVIDER, p, r, "x")))],
        )
        .await
        .unwrap_err();
    assert_eq!(
        e,
        PortError::Forbidden,
        "a user request cannot message anyone"
    );
    assert!(w.db.deliveries(w.tenant).await.is_empty());
    w.done().await;
}

/// Two dispatchers on the same outbox: every row reaches the provider exactly once (calls, not just effects).
#[tokio::test]
async fn racing_dispatchers_send_each_row_once() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    let n = 120;
    for i in 0..n {
        let tutor = Uuid::new_v4();
        w.phone(tutor, &format!("+1555010{:04}", i)).await;
        w.enqueue(intent(PROVIDER, tutor, Uuid::new_v4(), "t1"))
            .await
            .unwrap();
    }
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    let (d1, _) = w.with_sms(provider.clone());
    let (d2, _) = w.with_sms(provider.clone());
    let (a, b) = tokio::join!(d1.drain(w.tenant), d2.drain(w.tenant));
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a.sent + b.sent, n);
    let calls = provider.calls();
    let unique: BTreeSet<&String> = calls.iter().collect();
    assert_eq!(calls.len(), n, "no row was sent twice");
    assert_eq!(unique.len(), n);
    assert!(
        w.db.deliveries(w.tenant)
            .await
            .iter()
            .all(|r| r.state == "sent" && r.mode.as_deref() == Some("live"))
    );
    w.done().await;
}

/// A crash between send and mark: the lease expires, the next dispatcher asks the provider instead of sending, and
/// what the provider got is marked. One send, also for a provider that would not drop a repeat.
#[tokio::test]
async fn crash_between_send_and_mark_is_one_message() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    let tutor = Uuid::new_v4();
    w.phone(tutor, "+15550100").await;
    w.enqueue(intent(PROVIDER, tutor, Uuid::new_v4(), "t1"))
        .await
        .unwrap();
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    let (d1, _) = w.with_sms(provider.clone());
    let (d2, _) = w.with_sms(provider.clone());
    let claimed = d1.claim(w.tenant).await.unwrap();
    assert_eq!(claimed.len(), 1);
    d1.send_then_crash(w.tenant, &claimed[0]).await.unwrap();
    assert_eq!(w.db.deliveries(w.tenant).await[0].state, "sending");
    // While the lease holds nobody else takes the row.
    assert_eq!(d2.drain(w.tenant).await.unwrap().handled(), 0);
    // The holder died: its lease runs out (database time).
    w.db.expire_leases(w.tenant).await;
    let r = d2.drain(w.tenant).await.unwrap();
    assert_eq!(provider.calls().len(), 1, "SENT AGAIN AFTER A CRASH");
    assert_eq!(r.unknown, 1, "{r:?}");
    assert_eq!(w.db.deliveries(w.tenant).await[0].state, "unknown");
    w.clock.advance(TimeDelta::seconds(31));
    assert_eq!(d2.drain(w.tenant).await.unwrap().sent, 1);
    assert_eq!(provider.calls().len(), 1, "SENT AGAIN AFTER A CRASH");
    let row = &w.db.deliveries(w.tenant).await[0];
    assert_eq!((row.state.as_str(), &row.reason), ("sent", &None));
    // The crashed dispatcher, back with its stale claim, neither sends nor overwrites the row.
    assert_eq!(
        d1.deliver(w.tenant, &claimed[0]).await.unwrap(),
        crate::messaging::Outcome::LostLease
    );
    assert_eq!(provider.calls().len(), 1, "no send on a stale claim");
    assert_eq!(w.db.deliveries(w.tenant).await[0].state, "sent");
    w.done().await;
}

/// A crash before the send, on a first try and after a check that found nothing: the message is sent at once.
#[tokio::test]
async fn a_crash_before_the_send_loses_no_message() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    let tutor = Uuid::new_v4();
    w.phone(tutor, "+15550100").await;
    w.enqueue(intent(PROVIDER, tutor, Uuid::new_v4(), "t1"))
        .await
        .unwrap();
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    provider.time_out_next(&[false]);
    let (d, _) = w.with_sms(provider.clone());
    assert_eq!(d.claim(w.tenant).await.unwrap().len(), 1);
    w.db.expire_leases(w.tenant).await;
    let r = d.drain(w.tenant).await.unwrap();
    assert_eq!(provider.calls().len(), 1, "A MESSAGE NEVER SENT WAITS");
    assert_eq!(r.unknown, 1, "{r:?}");
    // The provider never got it: back in the queue, claimed, and its holder dies again before the send.
    w.clock.advance(TimeDelta::seconds(31));
    let stopping = w.with_sms(provider.clone()).0.stop_after(0);
    let r = stopping.dispatch_once(w.tenant).await.unwrap();
    assert_eq!((r.retried, r.released), (1, 1), "{r:?}");
    assert_eq!(d.claim(w.tenant).await.unwrap().len(), 1);
    w.db.expire_leases(w.tenant).await;
    assert_eq!(
        d.drain(w.tenant).await.unwrap().sent,
        1,
        "A MESSAGE NEVER SENT WAITS"
    );
    assert_eq!(provider.delivered().len(), 1);
    w.done().await;
}

/// The database refuses the mark of a message that was sent: it is asked for, not sent again.
#[tokio::test]
async fn a_failed_mark_never_sends_again() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    let tutor = Uuid::new_v4();
    w.phone(tutor, "+15550100").await;
    w.enqueue(intent(PROVIDER, tutor, Uuid::new_v4(), "t1"))
        .await
        .unwrap();
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    let (d, _) = w.with_sms(provider.clone());
    let no_mark = "ALTER TABLE deliveries ADD CONSTRAINT no_mark CHECK (state <> 'sent')";
    w.db.exec(no_mark).await;
    let r = d.drain(w.tenant).await.unwrap();
    assert_eq!(provider.calls().len(), 1);
    assert_eq!(r.unknown, 1, "A SENT MESSAGE GOES OUT AGAIN: {r:?}");
    w.db.exec("ALTER TABLE deliveries DROP CONSTRAINT no_mark")
        .await;
    w.clock.advance(TimeDelta::seconds(31));
    assert_eq!(d.drain(w.tenant).await.unwrap().sent, 1);
    assert_eq!(provider.calls().len(), 1);
    w.done().await;
}

/// Retries back off and end in a dead letter; a permanent refusal is dead at once.
#[tokio::test]
async fn retries_back_off_then_dead_letter() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    let (t1, t2) = (Uuid::new_v4(), Uuid::new_v4());
    w.phone(t1, "+15550101").await;
    w.enqueue(intent(PROVIDER, t1, Uuid::new_v4(), "t1"))
        .await
        .unwrap();
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    provider.fail_next(100);
    let (d, _) = w.with_sms(provider.clone());
    let r = d.drain(w.tenant).await.unwrap();
    assert_eq!(r.retried, 1);
    let row = w.db.deliveries(w.tenant).await.remove(0);
    assert_eq!(row.state, "pending");
    assert_eq!(
        row.next_at,
        at(NOON) + TimeDelta::seconds(30),
        "retry_base_seconds"
    );
    assert_eq!(
        row.reason.as_deref(),
        Some("messaging.provider_unavailable")
    );
    for _ in 0..10 {
        w.clock.advance(TimeDelta::hours(1));
        d.drain(w.tenant).await.unwrap();
    }
    let row = w.db.deliveries(w.tenant).await.remove(0);
    assert_eq!(row.state, "dead");
    assert_eq!(row.attempts, 6, "messaging.max_attempts");
    assert_eq!(row.reason.as_deref(), Some("messaging.attempts_exhausted"));
    assert_eq!(provider.calls().len(), 6);

    w.clock.set(at("2026-12-02T12:00:00Z"));
    let refusing = Arc::new(ProviderStub::new(ChannelMode::Live));
    refusing.refuse_all();
    w.phone(t2, "+15550102").await;
    w.enqueue(intent(PROVIDER, t2, Uuid::new_v4(), "t1"))
        .await
        .unwrap();
    let (d, _) = w.with_sms(refusing.clone());
    assert_eq!(d.drain(w.tenant).await.unwrap().dead, 1);
    let row = w.db.deliveries(w.tenant).await.remove(1);
    assert_eq!(
        (row.state.as_str(), row.attempts, row.reason.as_deref()),
        ("dead", 1, Some("messaging.provider_refused"))
    );
    w.done().await;
}

/// Recipients come from verified contact points with the step's purpose, preferred first; without one, the
/// step's fallback decides (guardian or nobody), with a reason code.
#[tokio::test]
async fn recipients_come_from_contact_points() {
    let Some(w) = world(Environment::Test).await else {
        return;
    };
    let t = w.tenant;
    let [unverified, billing, opted, child, adult, lone] = [(); 6].map(|_| Uuid::new_v4());
    let quiet_child = Uuid::new_v4();
    let guardian = Uuid::new_v4();
    let cp = |party, value, verified, purposes, preferred, opted_out| ContactPoint {
        party,
        channel: "sms",
        value,
        verified,
        purposes,
        preferred,
        opted_out,
    };
    w.db.add_contact_point(t, cp(unverified, "+15550111", false, PURPOSE, false, false))
        .await;
    w.db.add_contact_point(
        t,
        cp(billing, "+15550112", true, &["billing"], false, false),
    )
    .await;
    w.db.add_contact_point(t, cp(opted, "+15550113", true, PURPOSE, false, true))
        .await;
    w.db.add_contact_point(t, cp(guardian, "+15550114", true, PURPOSE, false, false))
        .await;
    w.db.add_contact_point(t, cp(adult, "+15550115", true, PURPOSE, false, false))
        .await;
    w.db.add_contact_point(t, cp(adult, "+15550116", true, PURPOSE, true, false))
        .await;
    // An opt-out not yet verified still wins: the guardian is not reached instead.
    w.db.add_contact_point(t, cp(quiet_child, "+15550117", false, PURPOSE, false, true))
        .await;
    w.db.add_guardian(
        t,
        ActorId(guardian),
        w.net,
        &[child, opted, lone, quiet_child],
    )
    .await;
    let rec = Uuid::new_v4();
    for p in [unverified, billing, opted, child, adult, quiet_child] {
        w.enqueue(intent(FAMILY, p, rec, "t1")).await.unwrap();
    }
    // The provider step has no fallback: its guardian is not used.
    w.enqueue(intent(PROVIDER, lone, rec, "t1")).await.unwrap();
    // In-app goes to the Party's inbox: no contact point needed.
    w.enqueue(intent(BENEFICIARY, lone, rec, "t1"))
        .await
        .unwrap();
    let (d, cap) = w.capture_dispatcher();
    d.drain(t).await.unwrap();
    let rows = w.db.deliveries(t).await;
    let row = |p: Uuid, step: &str| {
        rows.iter()
            .find(|r| r.recipient == p && r.step == step)
            .unwrap()
    };
    for p in [unverified, billing] {
        assert_eq!(
            (
                row(p, FAMILY).state.as_str(),
                row(p, FAMILY).reason.as_deref()
            ),
            ("refused", Some("messaging.no_contact_point")),
            "unverified or other purpose"
        );
    }
    assert_eq!(
        row(opted, FAMILY).reason.as_deref(),
        Some("messaging.opted_out"),
        "an opt-out is not bypassed through the guardian"
    );
    assert_eq!(
        row(quiet_child, FAMILY).reason.as_deref(),
        Some("messaging.opted_out"),
        "an unverified opt-out wins too"
    );
    assert_eq!(row(child, FAMILY).reached, Some(guardian));
    assert_eq!(row(child, FAMILY).variant.as_deref(), Some("for_guardian"));
    assert_eq!(row(adult, FAMILY).variant.as_deref(), Some("default"));
    assert_eq!(
        row(lone, PROVIDER).reason.as_deref(),
        Some("messaging.no_contact_point")
    );
    assert_eq!(row(lone, BENEFICIARY).state, "sent");
    let got = cap.captured(t);
    let to = |p: Uuid| got.iter().find(|m| m.to == p).unwrap();
    assert_eq!(
        to(adult).address.as_deref(),
        Some("+15550116"),
        "preferred first"
    );
    assert_eq!(to(guardian).address.as_deref(), Some("+15550114"));
    assert_eq!(to(guardian).audience.as_str(), "guardian");
    assert_eq!(to(lone).address, None);
    assert_eq!(got.len(), 3);
    w.done().await;
}

/// GM4: the environment decides the mode. Live only in production; in staging only allow-listed recipients reach
/// a sandbox; test tenants always capture; no adapter means capture.
#[tokio::test]
async fn environment_decides_the_mode() {
    for (env, adapter, allow, reached) in [
        (
            Environment::Production,
            Some(ChannelMode::Live),
            false,
            true,
        ),
        (Environment::Production, None, false, false),
        (Environment::Staging, Some(ChannelMode::Live), true, false),
        (
            Environment::Staging,
            Some(ChannelMode::Sandbox),
            false,
            false,
        ),
        (Environment::Staging, Some(ChannelMode::Sandbox), true, true),
        (Environment::Test, Some(ChannelMode::Sandbox), true, false),
        (Environment::Test, Some(ChannelMode::Live), true, false),
    ] {
        let Some(w) = world(env).await else {
            return;
        };
        let tutor = Uuid::new_v4();
        w.phone(tutor, "+15550100").await;
        if allow {
            w.setting(
                "messaging.test_recipients",
                serde_json::json!(["+15550100"]),
            )
            .await;
        }
        w.enqueue(intent(PROVIDER, tutor, Uuid::new_v4(), "t1"))
            .await
            .unwrap();
        let provider = adapter.map(|m| Arc::new(ProviderStub::new(m)));
        let (d, cap) = match &provider {
            Some(p) => w.with_sms(p.clone()),
            None => w.capture_dispatcher(),
        };
        assert_eq!(
            d.drain(w.tenant).await.unwrap().sent,
            1,
            "{env:?} {adapter:?}"
        );
        let calls = provider.as_ref().map_or(0, |p| p.calls().len());
        let case = format!("{env:?} {adapter:?} allow={allow}");
        assert_eq!(calls == 1, reached, "{case}: provider reached");
        assert_eq!(
            cap.captured(w.tenant).len() == 1,
            !reached,
            "{case}: captured"
        );
        let row = w.db.deliveries(w.tenant).await.remove(0);
        let want = if reached {
            adapter.unwrap().as_str()
        } else {
            "capture"
        };
        assert_eq!(row.mode.as_deref(), Some(want), "{case}");
        w.done().await;
    }
}

/// Quiet hours and the per-recipient rate limit come from config (defaults, then tenant overlay).
#[tokio::test]
async fn quiet_hours_and_rate_limits_come_from_config() {
    let Some(w) = world(Environment::Test).await else {
        return;
    };
    let tutor = Uuid::new_v4();
    w.phone(tutor, "+15550100").await;
    let (d, cap) = w.capture_dispatcher();
    // 22:00 UTC (tenant zone UTC): held until 08:00 by the default window; the attempt is given back.
    w.clock.set(at("2026-12-01T22:00:00Z"));
    w.enqueue(intent(PROVIDER, tutor, Uuid::new_v4(), "night"))
        .await
        .unwrap();
    assert_eq!(d.drain(w.tenant).await.unwrap().deferred, 1);
    let row = w.db.deliveries(w.tenant).await.remove(0);
    assert_eq!(
        (row.state.as_str(), row.attempts, row.next_at),
        ("pending", 0, at("2026-12-02T08:00:00Z"))
    );
    assert_eq!(row.reason.as_deref(), Some("messaging.quiet_hours"));
    w.clock.set(at("2026-12-02T08:00:00Z"));
    assert_eq!(d.drain(w.tenant).await.unwrap().sent, 1);

    // The tenant moves its window: noon is now quiet. Then it reopens and limits to 2 an hour.
    w.setting("messaging.quiet_hours_start", serde_json::json!("11:00"))
        .await;
    w.setting("messaging.quiet_hours_end", serde_json::json!("13:00"))
        .await;
    w.clock.set(at("2026-12-02T12:00:00Z"));
    w.enqueue(intent(PROVIDER, tutor, Uuid::new_v4(), "noon"))
        .await
        .unwrap();
    assert_eq!(d.drain(w.tenant).await.unwrap().deferred, 1);
    w.setting("messaging.quiet_hours_end", serde_json::json!("11:00"))
        .await;
    w.setting("messaging.rate_limit_per_hour", serde_json::json!(2))
        .await;
    w.clock.set(at("2026-12-02T14:00:00Z"));
    for k in ["a", "b"] {
        w.enqueue(intent(PROVIDER, tutor, Uuid::new_v4(), k))
            .await
            .unwrap();
    }
    let r = d.drain(w.tenant).await.unwrap();
    assert_eq!((r.sent, r.deferred), (2, 1), "{r:?}");
    let held =
        w.db.deliveries(w.tenant)
            .await
            .into_iter()
            .find(|r| r.state == "pending")
            .unwrap();
    assert_eq!(held.reason.as_deref(), Some("messaging.rate_limited"));
    assert_eq!(held.next_at, at("2026-12-02T15:00:00Z"));
    // 08:00, then two of the three due at 14:00 (the held noon message and "a").
    assert_eq!(cap.captured(w.tenant).len(), 3);
    w.done().await;
}

/// GM2 golden replay through the module: the lateness timer job run again and again writes its three steps once
/// and sends what can be sent once.
#[tokio::test]
async fn timer_replay_sends_nothing_new() {
    let Some(w) = world(Environment::Test).await else {
        return;
    };
    let (tutor, child) = (Uuid::new_v4(), Uuid::new_v4());
    w.phone(tutor, "+15550100").await;
    let start = at("2026-12-01T16:00:00Z");
    let occ =
        w.k.create(
            &RequestCtx::user(w.tenant, w.admin),
            "occurrences",
            Record::from([
                ("site_id".into(), Value::Uuid(w.net)),
                ("provider_id".into(), Value::Uuid(tutor)),
                ("beneficiary_id".into(), Value::Uuid(child)),
                ("title".into(), Value::Text("Maths".into())),
                ("delivery_mode".into(), Value::Text("remote".into())),
                ("starts_at".into(), Value::Time(start)),
                ("ends_at".into(), Value::Time(start + TimeDelta::hours(1))),
            ]),
        )
        .await
        .unwrap();
    let id = match occ["id"] {
        Value::Uuid(u) => RecordId(u),
        _ => panic!(),
    };
    // the agency's zone, in which a message's instants are written (k-timezone-badge part C)
    w.setting("tenant.time_zone", serde_json::json!("Europe/Paris"))
        .await;
    // k-reader-time-zone: the child keeps their own zone on their record (messaging.yaml `recipient_time_zone`) and
    // reads French (part 3: their language's dates); the tutor keeps neither
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, time_zone, locale) \
         VALUES ('{}', '{}', '{}', 'Kit', 'Bee', 'learner', '{child}', 'America/New_York', 'fr')",
        w.tenant.0,
        Uuid::new_v4(),
        w.net
    ))
    .await;
    let own = serde_json::json!({ "message.occurrence.you_are_late":
        { "default": { "sms": { "en": "Your session began at {starts_at}" } } } });
    w.setting("messaging.texts", own).await;
    let clock: Arc<dyn Clock> = w.clock.clone();
    let deriv = Derivation::new(w.k.clone(), w.k.clone(), clock, manifest::tutoring()).unwrap();
    let job = TimerJob {
        tenant: w.tenant,
        at: start + TimeDelta::minutes(5),
        kind: "occurrence.timer.provider_late".into(),
        record: id,
    };
    w.clock.set(job.at);
    let (d, cap) = w.capture_dispatcher();
    for _ in 0..3 {
        deriv.run(&job).await.unwrap();
        d.drain(w.tenant).await.unwrap();
    }
    let rows = w.db.deliveries(w.tenant).await;
    let steps: BTreeSet<&str> = rows.iter().map(|r| r.step.as_str()).collect();
    assert_eq!(steps, BTreeSet::from([BENEFICIARY, FAMILY, PROVIDER]));
    assert_eq!(rows.len(), 3);
    let got = cap.captured(w.tenant);
    assert_eq!(
        got.len(),
        2,
        "in-app to the child, SMS to the tutor; no phone for the family"
    );
    let in_app = got.iter().find(|m| m.channel == "in_app").unwrap();
    assert_eq!(in_app.params["title"], "Maths");
    // k-timezone-badge part C: an instant reaches the channel as the agency's wall time and its zone, never the
    // stored RFC 3339 value
    let shown = in_app.params["starts_at"].as_str().unwrap_or_default();
    assert!(
        !shown.contains("T16:00"),
        "a message's instant is a wall time, not the stored value: {shown}"
    );
    assert!(
        shown.starts_with("01/12/2026"),
        "a message's dates read in the recipient's language: {shown}"
    );
    assert!(
        shown.starts_with("01/12/2026 17:00 (Europe/Paris)"),
        "a message's instant reads the agency's zone: {shown}"
    );
    // the child's own zone, read when the message is sent: their time follows the agency's
    assert_eq!(
        shown, "01/12/2026 17:00 (Europe/Paris), 11:00 (America/New_York)",
        "a message's instant reads the recipient's own time too"
    );
    let sms = got.iter().find(|m| m.channel == "sms").unwrap();
    assert_eq!(
        sms.params["starts_at"], "2026-12-01 17:00 (Europe/Paris)",
        "a recipient with no zone of their own reads the agency's time only"
    );
    assert_eq!(
        sms.text.as_deref(),
        Some("Your session began at 2026-12-01 17:00 (Europe/Paris)"),
        "an agency's own text shows the agency's wall time"
    );
    assert_eq!(in_app.to, child);
    w.done().await;
}

/// A lease that runs out in the middle of a slow batch: the first dispatcher skips the row it no longer holds
/// (guarded touch before each send), the second sends it. One provider call per row.
///
/// The lease runs on the database clock, so how many rows the first dispatcher sends before its lease runs out
/// depends on the runner's speed (3 on a quiet machine, fewer on a loaded one). The test pins what never depends on
/// timing: every row is sent exactly once, the first dispatcher loses at least one row to the expired lease, and the
/// second dispatcher sends what was lost. The exact interleaving is pinned without timing by
/// `stale_lease_holder_never_sends` (lesson msg-13).
#[tokio::test]
async fn lease_expiring_mid_batch_is_sent_once() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    for i in 0..4 {
        let tutor = Uuid::new_v4();
        w.phone(tutor, &format!("+155501{i:02}")).await;
        w.enqueue(intent(PROVIDER, tutor, Uuid::new_v4(), "t1"))
            .await
            .unwrap();
    }
    let k = w.kernel_with(
        w.clock.clone(),
        &[("messaging.lease_seconds", serde_json::json!(4))],
    );
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    // A send ends within half a lease (`a_send_ends_before_its_lease`): the fourth starts after the lease.
    provider.delay(std::time::Duration::from_millis(1500));
    let (d1, d2) = (sms_on(&k, &provider), sms_on(&k, &provider));
    let (a, b) = tokio::join!(d1.dispatch_once(w.tenant), async {
        tokio::time::sleep(std::time::Duration::from_millis(6000)).await;
        d2.dispatch_once(w.tenant).await
    });
    let (a, mut b) = (a.unwrap(), b.unwrap());
    // On a slow runner the second dispatcher can start before the first one's last lease has run out; it then
    // finds nothing to claim yet. Retry it (bounded) until every row is out, as the next tick would.
    let mut later = 0;
    for _ in 0..10 {
        if a.sent + b.sent + later >= 4 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        later += d2.dispatch_once(w.tenant).await.unwrap().sent;
    }
    b.sent += later;
    let calls = provider.calls();
    let unique: BTreeSet<&String> = calls.iter().collect();
    assert_eq!((calls.len(), unique.len()), (4, 4), "{calls:?} {a:?} {b:?}");
    assert!(
        a.lost >= 1,
        "the lease runs out mid-batch, so the first dispatcher loses a row: {a:?}"
    );
    assert_eq!(
        a.sent + a.lost,
        4,
        "the first dispatcher sends or loses each row it claimed: {a:?}"
    );
    assert_eq!(
        b.sent, a.lost,
        "the second dispatcher sends exactly what the first lost: {a:?} {b:?}"
    );
    assert!(
        w.db.deliveries(w.tenant)
            .await
            .iter()
            .all(|r| r.state == "sent")
    );
    w.done().await;
}

/// Lesson msg-13, deterministic: a dispatcher whose lease has run out is inside the window between expiry and its
/// touch. (a) Nobody has taken the row yet: its touch fails (`lease_until > now()`), it makes no call, and the
/// row is sent once by the next claim. (b) Another dispatcher has taken and sent the row: the stale one's touch
/// fails on the owner, no second call. Without the expiry guard (a) sends from the stale holder; without the
/// owner guard (b) sends twice.
#[tokio::test]
async fn stale_lease_holder_never_sends() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    let (d1, d2) = (sms_on(&w.k, &provider), sms_on(&w.k, &provider));
    use crate::messaging::Outcome;

    // (a) Expired, not taken.
    let tutor = Uuid::new_v4();
    w.phone(tutor, "+15550130").await;
    w.enqueue(intent(PROVIDER, tutor, Uuid::new_v4(), "a"))
        .await
        .unwrap();
    let held = d1.claim(w.tenant).await.unwrap();
    assert_eq!(held.len(), 1);
    w.db.expire_leases(w.tenant).await;
    assert_eq!(
        d1.deliver(w.tenant, &held[0]).await.unwrap(),
        Outcome::LostLease
    );
    assert_eq!(provider.calls().len(), 0, "the stale holder made a call");
    assert_eq!(d2.drain(w.tenant).await.unwrap().sent, 1);
    assert_eq!(provider.calls().len(), 1);

    // (b) Expired and taken by another dispatcher, which sends first.
    let tutor = Uuid::new_v4();
    w.phone(tutor, "+15550131").await;
    w.enqueue(intent(PROVIDER, tutor, Uuid::new_v4(), "b"))
        .await
        .unwrap();
    let stale = d1.claim(w.tenant).await.unwrap();
    w.db.expire_leases(w.tenant).await;
    let fresh = d2.claim(w.tenant).await.unwrap();
    assert_eq!((stale.len(), fresh.len()), (1, 1));
    assert_eq!(
        d2.deliver(w.tenant, &fresh[0]).await.unwrap(),
        Outcome::Sent
    );
    assert_eq!(
        d1.deliver(w.tenant, &stale[0]).await.unwrap(),
        Outcome::LostLease
    );
    let calls = provider.calls();
    assert_eq!(calls.len(), 2, "one call per row: {calls:?}");
    assert!(
        w.db.deliveries(w.tenant)
            .await
            .iter()
            .all(|r| r.state == "sent")
    );
    w.done().await;
}

/// Lesson msg-14: with a limit of 1 per hour, two rows for one recipient that are being retried after an outage
/// (so both already carry the reached party, and each counts as "being sent" while held), held by two dispatchers
/// whose reserves overlap: one row is sent and the other deferred. Deferred in a second transaction, after the
/// recipient's lock, each dispatcher still saw the other's row as being sent and both deferred: nothing was sent,
/// and the same could happen on every retry.
#[tokio::test]
async fn rate_limited_rows_do_not_defer_each_other() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    w.setting("messaging.rate_limit_per_hour", serde_json::json!(1))
        .await;
    let tutor = Uuid::new_v4();
    w.phone(tutor, "+15550140").await;
    for k in ["a", "b"] {
        w.enqueue(intent(PROVIDER, tutor, Uuid::new_v4(), k))
            .await
            .unwrap();
    }
    let k = w.kernel_with(
        w.clock.clone(),
        &[("messaging.dispatch_batch", serde_json::json!(1))],
    );
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    // An outage: both first attempts reach the provider and fail; both rows are retried later.
    provider.fail_next(2);
    let d0 = sms_on(&k, &provider);
    let mut retried = 0;
    for _ in 0..2 {
        retried += d0.dispatch_once(w.tenant).await.unwrap().retried;
    }
    assert_eq!(retried, 2);
    w.clock.advance(TimeDelta::minutes(10));
    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    let d1 = sms_on(&k, &provider).after_reserve(barrier.clone());
    let d2 = sms_on(&k, &provider).after_reserve(barrier);
    let (a, b) = (
        d1.claim(w.tenant).await.unwrap(),
        d2.claim(w.tenant).await.unwrap(),
    );
    assert_eq!((a.len(), b.len()), (1, 1));
    let (x, y) = tokio::join!(d1.deliver(w.tenant, &a[0]), d2.deliver(w.tenant, &b[0]));
    let mut got = vec![x.unwrap(), y.unwrap()];
    got.sort_by_key(|o| format!("{o:?}"));
    use crate::messaging::Outcome;
    assert_eq!(
        got,
        [Outcome::Deferred, Outcome::Sent],
        "the retried rows deferred each other"
    );
    assert_eq!(
        provider.calls().len(),
        3,
        "two failed attempts and one send"
    );
    w.done().await;
}

/// A provider that hangs costs its agency's round the limit and no more, so the next agency has its turn: the rows not
/// started are free at once with their attempt not counted, and every round still sends one.
#[tokio::test]
async fn a_provider_that_hangs_ends_its_agencys_round() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    for n in 0..4 {
        let to = Uuid::new_v4();
        w.phone(to, &format!("+1555014{n:02}")).await;
        w.enqueue(intent(PROVIDER, to, Uuid::new_v4(), &format!("h{n}")))
            .await
            .unwrap();
    }
    let k = w.kernel_with(
        w.clock.clone(),
        &[("workers.agency_seconds", serde_json::json!(1))],
    );
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    provider.delay(std::time::Duration::from_millis(1200));
    let d = sms_on(&k, &provider);
    for round in 1..=2 {
        let r = d.dispatch_once(w.tenant).await.unwrap();
        assert!(
            r.sent > 0,
            "AN AGENCY WHOSE TIME IS SHORT NEVER SENDS: {r:?}"
        );
        assert_eq!(
            (r.sent, r.released),
            (1, 4 - round),
            "ONE AGENCY HOLDS UP THE OTHERS: {r:?}"
        );
        let rows = w.db.deliveries(w.tenant).await;
        let free = rows.iter().filter(|r| r.state == "pending");
        assert!(
            free.clone().all(|r| r.attempts == 0),
            "A ROW NOT STARTED LOST AN ATTEMPT"
        );
        assert_eq!(free.count(), 4 - round);
    }
    w.done().await;
}

/// Leases use the database clock: a dispatcher whose clock runs 10 minutes ahead does not take a row another one
/// holds.
#[tokio::test]
async fn skewed_clocks_agree_on_leases() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    let tutor = Uuid::new_v4();
    w.phone(tutor, "+15550100").await;
    w.enqueue(intent(PROVIDER, tutor, Uuid::new_v4(), "t1"))
        .await
        .unwrap();
    let ahead = Arc::new(MutClock(Mutex::new(at(NOON) + TimeDelta::minutes(10))));
    let k2 = w.kernel_with(ahead, &[]);
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    let (d1, d2) = (sms_on(&w.k, &provider), sms_on(&k2, &provider));
    let claimed = d1.claim(w.tenant).await.unwrap();
    assert_eq!(claimed.len(), 1);
    assert_eq!(
        d2.drain(w.tenant).await.unwrap().handled(),
        0,
        "the lease holds"
    );
    assert_eq!(
        d1.deliver(w.tenant, &claimed[0]).await.unwrap(),
        crate::messaging::Outcome::Sent
    );
    assert_eq!(provider.calls().len(), 1);
    w.done().await;
}

/// A poison row: one that fails every time it is handled is released and finally dead-lettered, while the rest
/// of its batch is sent; one that kills its worker every time (never marked) is dead-lettered at claim.
#[tokio::test]
async fn poison_rows_end_dead_and_spare_the_batch() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    let mut ids = vec![];
    for i in 0..3 {
        let tutor = Uuid::new_v4();
        w.phone(tutor, &format!("+155502{i:02}")).await;
        ids.push(w.id_of(intent(PROVIDER, tutor, Uuid::new_v4(), "t1")).await);
    }
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    let d = sms_on(&w.k, &provider).failing_on(ids[1]);
    let r = d.drain(w.tenant).await.unwrap();
    assert_eq!((r.sent, r.retried), (2, 1), "{r:?}");
    assert_eq!(provider.calls().len(), 2);
    for _ in 0..10 {
        w.clock.advance(TimeDelta::hours(2));
        d.drain(w.tenant).await.unwrap();
    }
    let rows = w.db.deliveries(w.tenant).await;
    let bad = rows.iter().find(|r| r.id == ids[1]).unwrap();
    assert_eq!(
        (bad.state.as_str(), bad.attempts, bad.reason.as_deref()),
        ("dead", 6, Some("messaging.attempts_exhausted"))
    );

    // A row whose worker dies every time (claimed, never marked).
    let tutor = Uuid::new_v4();
    w.phone(tutor, "+15550299").await;
    let crash = w.id_of(intent(PROVIDER, tutor, Uuid::new_v4(), "t1")).await;
    for _ in 0..6 {
        assert_eq!(d.claim(w.tenant).await.unwrap().len(), 1);
        w.db.expire_leases(w.tenant).await;
    }
    assert!(
        d.claim(w.tenant).await.unwrap().is_empty(),
        "dead-lettered at claim"
    );
    let row =
        w.db.deliveries(w.tenant)
            .await
            .into_iter()
            .find(|r| r.id == crash)
            .unwrap();
    assert_eq!(
        (row.state.as_str(), row.attempts, row.reason.as_deref()),
        ("dead", 6, Some("messaging.attempts_exhausted"))
    );
    w.done().await;
}

/// The hourly limit holds across dispatchers: two of them sending to one recipient at once send one message.
#[tokio::test]
async fn rate_limit_holds_across_dispatchers() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    w.setting("messaging.rate_limit_per_hour", serde_json::json!(1))
        .await;
    let tutor = Uuid::new_v4();
    w.phone(tutor, "+15550100").await;
    for k in ["a", "b"] {
        w.enqueue(intent(PROVIDER, tutor, Uuid::new_v4(), k))
            .await
            .unwrap();
    }
    let k = w.kernel_with(
        w.clock.clone(),
        &[("messaging.dispatch_batch", serde_json::json!(1))],
    );
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    provider.delay(std::time::Duration::from_millis(300));
    let (d1, d2) = (sms_on(&k, &provider), sms_on(&k, &provider));
    let (a, b) = tokio::join!(d1.drain(w.tenant), d2.drain(w.tenant));
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(provider.calls().len(), 1, "{a:?} {b:?}");
    assert_eq!((a.sent + b.sent, a.deferred + b.deferred), (1, 1));
    let held =
        w.db.deliveries(w.tenant)
            .await
            .into_iter()
            .find(|r| r.state == "pending")
            .unwrap();
    assert_eq!(held.reason.as_deref(), Some("messaging.rate_limited"));
    w.done().await;
}

/// Two dispatchers at the last SMS of the agency's month, to two people: one leaves, the other is refused for good.
#[tokio::test]
async fn the_month_of_an_agency_holds_across_dispatchers() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    w.setting("sms.monthly_max", serde_json::json!(1)).await;
    for phone in ["+15550100", "+15550101"] {
        let to = Uuid::new_v4();
        w.phone(to, phone).await;
        w.enqueue(intent(PROVIDER, to, Uuid::new_v4(), "a"))
            .await
            .unwrap();
    }
    let k = w.kernel_with(
        w.clock.clone(),
        &[("messaging.dispatch_batch", serde_json::json!(1))],
    );
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    provider.delay(std::time::Duration::from_millis(300));
    let (d1, d2) = (sms_on(&k, &provider), sms_on(&k, &provider));
    let (a, b) = tokio::join!(d1.drain(w.tenant), d2.drain(w.tenant));
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(
        provider.calls().len(),
        1,
        "PAID PAST THE LIMIT: {a:?} {b:?}"
    );
    assert_eq!((a.sent + b.sent, a.refused + b.refused), (1, 1));
    let rows = w.db.deliveries(w.tenant).await;
    let held = rows.iter().find(|r| r.state == "refused").unwrap();
    assert_eq!(held.reason.as_deref(), Some("messaging.monthly_limit"));
    w.done().await;
}

/// The platform's number holds whatever the agency saved before it was lowered.
#[tokio::test]
async fn an_agencys_month_is_never_above_the_platforms() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    w.setting("sms.monthly_max", serde_json::json!(5)).await;
    let k = w.kernel_with(
        w.clock.clone(),
        &[("sms.monthly_max", serde_json::json!(1))],
    );
    for phone in ["+15550100", "+15550101"] {
        let to = Uuid::new_v4();
        w.phone(to, phone).await;
        w.enqueue(intent(PROVIDER, to, Uuid::new_v4(), "a"))
            .await
            .unwrap();
    }
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    let r = sms_on(&k, &provider).drain(w.tenant).await.unwrap();
    assert_eq!(
        (r.sent, r.refused),
        (1, 1),
        "AN AGENCY RAISED THE PLATFORM'S MONTH"
    );
    assert_eq!(provider.calls().len(), 1);
    w.done().await;
}

/// What counts in the month: each SMS that may have left through a provider this month, and nothing else.
#[tokio::test]
async fn the_month_counts_what_may_have_been_paid() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    w.setting("messaging.quiet_hours_channels", serde_json::json!([]))
        .await;
    w.setting("sms.monthly_max", serde_json::json!(1)).await;
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    let (d, _) = w.with_sms(provider);
    let to = Uuid::new_v4();
    w.phone(to, "+15550100").await;
    const UNKNOWN: &str = r#"reason = '{"code": "messaging.result_unknown", "params": {}}'"#;
    let dead = |last: &str, at: &str| {
        format!(
            r#"state = 'dead', next_at = '{at}', reason = '{{"code": "messaging.attempts_exhausted", "params": {{"attempts": 6, "last": "{last}"}}}}'"#
        )
    };
    let (now, before) = ("2026-12-01T00:00:00Z", "2026-11-30T23:59:59Z");
    let unknown = "messaging.result_unknown";
    let cases: Vec<(String, bool)> = vec![
        (format!("state = 'sent', sent_at = '{now}'"), true),
        (format!("state = 'sent', sent_at = '{before}'"), false),
        (
            format!("state = 'sent', sent_at = '{now}', route = 'capture'"),
            false,
        ),
        (
            format!("state = 'sent', sent_at = '{now}', channel = 'email'"),
            false,
        ),
        (
            format!(
                "state = 'sending', lease_owner = id, lease_until = now() + interval '1 hour', {UNKNOWN}"
            ),
            true,
        ),
        (
            format!("state = 'pending', next_at = '2100-01-01', {UNKNOWN}"),
            true,
        ),
        ("state = 'pending', next_at = '2100-01-01'".into(), false),
        (
            format!("state = 'unknown', next_at = '2100-01-01', {UNKNOWN}"),
            true,
        ),
        (
            format!(
                "state = 'checking', lease_owner = id, lease_until = now() + interval '1 hour', {UNKNOWN}"
            ),
            true,
        ),
        (
            format!("state = 'unknown', next_at = '2100-01-01', route = 'capture', {UNKNOWN}"),
            false,
        ),
        (
            format!("state = 'unknown', next_at = '2100-01-01', channel = 'email', {UNKNOWN}"),
            false,
        ),
        (dead(unknown, now), true),
        (dead(unknown, before), false),
        (dead("messaging.provider_unavailable", now), false),
    ];
    for (set, counts) in cases {
        w.db.exec("DELETE FROM deliveries").await;
        let other = w.id_of(intent(PROVIDER, to, Uuid::new_v4(), "a")).await;
        w.db.exec(&format!(
            "UPDATE deliveries SET route = 'adapter' WHERE id = '{other}'; \
             UPDATE deliveries SET {set} WHERE id = '{other}'"
        ))
        .await;
        let id = w.id_of(intent(PROVIDER, to, Uuid::new_v4(), "b")).await;
        // The last hour of the month: the first day still counts.
        w.clock.set(at("2026-12-31T23:30:00Z"));
        let r = d.dispatch_once(w.tenant).await.unwrap();
        assert_eq!(
            (r.refused, r.sent),
            if counts { (1, 0) } else { (0, 1) },
            "THE MONTH COUNTS WRONG: {set}: {r:?}"
        );
        let rows = w.db.deliveries(w.tenant).await;
        assert_eq!(rows.iter().find(|r| r.id == id).unwrap().attempts, 1);
    }
    w.done().await;
}

/// The limit holds for paid messages only, and says its number.
#[tokio::test]
async fn a_month_of_zero_stops_every_sms_and_nothing_else() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    w.setting("sms.monthly_max", serde_json::json!(0)).await;
    let to = Uuid::new_v4();
    w.phone(to, "+15550100").await;
    // No provider: captured, nothing paid.
    let (none, _) = w.capture_dispatcher();
    w.id_of(intent(PROVIDER, to, Uuid::new_v4(), "a")).await;
    assert_eq!(
        none.drain(w.tenant).await.unwrap().sent,
        1,
        "A CAPTURED MESSAGE IS LIMITED"
    );
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    let (d, _) = w.with_sms(provider.clone());
    w.id_of(intent(PROVIDER, to, Uuid::new_v4(), "b")).await;
    let r = d.drain(w.tenant).await.unwrap();
    assert_eq!(r.refused, 1, "A LIMIT OF ZERO LETS ONE LEAVE: {r:?}");
    let told = "SELECT count(*) FROM deliveries WHERE state = 'refused' AND reason = \
        '{\"code\": \"messaging.monthly_limit\", \"params\": {\"channel\": \"sms\", \"limit\": 0}}'::jsonb";
    assert_eq!(w.db.scalar(told).await, 1, "the reason names the limit");
    // Raised again: a refused message stays refused.
    w.setting("sms.monthly_max", serde_json::json!(5)).await;
    assert_eq!(d.drain(w.tenant).await.unwrap().sent, 0);
    // Another channel of the same provider.
    w.setting("sms.monthly_max", serde_json::json!(0)).await;
    w.db.exec("UPDATE deliveries SET channel = 'email', state = 'pending', reason = NULL, next_at = '2026-01-01', \
               reached_id = NULL WHERE state = 'refused'; \
               UPDATE contact_points SET channel = 'email', value = 'a@example.test'")
        .await;
    let capture: Arc<dyn Channels> = Arc::new(CaptureChannels::new());
    let mail = Dispatcher::new(w.k.clone(), capture)
        .unwrap()
        .with_adapter("email", provider.clone());
    let r = mail.drain(w.tenant).await.unwrap();
    assert_eq!(r.sent, 1, "AN EMAIL MEETS THE SMS LIMIT: {r:?}");
    w.done().await;
}

/// The agency's time zone does not open a second month, and the month ends.
#[tokio::test]
async fn a_change_of_time_zone_opens_no_new_month() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    w.setting("sms.monthly_max", serde_json::json!(1)).await;
    w.setting("messaging.quiet_hours_channels", serde_json::json!([]))
        .await;
    let to = Uuid::new_v4();
    w.phone(to, "+15550100").await;
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    let (d, _) = w.with_sms(provider);
    for (when, zone, sent) in [
        ("2026-12-31T10:00:00Z", "Europe/Paris", 1),
        ("2026-12-31T10:30:00Z", "Pacific/Kiritimati", 0),
        ("2027-01-01T00:00:00Z", "Pacific/Pago_Pago", 1),
    ] {
        w.clock.set(at(when));
        w.setting("tenant.time_zone", serde_json::json!(zone)).await;
        w.id_of(intent(PROVIDER, to, Uuid::new_v4(), when)).await;
        let r = d.drain(w.tenant).await.unwrap();
        assert_eq!(
            r.sent, sent,
            "THE MONTH FOLLOWS THE TIME ZONE: {when} {r:?}"
        );
    }
    w.done().await;
}

/// A batch reads the limit and the clock at each message: a limit lowered while the first one is on its way stops the
/// others, and a message that leaves after midnight counts in the new month.
#[tokio::test]
async fn a_batch_meets_the_limit_and_the_month_of_each_message() {
    for lower in [true, false] {
        let Some(w) = world(Environment::Production).await else {
            return;
        };
        w.setting("sms.monthly_max", serde_json::json!(2)).await;
        w.setting("messaging.quiet_hours_channels", serde_json::json!([]))
            .await;
        w.clock.set(at("2026-12-31T23:59:59Z"));
        let to = Uuid::new_v4();
        w.phone(to, "+15550100").await;
        for key in ["a", "b"] {
            w.id_of(intent(PROVIDER, to, Uuid::new_v4(), key)).await;
        }
        let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
        provider.delay(std::time::Duration::from_millis(1500));
        let (d, _) = w.with_sms(provider.clone());
        let (r, ()) = tokio::join!(d.dispatch_once(w.tenant), async {
            // Until the first one is on its way.
            while w
                .db
                .deliveries(w.tenant)
                .await
                .iter()
                .all(|r| r.reason.is_none())
            {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            if lower {
                w.setting("sms.monthly_max", serde_json::json!(1)).await;
            } else {
                w.clock.set(at("2027-01-01T00:00:01Z"));
            }
        });
        let r = r.unwrap();
        if lower {
            assert_eq!((r.sent, r.refused), (1, 1), "THE OLD LIMIT HELD: {r:?}");
        } else {
            assert_eq!(r.sent, 2, "{r:?}");
            w.id_of(intent(PROVIDER, to, Uuid::new_v4(), "c")).await;
            let r = d.dispatch_once(w.tenant).await.unwrap();
            assert_eq!(r.refused, 1, "JANUARY'S MESSAGES COUNT IN DECEMBER: {r:?}");
        }
        w.done().await;
    }
}

/// The count waits for whoever holds the agency's month.
#[tokio::test]
async fn the_month_is_counted_under_its_lock() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    w.one().await;
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    let (d, _) = w.with_sms(provider.clone());
    let held =
        w.db.hold(&format!(
            "SELECT pg_advisory_xact_lock(hashtextextended('{}/month/sms', 0))",
            w.tenant.0
        ))
        .await;
    let (r, before) = tokio::join!(d.dispatch_once(w.tenant), async {
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        let n = provider.calls().len();
        held.release().await;
        n
    });
    assert_eq!(before, 0, "COUNTED WITHOUT THE LOCK");
    assert_eq!(r.unwrap().sent, 1);
    w.done().await;
}

/// A pass gives each tenant one bounded round: a busy tenant does not starve a quiet one. The batch is a real cap
/// (the claim once took a whole partitioned table's due rows).
#[tokio::test]
async fn one_round_per_tenant_per_pass() {
    let Some(w) = world(Environment::Test).await else {
        return;
    };
    let other = TenantId(Uuid::new_v4());
    w.db.add_tenant(other, true).await;
    for i in 0..3 {
        w.enqueue(intent(
            BENEFICIARY,
            Uuid::new_v4(),
            Uuid::new_v4(),
            &format!("t{i}"),
        ))
        .await
        .unwrap();
    }
    w.k.batch(
        &sys(other),
        vec![Write::Deliver(Box::new(intent(
            BENEFICIARY,
            Uuid::new_v4(),
            Uuid::new_v4(),
            "t1",
        )))],
    )
    .await
    .unwrap();
    let k = w.kernel_with(
        w.clock.clone(),
        &[("messaging.dispatch_batch", serde_json::json!(1))],
    );
    let cap: Arc<dyn Channels> = Arc::new(CaptureChannels::new());
    let d = Dispatcher::new(k, cap).unwrap();
    let pass = d.dispatch_all().await;
    let sent = |t: TenantId| {
        pass.iter()
            .find(|(x, _)| *x == t)
            .map(|(_, r)| r.as_ref().unwrap().sent)
    };
    assert_eq!(
        (sent(w.tenant), sent(other)),
        (Some(1), Some(1)),
        "{pass:?}"
    );
    w.done().await;
}

/// A timeout after the request leaves the result unknown: nothing is sent again blindly. The adapter is asked
/// later; what it got is marked sent, what it never got is sent again with the same key.
#[tokio::test]
async fn unknown_results_are_reconciled_not_resent() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    let (t1, t2) = (Uuid::new_v4(), Uuid::new_v4());
    w.phone(t1, "+15550101").await;
    w.phone(t2, "+15550102").await;
    let a = w.id_of(intent(PROVIDER, t1, Uuid::new_v4(), "t1")).await;
    let b = w.id_of(intent(PROVIDER, t2, Uuid::new_v4(), "t1")).await;
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    // Sends go in id order: the first arrives despite the timeout, the second is lost.
    let (first, second) = if a < b { (a, b) } else { (b, a) };
    provider.time_out_next(&[true, false]);
    let (d, _) = w.with_sms(provider.clone());
    let r = d.drain(w.tenant).await.unwrap();
    assert_eq!(r.unknown, 2, "{r:?}");
    assert!(
        w.db.deliveries(w.tenant)
            .await
            .iter()
            .all(|r| r.state == "unknown")
    );
    // Not before the check is due.
    assert_eq!(d.drain(w.tenant).await.unwrap().handled(), 0);
    w.clock.advance(TimeDelta::seconds(31));
    let r = d.drain(w.tenant).await.unwrap();
    assert_eq!(r.sent, 2, "{r:?}");
    let calls = provider.calls();
    let key = |id: Uuid| format!("{}/{id}", w.tenant);
    assert_eq!(
        calls.iter().filter(|c| **c == key(first)).count(),
        1,
        "arrived: not sent again"
    );
    assert_eq!(
        calls.iter().filter(|c| **c == key(second)).count(),
        2,
        "lost: sent again, same key"
    );
    assert_eq!(provider.delivered().len(), 2);
    assert!(
        w.db.deliveries(w.tenant)
            .await
            .iter()
            .all(|r| r.state == "sent")
    );
    w.done().await;
}

/// A tenant time zone is checked when it is written (no silent UTC), and so are quiet-hour times.
#[tokio::test]
async fn config_refuses_unknown_time_zones() {
    let Some(w) = world(Environment::Test).await else {
        return;
    };
    let admin = RequestCtx::user(w.tenant, w.admin);
    let code = |r: Result<(), PortError>| match r {
        Err(PortError::Invalid(r)) => r.code,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        code(
            w.k.set_tenant_setting(
                &admin,
                "tenant.time_zone",
                serde_json::json!("Mars/Olympus")
            )
            .await
        ),
        "config.unknown_time_zone"
    );
    assert_eq!(
        code(
            w.k.set_tenant_setting(
                &admin,
                "messaging.quiet_hours_start",
                serde_json::json!("25:00")
            )
            .await
        ),
        "config.bad_value"
    );
    w.k.set_tenant_setting(
        &admin,
        "tenant.time_zone",
        serde_json::json!("Europe/Paris"),
    )
    .await
    .unwrap();
    w.done().await;
}

/// A template the pack no longer has a variant for is a dead letter with its own reason.
#[tokio::test]
async fn missing_variant_is_dead_with_no_variant() {
    let Some(w) = world(Environment::Test).await else {
        return;
    };
    let tutor = Uuid::new_v4();
    w.phone(tutor, "+15550100").await;
    w.enqueue(intent(PROVIDER, tutor, Uuid::new_v4(), "t1"))
        .await
        .unwrap();
    // As if the pack dropped the template after the row was written.
    w.db.exec("UPDATE deliveries SET template = 'message.gone'")
        .await;
    let (d, _) = w.capture_dispatcher();
    assert_eq!(d.drain(w.tenant).await.unwrap().dead, 1);
    let row = w.db.deliveries(w.tenant).await.remove(0);
    assert_eq!(row.reason.as_deref(), Some("messaging.no_variant"));
    w.done().await;
}

/// A tenant moved to its own schema before this migration gets the outbox and contact point tables, and later
/// CHECK changes, when the migrations run again (as on every deploy).
#[tokio::test]
async fn migrations_upgrade_own_schema_placements() {
    let Some(w) = world(Environment::Test).await else {
        return;
    };
    // An own schema as an older kernel created it: no messaging tables.
    w.db.exec(
        "SELECT kernel_create_tenant_schema('tenant_old'); \
         DROP TABLE tenant_old.deliveries; DROP TABLE tenant_old.contact_points;",
    )
    .await;
    w.db.exec(&format!(
        "UPDATE tenants SET placement = 'own_schema', schema_name = 'tenant_old' WHERE id = '{}'",
        w.tenant.0
    ))
    .await;
    w.k.refresh_placements().await.unwrap();
    assert!(
        w.enqueue(intent(BENEFICIARY, Uuid::new_v4(), Uuid::new_v4(), "t1"))
            .await
            .is_err(),
        "the old schema has no outbox"
    );
    for (_, m) in crate::migrate::MIGRATIONS {
        w.db.exec(m).await;
    }
    w.enqueue(intent(BENEFICIARY, Uuid::new_v4(), Uuid::new_v4(), "t1"))
        .await
        .unwrap();
    let (d, cap) = w.capture_dispatcher();
    assert_eq!(d.drain(w.tenant).await.unwrap().sent, 1);
    assert_eq!(cap.captured(w.tenant).len(), 1);
    // A CHECK the schema lost (or never had) comes back from public.
    let lease_check = "SELECT count(*) FROM pg_constraint WHERE conname = 'deliveries_lease_check' \
         AND conrelid = 'tenant_old.deliveries'::regclass";
    w.db.exec("ALTER TABLE tenant_old.deliveries DROP CONSTRAINT deliveries_lease_check")
        .await;
    assert_eq!(w.db.scalar(lease_check).await, 0);
    w.db.exec(crate::migrate::PLACEMENT_UPGRADE).await;
    assert_eq!(w.db.scalar(lease_check).await, 1);
    w.done().await;
}

/// `Records` over the kernel that, before the first update, lets another writer change the row (review F2): the
/// runner's update is then computed from a version that is no longer the stored one.
struct Overtaken<'a> {
    k: Arc<Kernel>,
    db: &'a TestDb,
    overtake: std::sync::atomic::AtomicU32,
}

impl Records for Overtaken<'_> {
    async fn list(
        &self,
        c: &RequestCtx,
        e: &str,
        q: kernel_api::ListQuery,
    ) -> kernel_api::PortResult<Vec<Record>> {
        self.k.list(c, e, q).await
    }
    async fn get(&self, c: &RequestCtx, e: &str, id: RecordId) -> kernel_api::PortResult<Record> {
        self.k.get(c, e, id).await
    }
    async fn create(&self, c: &RequestCtx, e: &str, f: Record) -> kernel_api::PortResult<Record> {
        self.k.create(c, e, f).await
    }
    async fn update(
        &self,
        c: &RequestCtx,
        e: &str,
        id: RecordId,
        f: Record,
    ) -> kernel_api::PortResult<Record> {
        let left = self.overtake.load(std::sync::atomic::Ordering::SeqCst);
        if left > 0 {
            self.overtake
                .store(left - 1, std::sync::atomic::Ordering::SeqCst);
            self.db
                .exec(&format!(
                    "UPDATE {e} SET version = version + 1, updated_at = now() WHERE id = '{}'",
                    id.0
                ))
                .await;
        }
        self.k.update(c, e, id, f).await
    }
    async fn command(
        &self,
        c: &RequestCtx,
        e: &str,
        id: RecordId,
        n: &str,
        i: Record,
        f: Record,
    ) -> kernel_api::PortResult<Record> {
        self.k.command(c, e, id, n, i, f).await
    }
    async fn batch(&self, c: &RequestCtx, w: Vec<Write>) -> kernel_api::PortResult<Vec<Record>> {
        self.k.batch(c, w).await
    }
    async fn dry_run(&self, c: &RequestCtx, w: Vec<Write>) -> kernel_api::PortResult<Vec<Record>> {
        self.k.dry_run(c, w).await
    }
}

/// A derived-status run overtaken by a concurrent write (`record.stale`) reads the record again and recomputes
/// instead of dropping the timer; overtaken on every attempt it gives up after the bound with the stale refusal.
#[tokio::test]
async fn an_overtaken_derivation_recomputes() {
    let Some(w) = world(Environment::Test).await else {
        return;
    };
    let start = at("2026-12-01T16:00:00Z");
    let tutor = Uuid::new_v4();
    let occ =
        w.k.create(
            &RequestCtx::user(w.tenant, w.admin),
            "occurrences",
            Record::from([
                ("site_id".into(), Value::Uuid(w.net)),
                ("provider_id".into(), Value::Uuid(tutor)),
                ("beneficiary_id".into(), Value::Uuid(Uuid::new_v4())),
                ("title".into(), Value::Text("Maths".into())),
                ("starts_at".into(), Value::Time(start)),
                ("ends_at".into(), Value::Time(start + TimeDelta::hours(1))),
            ]),
        )
        .await
        .unwrap();
    let id = match occ["id"] {
        Value::Uuid(u) => RecordId(u),
        _ => panic!(),
    };
    w.clock.set(start + TimeDelta::minutes(5));
    let timer = RequestCtx::system(w.tenant, Cause::Timer);
    let derive = |overtake: u32| {
        let clock: Arc<dyn Clock> = w.clock.clone();
        Derivation::new(
            Overtaken {
                k: w.k.clone(),
                db: &w.db,
                overtake: overtake.into(),
            },
            w.k.clone(),
            clock,
            manifest::tutoring(),
        )
        .unwrap()
    };
    let r = derive(mod_occurrences::derived::RECOMPUTE_ATTEMPTS)
        .derive(&timer, id)
        .await;
    assert!(
        matches!(&r, Err(PortError::Refused(x)) if x.code == "record.stale"),
        "overtaken on every attempt: {r:?}"
    );
    let st = w.k.get(&timer, "occurrences", id).await.unwrap();
    assert_eq!(st["status"], Value::Text("planned".into()));
    let r = derive(1).derive(&timer, id).await;
    assert_eq!(
        r,
        Ok(Some("in_progress".to_string())),
        "an overtaken derivation was dropped instead of recomputed"
    );
    // Presence: the participation exists without a join; the join write is overtaken once and read again.
    let hook = RequestCtx::system(w.tenant, Cause::Webhook);
    let part =
        w.k.create(
            &hook,
            "participations",
            Record::from([
                ("occurrence_id".into(), Value::Uuid(id.0)),
                ("site_id".into(), Value::Uuid(w.net)),
                ("party_id".into(), Value::Uuid(tutor)),
                ("role".into(), Value::Text("provider".into())),
            ]),
        )
        .await
        .unwrap();
    let joined_at = start + TimeDelta::minutes(2);
    let r = derive(1)
        .joined(&hook, id, tutor, &Default::default(), joined_at)
        .await;
    assert_eq!(
        r,
        Ok(()),
        "an overtaken join was dropped instead of read again"
    );
    let pid = match part["id"] {
        Value::Uuid(u) => RecordId(u),
        _ => panic!(),
    };
    let p = w.k.get(&hook, "participations", pid).await.unwrap();
    assert_eq!(p["joined_at"], Value::Time(joined_at));
    w.done().await;
}

/// Worker drain (ADR 027): a stop mid-batch delivers the row in hand, gives the claimed rows not started back
/// (pending, attempt not counted) and claims nothing more; another dispatcher sends each of them once, at once.
#[tokio::test]
async fn a_stop_mid_batch_sends_the_row_in_hand_and_gives_the_rest_back() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    for i in 0..4 {
        let tutor = Uuid::new_v4();
        w.phone(tutor, &format!("+155503{i:02}")).await;
        w.enqueue(intent(PROVIDER, tutor, Uuid::new_v4(), "t1"))
            .await
            .unwrap();
    }
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    let d = sms_on(&w.k, &provider).stop_after(1);
    let r = d.dispatch_once(w.tenant).await.unwrap();
    assert_eq!((r.sent, r.released), (1, 3), "{r:?}");
    assert_eq!(provider.calls().len(), 1);
    let rows = w.db.deliveries(w.tenant).await;
    assert_eq!(
        rows.iter()
            .filter(|r| r.state == "pending" && r.attempts == 0)
            .count(),
        3,
        "the claimed rows not started were not given back: {rows:?}"
    );
    assert_eq!(
        d.dispatch_once(w.tenant).await.unwrap(),
        DispatchReport::default(),
        "a stopped dispatcher claims nothing"
    );
    let other = sms_on(&w.k, &provider);
    assert_eq!(other.drain(w.tenant).await.unwrap().sent, 3);
    let calls = provider.calls();
    let unique: BTreeSet<&String> = calls.iter().collect();
    assert_eq!((calls.len(), unique.len()), (4, 4), "each row sent once");
    w.done().await;
}

/// Worker drain past the grace (ADR 027): the dispatcher gives back every row it still holds, pending with the
/// attempt not counted, except the row in hand when the round was cut off (its message may have been sent).
#[tokio::test]
async fn release_held_gives_back_the_dispatchers_rows_but_the_one_in_hand() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    for i in 0..3 {
        let tutor = Uuid::new_v4();
        w.phone(tutor, &format!("+155504{i:02}")).await;
        w.enqueue(intent(PROVIDER, tutor, Uuid::new_v4(), "t1"))
            .await
            .unwrap();
    }
    let provider = Arc::new(ProviderStub::new(ChannelMode::Live));
    let d = sms_on(&w.k, &provider);
    let held = d.claim(w.tenant).await.unwrap();
    assert_eq!(held.len(), 3);
    d.cut_off_holding(w.tenant, held[0].id);
    let released: usize = d
        .release_held()
        .await
        .into_iter()
        .map(|(_, r)| r.unwrap())
        .sum();
    assert_eq!(released, 2, "the rows not started are given back");
    let rows = w.db.deliveries(w.tenant).await;
    let pending = rows
        .iter()
        .filter(|r| r.state == "pending" && r.attempts == 0)
        .count();
    let in_hand: Vec<_> = rows.iter().filter(|r| r.id == held[0].id).collect();
    assert_eq!(pending, 2, "{rows:?}");
    assert_eq!(
        in_hand.iter().map(|r| r.state.as_str()).collect::<Vec<_>>(),
        ["sending"],
        "the row in hand keeps its lease: {rows:?}"
    );
    let other = sms_on(&w.k, &provider);
    assert_eq!(
        other.drain(w.tenant).await.unwrap().sent,
        2,
        "another dispatcher sends the given-back rows at once"
    );
    w.done().await;
}

/// k-access-end: a guardian whose membership has ended is told nothing; a guardian still live is reached instead.
#[tokio::test]
async fn an_ended_guardian_is_not_reached() {
    let Some(w) = world(Environment::Test).await else {
        return;
    };
    let t = w.tenant;
    let [child, gone, kept] = [(); 3].map(|_| Uuid::new_v4());
    for (g, n) in [(gone, "+15550121"), (kept, "+15550122")] {
        w.db.add_contact_point(
            t,
            ContactPoint {
                party: g,
                channel: "sms",
                value: n,
                verified: true,
                purposes: PURPOSE,
                preferred: false,
                opted_out: false,
            },
        )
        .await;
        w.db.add_guardian(t, ActorId(g), w.net, &[child]).await;
    }
    // The first guardian (in id order) ended a minute before the kernel's clock: without the end it is the one
    // reached. The second ends a minute after it: still live.
    let (gone, kept) = if gone < kept {
        (gone, kept)
    } else {
        (kept, gone)
    };
    for (g, ends) in [
        (gone, "2026-12-01T11:59:00Z"),
        (kept, "2026-12-01T12:01:00Z"),
    ] {
        w.db.exec(&format!(
            "UPDATE memberships SET ends_at = '{ends}' WHERE tenant_id = '{}' AND actor_id = '{g}'",
            t.0
        ))
        .await;
    }
    w.enqueue(intent(FAMILY, child, Uuid::new_v4(), "t1"))
        .await
        .unwrap();
    let (d, cap) = w.capture_dispatcher();
    d.drain(t).await.unwrap();
    let rows = w.db.deliveries(t).await;
    assert_eq!(
        rows.iter()
            .find(|r| r.recipient == child)
            .and_then(|r| r.reached),
        Some(kept),
        "an ended guardian is never reached; a live one is"
    );
    assert!(cap.captured(t).iter().all(|m| m.to != gone));
    w.done().await;
}

/// A provider without a status API: it sends, and never knows afterwards.
fn mute() -> Arc<ProviderStub> {
    let p = Arc::new(ProviderStub::new(ChannelMode::Live));
    p.without_status();
    p
}

impl W {
    /// One message to a tutor with a phone.
    async fn one(&self) -> Uuid {
        let tutor = Uuid::new_v4();
        self.phone(tutor, "+15550100").await;
        self.id_of(intent(PROVIDER, tutor, Uuid::new_v4(), "t1"))
            .await
    }
    /// Claimed, sent, and the dispatcher dies before its mark.
    async fn sent_then_died(&self, d: &Dispatcher) {
        let c = d.claim(self.tenant).await.unwrap();
        d.send_then_crash(self.tenant, &c[0]).await.unwrap();
        self.db.expire_leases(self.tenant).await;
    }
    /// Rounds an hour apart, more than any cap.
    async fn rounds(&self, d: &Dispatcher) {
        for _ in 0..12 {
            d.drain(self.tenant).await.unwrap();
            self.clock.advance(TimeDelta::hours(1));
        }
    }
}

/// Asking whether a message arrived costs no send: after three outages and a crash that sent nothing, it still goes.
/// The row then says how many sends it took.
#[tokio::test]
async fn a_message_that_never_arrived_keeps_its_sends() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    for (outages, crashes) in [(3, 1), (0, 4)] {
        w.clock.set(at(NOON));
        w.one().await;
        let p = Arc::new(ProviderStub::new(ChannelMode::Live));
        let d = sms_on(&w.k, &p);
        p.fail_next(outages);
        for _ in 0..outages {
            d.drain(w.tenant).await.unwrap();
            w.clock.advance(TimeDelta::hours(1));
        }
        for _ in 0..crashes {
            p.time_out_next(&[false]);
            w.sent_then_died(&d).await;
            assert_eq!(d.drain(w.tenant).await.unwrap().unknown, 1);
            w.clock.advance(TimeDelta::hours(1));
            // The question alone: the stop comes before the first send.
            let stopping = sms_on(&w.k, &p).stop_after(0);
            stopping.dispatch_once(w.tenant).await.unwrap();
        }
        w.rounds(&d).await;
        assert_eq!(
            p.delivered().len(),
            1,
            "A MESSAGE THAT NEVER LEFT IS GIVEN UP"
        );
        let row = &w.db.deliveries(w.tenant).await[0];
        assert_eq!((row.state.as_str(), row.attempts), ("sent", 5));
        w.db.exec("DELETE FROM deliveries; DELETE FROM contact_points")
            .await;
    }
    w.done().await;
}

/// A send on the last attempt is asked about like any other: it arrived.
#[tokio::test]
async fn a_crash_on_the_last_attempt_is_asked_about() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    w.one().await;
    let p = Arc::new(ProviderStub::new(ChannelMode::Live));
    let d = sms_on(&w.k, &p);
    p.fail_next(5);
    for _ in 0..5 {
        d.drain(w.tenant).await.unwrap();
        w.clock.advance(TimeDelta::hours(1));
    }
    w.sent_then_died(&d).await;
    w.rounds(&d).await;
    let row = &w.db.deliveries(w.tenant).await[0];
    assert_eq!(
        (row.state.as_str(), row.attempts),
        ("sent", 6),
        "A MESSAGE THAT ARRIVED IS CALLED LOST"
    );
    assert_eq!(p.calls().len(), 6);
    w.done().await;
}

/// Nobody can tell whether it arrived: the row ends dead and says so, after the questions and not the sends, and the
/// other child's row does not bring the guardian a second one.
#[tokio::test]
async fn a_message_nobody_can_tell_of_ends_dead_and_is_not_sent_through_a_sibling() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    let (a, b, g, rec) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    w.db.add_guardian(w.tenant, ActorId(g), w.net, &[a, b])
        .await;
    w.phone(g, "+15550101").await;
    let first = w.id_of(intent(FAMILY, a, rec, "t1")).await;
    let p = mute();
    let d = sms_on(&w.k, &p);
    w.sent_then_died(&d).await;
    let other = w.id_of(intent(FAMILY, b, rec, "t1")).await;
    w.rounds(&d).await;
    w.rounds(&d).await;
    assert_eq!(p.calls().len(), 1, "THE SAME PERSON GOT IT TWICE");
    let rows = w.db.deliveries(w.tenant).await;
    let of = |id: Uuid| rows.iter().find(|r| r.id == id).unwrap();
    assert_eq!(of(first).state, "dead");
    let told = "SELECT count(*) FROM deliveries WHERE state = 'dead' AND reason = \
        '{\"code\": \"messaging.attempts_exhausted\", \
          \"params\": {\"attempts\": 1, \"last\": \"messaging.result_unknown\"}}'::jsonb";
    assert_eq!(
        w.db.scalar(told).await,
        1,
        "THE STAFF ARE NOT TOLD IT MAY HAVE ARRIVED"
    );
    assert_eq!(of(other).state, "refused");
    assert_eq!(
        of(other).reason.as_deref(),
        Some("messaging.already_reached")
    );
    w.done().await;
}

/// A provider slower than the lease: the send is given up in time, as a result nobody knows, so no other dispatcher
/// asks about a message still on its way.
#[tokio::test]
async fn a_send_ends_before_its_lease() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    w.one().await;
    let p = Arc::new(ProviderStub::new(ChannelMode::Live));
    p.delay(std::time::Duration::from_secs(8));
    let k = w.kernel_with(
        w.clock.clone(),
        &[("messaging.lease_seconds", serde_json::json!(6))],
    );
    let r = sms_on(&k, &p).dispatch_once(w.tenant).await.unwrap();
    assert_eq!(
        (r.unknown, r.lost, r.sent),
        (1, 0, 0),
        "A SEND OUTLIVED ITS LEASE: {r:?}"
    );
    w.done().await;
}

/// The answer comes when the row is somebody else's, or given up: a receipt is proof, whoever holds the row.
#[tokio::test]
async fn a_late_receipt_counts() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    for (rounds, state) in [(1, "unknown"), (12, "dead")] {
        w.clock.set(at(NOON));
        let id = w.one().await;
        let p = mute();
        p.delay(std::time::Duration::from_millis(3000));
        let (d1, d2) = (sms_on(&w.k, &p), sms_on(&w.k, &p));
        let (r, before) = tokio::join!(d1.dispatch_once(w.tenant), async {
            // Until the first dispatcher let the row go.
            while w.db.deliveries(w.tenant).await[0].reason.is_none() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            w.db.expire_leases(w.tenant).await;
            for _ in 0..rounds {
                d2.drain(w.tenant).await.unwrap();
                w.clock.advance(TimeDelta::hours(1));
            }
            w.db.deliveries(w.tenant).await[0].state.clone()
        });
        assert_eq!(before, state);
        assert_eq!(r.unwrap().sent, 1, "A RECEIPT WAS THROWN AWAY: {state}");
        let row = w.db.deliveries(w.tenant).await.remove(0);
        assert_eq!((row.id, row.state.as_str(), row.attempts), (id, "sent", 1));
        assert_eq!(p.calls().len(), 1);
        w.db.exec("DELETE FROM deliveries; DELETE FROM contact_points")
            .await;
    }
    w.done().await;
}

/// A send that ends unknown after its row went to another dispatcher leaves the row to that one.
#[tokio::test]
async fn a_late_unknown_leaves_the_row_to_who_holds_it() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    w.one().await;
    let p = mute();
    p.delay(std::time::Duration::from_millis(1500));
    p.time_out_next(&[true]);
    let d = sms_on(&w.k, &p);
    let (r, ()) = tokio::join!(d.dispatch_once(w.tenant), async {
        while w.db.deliveries(w.tenant).await[0].reason.is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        w.db.exec("UPDATE deliveries SET lease_owner = gen_random_uuid()")
            .await;
    });
    let r = r.unwrap();
    assert_eq!(
        (r.lost, r.unknown),
        (1, 0),
        "ANOTHER'S ROW WAS TAKEN: {r:?}"
    );
    assert_eq!(w.db.deliveries(w.tenant).await[0].state, "sending");
    w.done().await;
}

/// A row that was let go is asked about before any other rule sees it: a stop gives it back as it was, and quiet
/// hours, which write a reason of their own, never turn it into a new message.
#[tokio::test]
async fn a_stop_and_quiet_hours_keep_that_it_was_let_go() {
    let Some(w) = world(Environment::Production).await else {
        return;
    };
    w.one().await;
    let p = Arc::new(ProviderStub::new(ChannelMode::Live));
    let d = sms_on(&w.k, &p);
    w.sent_then_died(&d).await;
    let stopping = sms_on(&w.k, &p).stop_after(0);
    let r = stopping.dispatch_once(w.tenant).await.unwrap();
    assert_eq!(r.released, 1, "{r:?}");
    w.clock.set(at("2026-12-01T22:00:00Z"));
    let r = d.drain(w.tenant).await.unwrap();
    assert_eq!(
        (r.unknown, r.deferred),
        (1, 0),
        "A HOLD FORGOT THAT IT MAY HAVE ARRIVED: {r:?}"
    );
    w.rounds(&d).await;
    assert_eq!(p.calls().len(), 1);
    w.done().await;
}
