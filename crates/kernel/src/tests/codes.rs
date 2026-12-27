//! Sign-up codes (kernel `identity::codes`, f-self-signup): a code goes out only where the agency takes sign-ups, to a
//! well-formed address, at most `identity.code_sends_per_hour` times an hour per address; only its hash is kept; it
//! is checked for its own sign-in only, once, before it expires and within `identity.code_attempts_max` tries.
use std::sync::Arc;

use std::sync::Mutex;

use kernel_api::{PortError, TenantId};
use tokio_postgres::Client;
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::{IssuedCode, Kernel, KernelError, StaticDirectory};

const ISS: &str = "https://id.example.test";
const ADA: (&str, &str) = (ISS, "sub-ada");
const EVE: (&str, &str) = (ISS, "sub-eve");

struct World {
    _db: TestDb,
    admin: Client,
    k: Arc<Kernel>,
    a: TenantFx,
    b: TenantFx,
    /// Every code issued, in order (what the dispatcher sends).
    sent: Mutex<Vec<(TenantId, IssuedCode)>>,
}

async fn world() -> Option<World> {
    let db = TestDb::new().await?;
    let admin = db.admin().await;
    let (a, b) = (
        seed_tenant(&admin, "public").await,
        seed_tenant(&admin, "public").await,
    );
    add_tenant(&admin, a.id.0, "shared", None, None).await;
    add_tenant(&admin, b.id.0, "shared", None, None).await;
    let k = Arc::new(db.kernel(Arc::new(StaticDirectory::default()), NOW, 4, &[]));
    let w = World {
        _db: db,
        admin,
        k,
        a,
        b,
        sent: Mutex::default(),
    };
    w.set(w.a.id, "identity.self_signup", "true").await;
    w.set(w.a.id, "identity.terms_version", "\"v1\"").await;
    Some(w)
}

fn code(e: KernelError) -> String {
    PortError::from(e).reason().code
}

impl World {
    async fn set(&self, t: TenantId, key: &str, json: &str) {
        self.admin
            .execute(
                "DELETE FROM config_values WHERE tenant_id = $1 AND key = $2",
                &[&t.0, &key],
            )
            .await
            .unwrap();
        self.admin
            .execute(
                "INSERT INTO config_values (tenant_id, id, key, value) VALUES ($1, $2, $3, $4::text::jsonb)",
                &[&t.0, &Uuid::new_v4(), &key, &json],
            )
            .await
            .unwrap();
    }
    async fn send(
        &self,
        t: TenantId,
        who: (&str, &str),
        channel: &str,
        address: &str,
    ) -> Result<(), String> {
        let c = self
            .k
            .issue_signup_code(t, who, channel, address)
            .await
            .map_err(code)?;
        self.sent.lock().unwrap().push((t, c));
        Ok(())
    }
    async fn check(
        &self,
        t: TenantId,
        who: (&str, &str),
        channel: &str,
        address: &str,
        c: &str,
    ) -> Result<String, String> {
        self.k
            .check_signup_code(t, who, channel, address, c)
            .await
            .map_err(code)
    }
    fn issued(&self, t: TenantId) -> Vec<IssuedCode> {
        let sent = self.sent.lock().unwrap();
        sent.iter()
            .filter(|(x, _)| *x == t)
            .map(|(_, c)| c.clone())
            .collect()
    }
    /// The last code issued in `t`, and its address.
    fn last(&self, t: TenantId) -> (String, String) {
        let c = self.issued(t).pop().expect("a code was issued");
        (c.code, c.address)
    }
    async fn one(&self, sql: &str) -> i64 {
        self.admin.query_one(sql, &[]).await.unwrap().get(0)
    }
}

#[tokio::test]
async fn a_code_goes_only_where_the_agency_takes_signups_to_a_well_formed_address() {
    let Some(w) = world().await else { return };
    // Tenant B takes no sign-ups, and an unknown agency answers the same.
    for t in [w.b.id, TenantId(Uuid::new_v4())] {
        assert_eq!(
            w.send(t, ADA, "email", "ada@example.test").await,
            Err("identity.not_member".into()),
            "no code where the agency takes no sign-ups"
        );
    }
    for (channel, address) in [
        ("email", "not an address"),
        ("email", "ada@example"),
        ("sms", "0612345678"),
        ("sms", "+33 6 12"),
        ("sms", "+33612345678x"),
        ("in_app", "ada@example.test"),
    ] {
        assert_eq!(
            w.send(w.a.id, ADA, channel, address).await,
            Err("identity.code_address_invalid".into()),
            "{channel} {address}"
        );
    }
    assert_eq!(w.one("SELECT count(*) FROM signup_codes").await, 0);
    assert!(w.issued(w.a.id).is_empty());
    // A phone number is kept without its spaces, an email address in lower case.
    w.send(w.a.id, ADA, "sms", "+33 6 12 34 56 78")
        .await
        .unwrap();
    w.send(w.a.id, ADA, "email", " Ada@Example.test ")
        .await
        .unwrap();
    let sent = w.issued(w.a.id);
    let to: Vec<_> = sent
        .iter()
        .map(|c| (c.channel.as_str(), c.address.as_str()))
        .collect();
    assert_eq!(to, [("sms", "+33612345678"), ("email", "ada@example.test")]);
}

#[tokio::test]
async fn only_the_hash_of_a_code_is_kept_and_it_is_checked_once_for_its_own_sign_in() {
    let Some(w) = world().await else { return };
    w.send(w.a.id, ADA, "email", "ada@example.test")
        .await
        .unwrap();
    let (c, address) = w.last(w.a.id);
    assert!(c.len() == 6 && c.chars().all(|d| d.is_ascii_digit()), "{c}");
    let stored = w
        .admin
        .query_one(
            "SELECT count(*) FROM signup_codes WHERE code_hash LIKE '%' || $1 || '%' OR account LIKE '%sub-ada%'",
            &[&c],
        )
        .await
        .unwrap()
        .get::<_, i64>(0);
    assert_eq!(stored, 0, "no code and no subject in clear");
    let wrong = if c == "000000" { "000001" } else { "000000" };
    assert_eq!(
        w.check(w.a.id, ADA, "email", &address, wrong).await,
        Err("identity.code_invalid".into())
    );
    assert_eq!(
        w.one("SELECT attempts FROM signup_codes").await,
        1,
        "a wrong code counts"
    );
    // Another sign-in, another agency or another address never uses it.
    for (t, who, a, why) in [
        (w.a.id, EVE, address.as_str(), "another sign-in"),
        (w.b.id, ADA, address.as_str(), "another agency"),
        (w.a.id, ADA, "eve@example.test", "another address"),
    ] {
        assert!(
            w.check(t, who, "email", a, &c).await.is_err(),
            "the code of a sign-in and an address is theirs only: {why}"
        );
    }
    let proof = w.check(w.a.id, ADA, "email", &address, &c).await.unwrap();
    assert_eq!(proof.len(), 64);
    assert_eq!(
        w.check(w.a.id, ADA, "email", &address, &c).await,
        Err("identity.code_invalid".into()),
        "a code is used once"
    );
    let kept: String = w
        .admin
        .query_one("SELECT proof_hash FROM signup_codes", &[])
        .await
        .unwrap()
        .get(0);
    assert_ne!(kept, proof, "only the proof's hash is kept");
}

#[tokio::test]
async fn a_code_dies_after_its_tries_or_its_time_and_an_address_gets_few_codes() {
    let Some(w) = world().await else { return };
    w.set(w.a.id, "identity.code_attempts_max", "2").await;
    w.send(w.a.id, ADA, "sms", "+33612345678").await.unwrap();
    let (c, address) = w.last(w.a.id);
    let wrong = if c == "000000" { "000001" } else { "000000" };
    for _ in 0..2 {
        assert!(w.check(w.a.id, ADA, "sms", &address, wrong).await.is_err());
    }
    assert_eq!(
        w.check(w.a.id, ADA, "sms", &address, &c).await,
        Err("identity.code_invalid".into()),
        "the right code after the last try"
    );
    // A new code, expired. The first was sent a minute ago, so the resend wait never decides this test.
    w.admin
        .execute(
            "UPDATE signup_codes SET sent_at = sent_at - interval '1 minute'",
            &[],
        )
        .await
        .unwrap();
    w.send(w.a.id, ADA, "sms", "+33612345678").await.unwrap();
    let (c, _) = w.last(w.a.id);
    w.admin
        .execute(
            "UPDATE signup_codes SET expires_at = to_timestamp($1::bigint) WHERE attempts = 0",
            &[&NOW],
        )
        .await
        .unwrap();
    assert_eq!(
        w.check(w.a.id, ADA, "sms", &address, &c).await,
        Err("identity.code_invalid".into()),
        "an expired code"
    );
    // Two sent, three more this hour, then none, whoever asks.
    for _ in 0..3 {
        w.send(w.a.id, EVE, "sms", "+33 6 12 34 56 78")
            .await
            .unwrap();
    }
    assert_eq!(
        w.send(w.a.id, EVE, "sms", "+33612345678").await,
        Err("identity.code_limit".into()),
        "an address gets at most code_sends_per_hour codes an hour"
    );
    assert_eq!(w.issued(w.a.id).len(), 5);
    // Another address is not limited by it.
    w.send(w.a.id, EVE, "sms", "+33612345679").await.unwrap();
}

/// The code goes out once, on the channel's adapter only where the environment rule allows it (a live adapter in
/// production; a sandbox one in staging only for an allow-listed address), to capture elsewhere, and never through
/// the outbox: no delivery row keeps it.
#[tokio::test]
async fn a_code_goes_out_once_by_the_environment_rule_and_never_through_the_outbox() {
    use adapter_channels::{CaptureChannels, ProviderStub};
    use kernel_api::messaging::{ChannelMode, Channels};
    let Some(w) = world().await else { return };
    for (env, mode, live) in [
        ("production", ChannelMode::Live, true),
        ("staging", ChannelMode::Sandbox, false),
        ("test", ChannelMode::Sandbox, false),
    ] {
        w.admin
            .execute(
                "UPDATE tenants SET environment = $2 WHERE id = $1",
                &[&w.a.id.0, &env],
            )
            .await
            .unwrap();
        let cap = Arc::new(CaptureChannels::new());
        let sms = Arc::new(ProviderStub::new(mode));
        let (sink, adapter): (Arc<dyn Channels>, Arc<dyn Channels>) = (cap.clone(), sms.clone());
        let d = crate::Dispatcher::new(w.k.clone(), sink)
            .unwrap()
            .with_adapter("sms", adapter);
        d.send_signup_code(w.a.id, ADA, "sms", "+33 6 12 34 56 78")
            .await
            .unwrap();
        let sent = if live {
            sms.delivered()
        } else {
            cap.captured(w.a.id)
        };
        assert_eq!(
            (sms.delivered().len(), cap.captured(w.a.id).len()),
            if live { (1, 0) } else { (0, 1) },
            "{env}: the adapter only where the environment rule sends, capture elsewhere"
        );
        let m = &sent[0];
        assert_eq!(
            (
                m.template.as_str(),
                m.channel.as_str(),
                m.address.as_deref()
            ),
            ("message.identity.code", "sms", Some("+33612345678"))
        );
        let c = m.params["code"].as_str().unwrap();
        assert!(
            w.check(w.a.id, ADA, "sms", "+33612345678", c).await.is_ok(),
            "{env}: the code sent is the code kept"
        );
    }
    assert_eq!(
        w.one("SELECT count(*) FROM deliveries").await,
        0,
        "a code never goes through the outbox"
    );
}

/// The channel's connection holds for a code too (ADR 037 decision 1): `testing` reaches a test recipient only, `off`
/// nobody, `on` everyone.
#[tokio::test]
async fn a_code_leaves_over_a_proven_connection_only() {
    use adapter_channels::{CaptureChannels, ProviderStub};
    use kernel_api::messaging::ChannelMode;
    const TESTER: &str = "+33639980011";
    const OTHER: &str = "+33639980044";
    let Some(w) = world().await else { return };
    w.set(
        w.a.id,
        "messaging.test_recipients",
        &format!("[\"{TESTER}\"]"),
    )
    .await;
    let live = Arc::new(ProviderStub::new(ChannelMode::Live));
    let d = crate::Dispatcher::new(w.k.clone(), Arc::new(CaptureChannels::new()))
        .unwrap()
        .with_adapter("sms", live.clone());
    let not_on = || Err("connection.not_on".to_string());
    for (state, tester, other) in [
        ("testing", Ok(()), not_on()),
        ("off", not_on(), not_on()),
        ("on", Ok(()), Ok(())),
        ("failing", Ok(()), Ok(())),
    ] {
        w.admin
            .execute(
                "INSERT INTO tenant_connections (tenant_id, id, kind, provider, state, settings, version, proven, changed_by) \
                 VALUES ($1, $2, 'sms', 'sms-one', $3, '{}', 1, false, $2) \
                 ON CONFLICT (tenant_id, kind) DO UPDATE SET state = $3",
                &[&w.a.id.0, &Uuid::new_v4(), &state],
            )
            .await
            .unwrap();
        for (to, want) in [(TESTER, tester), (OTHER, other)] {
            let before = live.delivered().len();
            let got = d.send_signup_code(w.a.id, ADA, "sms", to).await;
            assert_eq!(
                got.map_err(|e| e.reason().code),
                want,
                "A CODE PASSED A CONNECTION THAT DOES NOT SEND YET: {state} {to}"
            );
            let left = live.delivered().len() - before;
            assert_eq!(left, usize::from(want.is_ok()), "{state} {to}");
        }
    }
}

/// A code by SMS is paid like any other: it counts in the agency's month, whoever sends first, unless it certainly did
/// not leave.
#[tokio::test]
async fn a_code_by_sms_counts_in_the_agencys_month() {
    use adapter_channels::{CaptureChannels, ProviderStub};
    use kernel_api::messaging::ChannelMode;
    const FULL: &str = "messaging.monthly_limit";
    let Some(w) = world().await else { return };
    let live = Arc::new(ProviderStub::new(ChannelMode::Live));
    let capture = || Arc::new(CaptureChannels::new());
    let none = crate::Dispatcher::new(w.k.clone(), capture()).unwrap();
    let d = crate::Dispatcher::new(w.k.clone(), capture())
        .unwrap()
        .with_adapter("sms", live.clone())
        .with_adapter("email", live.clone());
    w.admin
        .execute(
            "UPDATE tenants SET environment = 'production' WHERE id = $1",
            &[&w.a.id.0],
        )
        .await
        .unwrap();
    let mut n = 0;
    let mut send = async |d: &crate::Dispatcher, channel: &str| {
        n += 1;
        let to = match channel {
            "sms" => format!("+3363998{n:04}"),
            _ => format!("ada{n}@example.test"),
        };
        d.send_signup_code(w.a.id, ADA, channel, &to)
            .await
            .map_err(|e| e.reason().code)
    };
    w.set(w.a.id, "sms.monthly_max", "0").await;
    assert_eq!(
        send(&d, "sms").await,
        Err(FULL.into()),
        "A LIMIT OF ZERO LETS A CODE LEAVE"
    );
    w.set(w.a.id, "sms.monthly_max", "2").await;
    send(&none, "sms").await.unwrap();
    live.fail_next(1);
    assert!(send(&d, "sms").await.is_err());
    assert_eq!(send(&d, "sms").await, Ok(()));
    live.time_out_next(&[true]);
    assert_eq!(
        send(&d, "sms").await,
        Err("messaging.result_unknown".into()),
        "A CODE THAT NEVER LEFT IS PAID"
    );
    let calls = live.calls().len();
    assert_eq!(
        send(&d, "sms").await,
        Err(FULL.into()),
        "A CODE IS NOT COUNTED"
    );
    assert_eq!(live.calls().len(), calls, "nothing left");
    assert_eq!(send(&d, "email").await, Ok(()));
    // Last month's codes are last month's.
    w.admin
        .execute(
            "UPDATE signup_codes SET left_at = left_at - interval '1 month'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(send(&d, "sms").await, Ok(()), "LAST MONTH'S CODES COUNT");
}

#[tokio::test]
async fn parallel_requests_for_one_address_get_no_more_codes_than_the_limit() {
    let Some(w) = world().await else { return };
    w.set(w.a.id, "identity.code_sends_per_hour", "3").await;
    let tasks: Vec<_> = (0..20)
        .map(|i| {
            let k = w.k.clone();
            let t = w.a.id;
            tokio::spawn(async move {
                let who = (ISS, if i % 2 == 0 { "sub-ada" } else { "sub-eve" });
                k.issue_signup_code(t, who, "email", "kid@example.test")
                    .await
                    .map(|_| ())
                    .map_err(code)
            })
        })
        .collect();
    let mut ok = 0;
    for t in tasks {
        match t.await.unwrap() {
            Ok(()) => ok += 1,
            Err(e) => assert_eq!(e, "identity.code_limit", "the others are refused"),
        }
    }
    let rows = w
        .one("SELECT count(*) FROM signup_codes WHERE address = 'kid@example.test'")
        .await;
    assert_eq!(
        (ok, rows),
        (3, 3),
        "parallel requests for one address store exactly code_sends_per_hour codes"
    );
}

/// A code reads the agency's own words, on the channel it wrote them for.
#[tokio::test]
async fn a_code_is_sent_in_the_agencys_own_words() {
    let Some(w) = world().await else { return };
    let own = r#"{ "message.identity.code": { "default": { "sms": { "en": "Northwind code: {code}" } } } }"#;
    w.set(w.a.id, "messaging.texts", own).await;
    w.set(w.a.id, "messaging.sender_name", "\"Northwind\"")
        .await;
    let cap = Arc::new(adapter_channels::CaptureChannels::new());
    let d = crate::Dispatcher::new(w.k.clone(), cap.clone()).unwrap();
    for (channel, address) in [("sms", "+33612345678"), ("email", "ada@example.test")] {
        d.send_signup_code(w.a.id, ADA, channel, address)
            .await
            .unwrap();
    }
    let sent = cap.captured(w.a.id);
    assert_eq!(
        sent[0].sender_name.as_deref(),
        Some("Northwind"),
        "a code comes from the agency's own name"
    );
    let code = sent[0].params["code"].as_str().unwrap();
    let texts: Vec<_> = sent.iter().map(|m| m.text.clone()).collect();
    assert_eq!(
        texts,
        [Some(format!("Northwind code: {code}")), None],
        "the agency's words of a code, on its channel only"
    );
}

/// A code is never printed: an issued code's `Debug` form names its address and hides the code.
#[test]
fn an_issued_codes_debug_hides_the_code() {
    let c = IssuedCode {
        id: Uuid::nil(),
        channel: "email".into(),
        address: "kid@example.test".into(),
        code: "482913".into(),
    };
    let shown = format!("{c:?}");
    assert!(shown.contains("kid@example.test"), "{shown}");
    assert!(
        !shown.contains("482913"),
        "an issued code's Debug never shows the code"
    );
}
