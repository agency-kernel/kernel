//! The outbox behind a tenant's connection (ADR 037 decision 1, orchestrator #91), on a real database: a channel
//! named like a kind that sends to people (`sms` here) is gated by the tenant's connection for that kind.
//! - `off` sends nothing (refused `connection.not_on`);
//! - `testing` sends to the test recipients only. Anyone else's message is refused (`connection.not_on`, never
//!   sent later) when the connection has not proven itself. When it has, the message is held (pending,
//!   `connection.held`): it is sent after a successful test, and settles refused at the hold's end, at `off` and
//!   at a move to another provider;
//! - a row prepared before the admin set `off` is checked again under the connections lock before it is sent.
use std::sync::{Arc, Mutex};

use adapter_channels::{CaptureChannels, ProviderStub};
use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::messaging::{ChannelMode, Channels, DeliveryIntent, Environment, Targets};
use kernel_api::{ActorId, Cause, Clock, RecordId, Records, RequestCtx, TenantId, Write};
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::connections::{
    ConnectionPut, Outcome, ProviderDecl, SettingDecl, SettingType, SettingValue,
};
use crate::testkit::{ContactPoint, TestDb};
use crate::tests::settings::waiting_on_locks;
use crate::{DispatchReport, Dispatcher, Kernel};

struct MutClock(Mutex<DateTime<Utc>>);

impl Clock for MutClock {
    fn now(&self, _: TenantId) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }
}

const PROVIDER: &str = "provider_late.tell_provider";
const PURPOSE: &[&str] = &["session_updates"];
const TEST_PHONE: &str = "+15550100";
const OTHER_PHONE: &str = "+15550199";

fn providers() -> Vec<ProviderDecl> {
    vec![
        ProviderDecl {
            kind: "sms",
            id: "sms-one",
            settings: &[],
            secrets: &[],
            hosts: &[],
            templates: None,
        },
        ProviderDecl {
            kind: "sms",
            id: "sms-two",
            settings: &[],
            secrets: &[],
            hosts: &[],
            templates: None,
        },
    ]
}

struct W {
    db: TestDb,
    k: Arc<Kernel>,
    clock: Arc<MutClock>,
    tenant: TenantId,
    admin: ActorId,
    tester: Uuid,
    other: Uuid,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    db.set_environment(tenant, Environment::Test).await;
    let net = Uuid::new_v4();
    db.add_org(tenant, &[(net, None)]).await;
    let admin = ActorId(Uuid::new_v4());
    db.bootstrap_member(tenant, admin, net, "coordinator", &[net])
        .await;
    let clock = Arc::new(MutClock(Mutex::new(
        DateTime::parse_from_rfc3339("2026-12-01T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc),
    )));
    let k = Arc::new(
        db.kernel(clock.clone())
            .with_providers(providers())
            .expect("providers"),
    );
    let (tester, other) = (Uuid::new_v4(), Uuid::new_v4());
    for (p, n) in [(tester, TEST_PHONE), (other, OTHER_PHONE)] {
        db.add_contact_point(tenant, ContactPoint::verified(p, "sms", n, PURPOSE))
            .await;
    }
    let w = W {
        db,
        k,
        clock,
        tenant,
        admin,
        tester,
        other,
    };
    w.k.set_tenant_setting(
        &w.admin(),
        "messaging.test_recipients",
        serde_json::json!([TEST_PHONE]),
    )
    .await
    .unwrap();
    // Quiet hours never apply here: the gate is what is tested.
    w.k.set_tenant_setting(
        &w.admin(),
        "messaging.quiet_hours_channels",
        serde_json::json!([]),
    )
    .await
    .unwrap();
    Some(w)
}

impl W {
    fn admin(&self) -> RequestCtx {
        RequestCtx::user(self.tenant, self.admin)
    }
    fn sys(&self) -> RequestCtx {
        RequestCtx::system(self.tenant, Cause::Timer)
    }
    fn dispatcher(&self) -> Dispatcher {
        let cap: Arc<dyn Channels> = Arc::new(CaptureChannels::new());
        Dispatcher::new(self.k.clone(), cap).unwrap()
    }
    async fn send_to(&self, to: Uuid) -> Uuid {
        let i = DeliveryIntent {
            flow: "occurrence".into(),
            step: PROVIDER.into(),
            recipient: to,
            record: RecordId(Uuid::new_v4()),
            occurrence: Uuid::new_v4().to_string(),
            params: serde_json::json!({ "starts_at": "2026-12-01T16:00:00+00:00" }),
            targets: Targets::default(),
        };
        let v = self
            .k
            .batch(&self.sys(), vec![Write::Deliver(Box::new(i))])
            .await
            .unwrap();
        match v[0]["id"] {
            kernel_api::Value::Uuid(u) => u,
            ref other => panic!("{other:?}"),
        }
    }
    async fn put(&self, provider: &str, off: Option<bool>) -> i64 {
        let put = ConnectionPut {
            provider: provider.into(),
            settings: Default::default(),
            off,
        };
        self.k
            .put_connection(&self.admin(), "sms", put)
            .await
            .unwrap()
            .version
            .unwrap()
    }
    async fn tested(&self, version: i64) {
        self.k
            .connection_tested(&self.admin(), "sms", version, Outcome::Succeeded)
            .await
            .unwrap();
    }
    /// The connection back in `testing` with a new version, as a key rotation leaves it (proven kept).
    async fn rotate(&self) -> i64 {
        self.db
            .exec(&format!(
                "UPDATE tenant_connections SET state = 'testing', version = version + 1 \
                 WHERE tenant_id = '{}' AND kind = 'sms'",
                self.tenant.0
            ))
            .await;
        self.db
            .scalar(&format!(
                "SELECT version FROM tenant_connections WHERE tenant_id = '{}' AND kind = 'sms'",
                self.tenant.0
            ))
            .await
    }
    async fn row(&self, id: Uuid) -> (String, Option<String>) {
        let r = self
            .db
            .deliveries(self.tenant)
            .await
            .into_iter()
            .find(|r| r.id == id)
            .unwrap();
        (r.state, r.reason)
    }
}

fn st(s: &str, r: Option<&str>) -> (String, Option<String>) {
    (s.to_string(), r.map(str::to_string))
}

#[tokio::test]
async fn a_new_connection_in_testing_sends_to_test_recipients_only_and_never_later() {
    let Some(w) = world().await else { return };
    let d = w.dispatcher();
    let v = w.put("sms-one", None).await;
    let (to_tester, to_other) = (w.send_to(w.tester).await, w.send_to(w.other).await);
    let r = d.drain(w.tenant).await.unwrap();
    assert_eq!(w.row(to_tester).await, st("sent", None));
    assert_eq!(
        w.row(to_other).await,
        st("refused", Some("connection.not_on")),
        "A CONNECTION IN TESTING SENT TO SOMEONE OUTSIDE THE TEST LIST, OR AN UNTESTED ONE HELD IT FOR LATER"
    );
    assert_eq!((r.sent, r.refused, r.deferred), (1, 1, 0), "{r:?}");
    // Never sent later: a successful test does not bring it back.
    w.tested(v).await;
    assert_eq!(d.drain(w.tenant).await.unwrap().sent, 0);
    assert_eq!(w.row(to_other).await.0, "refused");
    // `on`: everyone.
    w.send_to(w.other).await;
    assert_eq!(d.drain(w.tenant).await.unwrap().sent, 1);
    // `off`: nobody, not even a test recipient.
    w.put("sms-one", Some(true)).await;
    let id = w.send_to(w.tester).await;
    assert_eq!(d.drain(w.tenant).await.unwrap().refused, 1);
    assert_eq!(
        w.row(id).await,
        st("refused", Some("connection.not_on")),
        "AN OFF CONNECTION SENT"
    );
    w.db.drop_db().await;
}

#[tokio::test]
async fn a_proven_connection_holds_messages_until_a_test_and_settles_them_at_off_or_expiry() {
    let Some(w) = world().await else { return };
    let d = w.dispatcher();
    let v = w.put("sms-one", None).await;
    w.tested(v).await;
    // A key rotation: back in testing, still proven. A message to a non-test recipient is held.
    let v = w.rotate().await;
    let held = w.send_to(w.other).await;
    assert_eq!(d.drain(w.tenant).await.unwrap().deferred, 1);
    assert_eq!(
        w.row(held).await,
        st("pending", Some("connection.held")),
        "A PROVEN CONNECTION IN TESTING DID NOT HOLD THE MESSAGE"
    );
    // A successful test of the new version sends it.
    w.tested(v).await;
    assert_eq!(
        d.drain(w.tenant).await.unwrap().sent,
        1,
        "A SUCCESSFUL TEST DID NOT SEND THE HELD MESSAGE"
    );
    assert_eq!(w.row(held).await.0, "sent");

    // Held past `connections.hold_max_hours` (48): refused at its next look.
    w.rotate().await;
    let old = w.send_to(w.other).await;
    assert_eq!(d.drain(w.tenant).await.unwrap().deferred, 1);
    let now = w.clock.now(w.tenant);
    w.db.exec(&format!(
        "UPDATE deliveries SET created_at = '{}', next_at = '{}' WHERE id = '{old}'",
        (now - TimeDelta::hours(49)).to_rfc3339(),
        now.to_rfc3339()
    ))
    .await;
    let r = d.drain(w.tenant).await.unwrap();
    assert_eq!(
        w.row(old).await,
        st("refused", Some("connection.not_on")),
        "A HELD MESSAGE OUTLIVED ITS HOLD"
    );
    assert_eq!(r.refused, 1, "{r:?}");

    // Off settles every held message in the PUT's transaction.
    let at_off = w.send_to(w.other).await;
    assert_eq!(d.drain(w.tenant).await.unwrap().deferred, 1);
    w.put("sms-one", Some(true)).await;
    assert_eq!(
        w.row(at_off).await,
        st("refused", Some("connection.not_on")),
        "SETTING OFF LEFT A HELD MESSAGE TO SEND LATER"
    );
    w.db.drop_db().await;
}

#[tokio::test]
async fn moving_to_another_provider_settles_held_messages() {
    let Some(w) = world().await else { return };
    let d = w.dispatcher();
    let v = w.put("sms-one", None).await;
    w.tested(v).await;
    w.rotate().await;
    let held = w.send_to(w.other).await;
    assert_eq!(d.drain(w.tenant).await.unwrap().deferred, 1);
    let v = w.put("sms-two", None).await;
    assert_eq!(
        w.row(held).await,
        st("refused", Some("connection.not_on")),
        "A MOVE TO ANOTHER PROVIDER LEFT A HELD MESSAGE TO SEND LATER"
    );
    // The new provider is not proven: a test of it sends nothing held before.
    w.tested(v).await;
    assert_eq!(d.drain(w.tenant).await.unwrap().sent, 0);
    w.db.drop_db().await;
}

/// Until the drain waits on the lock the test holds; one that ended without waiting is judged by what it did.
pub(super) async fn until_waiting(db: &TestDb, run: &JoinHandle<DispatchReport>) {
    let ended = async {
        while !run.is_finished() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    tokio::select! {
        () = waiting_on_locks(db, 1) => {}
        () = ended => {}
    }
}

/// #91 (b): a row prepared while the connection was `on` meets the connection again under the lock its PUT takes;
/// an `off` committed in between stops it.
#[tokio::test]
async fn a_message_prepared_before_off_is_not_sent_after_it() {
    let Some(w) = world().await else { return };
    let v = w.put("sms-one", None).await;
    w.tested(v).await;
    let id = w.send_to(w.other).await;
    // Another writer holds the tenant's connections lock, as a PUT does.
    let held =
        w.db.hold(&format!(
            "SELECT pg_advisory_xact_lock(hashtextextended('{}'::uuid::text || '/connections', 0))",
            w.tenant.0
        ))
        .await;
    let d = w.dispatcher();
    let tenant = w.tenant;
    let run = tokio::spawn(async move { d.drain(tenant).await.unwrap() });
    // The dispatcher prepares the row (connection `on`) and waits for the lock in reserve.
    until_waiting(&w.db, &run).await;
    held.exec(&format!(
        "UPDATE tenant_connections SET state = 'off' WHERE tenant_id = '{}' AND kind = 'sms'",
        w.tenant.0
    ))
    .await;
    held.release().await;
    let r = run.await.unwrap();
    assert_eq!(
        r.sent, 0,
        "A MESSAGE PREPARED BEFORE OFF WAS SENT AFTER IT: {r:?}"
    );
    // Back in the queue, given its attempt back; the gate refuses it at its next claim.
    assert_eq!(w.row(id).await, st("pending", Some("connection.changed")));
    let r = w.dispatcher().drain(w.tenant).await.unwrap();
    assert_eq!((r.sent, r.refused), (0, 1), "{r:?}");
    assert_eq!(w.row(id).await, st("refused", Some("connection.not_on")));
    w.db.drop_db().await;
}

/// rev1 #101 NIT 3: a hold decided just before a move's PUT, and written just after its `settle_held`, would
/// survive the move and go out once the new provider passed its test. The hold is written under the same lock,
/// and only if the connection is still the one it was decided for.
#[tokio::test]
async fn a_hold_decided_before_a_move_is_not_written_after_it() {
    let Some(w) = world().await else { return };
    let v = w.put("sms-one", None).await;
    w.tested(v).await;
    w.rotate().await;
    let id = w.send_to(w.other).await;
    let held =
        w.db.hold(&format!(
            "SELECT pg_advisory_xact_lock(hashtextextended('{}'::uuid::text || '/connections', 0))",
            w.tenant.0
        ))
        .await;
    let d = w.dispatcher();
    let tenant = w.tenant;
    let run = tokio::spawn(async move { d.drain(tenant).await.unwrap() });
    // The dispatcher decides to hold (proven, in testing) and waits for the lock to write it.
    until_waiting(&w.db, &run).await;
    // What a move commits under the lock: a new version, not proven.
    held.exec(&format!(
        "UPDATE tenant_connections SET version = version + 1, proven = false \
         WHERE tenant_id = '{}' AND kind = 'sms'",
        w.tenant.0
    ))
    .await;
    held.release().await;
    run.await.unwrap();
    assert_eq!(
        w.row(id).await,
        st("pending", Some("connection.changed")),
        "A HOLD DECIDED BEFORE A MOVE WAS WRITTEN AFTER IT"
    );
    // It meets the gate again: the new version is not proven, so it is refused, never sent by it.
    let r = w.dispatcher().drain(w.tenant).await.unwrap();
    assert_eq!((r.sent, r.refused), (0, 1), "{r:?}");
    w.db.drop_db().await;
}

const fn asks(name: &'static str) -> SettingDecl {
    SettingDecl {
        name,
        ty: SettingType::Confirmed,
        required: true,
        routes_credential: false,
        retest: false,
    }
}

/// The deployment's next version, whose `sms-one` asks for a yes to two things.
fn asking(w: &W) -> Kernel {
    let mut k = w.db.kernel(w.clock.clone());
    let mut ps = providers();
    ps[0].settings = const { &[asks("tracking"), asks("contacts")] };
    k.providers = Arc::new(ps);
    k
}

/// ADR 037 decision 1: messages held by a proven connection, then its provider gains a confirmation. It reads as off
/// with no PUT, so the next PUT, whichever it is, settles them: a later test must not send them.
#[tokio::test]
async fn a_connection_off_for_want_of_a_yes_never_sends_what_it_held() {
    let Some(w) = world().await else { return };
    let yes = [("tracking", true), ("contacts", true)];
    for off in [false, true] {
        let v = w.put("sms-one", Some(false)).await;
        w.tested(v).await;
        w.rotate().await;
        let held = w.send_to(w.other).await;
        assert_eq!(w.dispatcher().drain(w.tenant).await.unwrap().deferred, 1);
        let put = ConnectionPut {
            provider: "sms-one".into(),
            settings: yes
                .iter()
                .map(|(n, v)| (n.to_string(), SettingValue::Bool(*v)))
                .collect(),
            off: Some(off),
        };
        asking(&w)
            .put_connection(&w.admin(), "sms", put)
            .await
            .unwrap();
        assert_eq!(
            w.row(held).await,
            st("refused", Some("connection.not_on")),
            "A MESSAGE HELD BEFORE THE CONNECTION WENT OFF IS LEFT TO SEND LATER (off: {off})"
        );
        w.db.exec(&format!(
            "DELETE FROM tenant_connections WHERE tenant_id = '{}'",
            w.tenant.0
        ))
        .await;
    }
    w.db.drop_db().await;
}

/// ADR 037 decision 3: only `true`, to each thing asked, is a yes.
#[tokio::test]
async fn only_true_to_each_thing_asked_is_a_yes() {
    let Some(w) = world().await else { return };
    let k = asking(&w);
    let yes = serde_json::json!({ "tracking": true, "contacts": true });
    assert!(!k.unconfirmed("sms-one", &yes));
    for one in ["tracking", "contacts"] {
        assert!(
            k.unconfirmed("sms-one", &serde_json::json!({ one: true })),
            "ONE YES OF TWO WAS ENOUGH: {one}"
        );
    }
    for (a, b) in [
        ("null", "null"),
        ("true", "false"),
        ("true", "\"true\""),
        ("true", "1"),
    ] {
        let s = format!("{{\"tracking\": {a}, \"contacts\": {b}}}");
        assert!(
            k.unconfirmed("sms-one", &serde_json::from_str(&s).unwrap()),
            "TAKEN AS A YES: {s}"
        );
    }
    assert!(!k.unconfirmed("sms-two", &serde_json::json!({})));
    w.db.drop_db().await;
}
/// ADR 007: the agency changes its provider between a crash and the question. The new one never saw the message and
/// would say so, truthfully: it is not asked, and nobody sends again. Back at the first provider, it is asked.
#[tokio::test]
async fn only_the_provider_that_got_a_message_is_asked() {
    let Some(w) = world().await else { return };
    w.db.set_environment(w.tenant, Environment::Production)
        .await;
    let on = |p: &Arc<ProviderStub>| w.dispatcher().with_adapter("sms", p.clone());
    let (one, two) = (
        Arc::new(ProviderStub::new(ChannelMode::Live)),
        Arc::new(ProviderStub::new(ChannelMode::Live)),
    );
    let v = w.put("sms-one", None).await;
    w.tested(v).await;
    let id = w.send_to(w.other).await;
    let d = on(&one);
    let c = d.claim(w.tenant).await.unwrap();
    d.send_then_crash(w.tenant, &c[0]).await.unwrap();
    w.db.expire_leases(w.tenant).await;
    let v = w.put("sms-two", None).await;
    w.tested(v).await;
    let d = on(&two);
    for _ in 0..3 {
        d.drain(w.tenant).await.unwrap();
        *w.clock.0.lock().unwrap() += TimeDelta::hours(1);
    }
    assert_eq!(
        (one.calls().len(), two.calls().len()),
        (1, 0),
        "THE NEW PROVIDER SENT IT AGAIN"
    );
    assert_eq!(w.row(id).await.0, "unknown");
    w.put("sms-one", None).await;
    on(&one).drain(w.tenant).await.unwrap();
    assert_eq!(w.row(id).await, st("sent", None));
    assert_eq!(one.calls().len(), 1);
    w.db.drop_db().await;
}
