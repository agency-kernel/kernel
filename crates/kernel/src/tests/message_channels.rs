//! How an agency sends (`messaging.sender_name`, `messaging.channels`) on a real database: each agency its own name
//! and channel, and never one message twice because the channel changed.
use kernel_api::messaging::{DeliveryIntent, Message, Targets};
use kernel_api::{ActorId, Cause, PortError, RecordId, Records, RequestCtx, Write};
use serde_json::{Value as J, json};

use super::notify_recipients::{Agency, Session, W, world};

const T: &str = "message.report.write_now";
const PHONE: &str = "+15550100";

pub(super) async fn set(w: &W, a: &Agency, key: &str, v: J) -> Result<(), PortError> {
    let ctx = RequestCtx::user(a.id, a.admin);
    w.k.set_tenant_setting(&ctx, key, v).await
}

/// A session whose tutor may see it and has a phone.
async fn session(w: &W, a: &Agency) -> Session {
    let s = w.session(a).await;
    w.db.bootstrap_member(a.id, ActorId(s.provider), a.here, "tutor", &[])
        .await;
    w.phone(a, s.provider, PHONE, false).await;
    s
}

/// The one message the tutor of a new session gets.
async fn told(w: &W, a: &Agency) -> Message {
    session(w, a).await;
    w.told(a).await;
    let mut sent = w.captured(a).await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    sent.remove(0)
}

#[tokio::test]
async fn each_agency_sends_on_its_own_channel_under_its_own_name() {
    let Some(w) = world("[{ field: provider_id }]").await else {
        return;
    };
    let (own, standard) = (w.agency().await, w.agency().await);
    let to_sms = json!({ T: { "in_app": "sms" } });
    set(&w, &own, "messaging.channels", to_sms).await.unwrap();
    set(
        &w,
        &own,
        "messaging.sender_name",
        json!("Northwind Tutoring"),
    )
    .await
    .unwrap();
    let m = told(&w, &own).await;
    assert_eq!(
        (m.channel.as_str(), m.address.as_deref()),
        ("sms", Some(PHONE)),
        "the agency's own channel"
    );
    assert_eq!(m.sender_name.as_deref(), Some("Northwind Tutoring"));
    let m = told(&w, &standard).await;
    assert_eq!((m.channel.as_str(), m.sender_name), ("in_app", None));

    for name in [
        "A\r\nBcc: x@example.test",
        "A\u{202E}B",
        "A\u{AD}B",
        "A\u{180E}B",
        "A\u{2060}B",
        "A\u{2061}B",
        "A\u{2062}B",
        "A\u{2063}B",
        "A\u{2064}B",
        "A\u{2065}B",
        "A\u{FEFF}B",
        " A",
        &"x".repeat(61),
    ] {
        let r = set(&w, &own, "messaging.sender_name", json!(name)).await;
        let code = r.err().map(|e| e.reason().code);
        assert_eq!(
            code.as_deref(),
            Some("config.bad_value"),
            "a sender name that is not one plain line: {name:?}"
        );
    }
    for v in [
        json!({ T: { "in_app": "pigeon" } }),
        json!({ T: { "pigeon": "sms" } }),
        json!({ "message.nope": { "in_app": "sms" } }),
    ] {
        let r = set(&w, &own, "messaging.channels", v.clone()).await;
        let code = r.err().map(|e| e.reason().code);
        assert_eq!(
            code.as_deref(),
            Some("messaging.channel_unknown"),
            "a channel nobody declared: {v}"
        );
    }
    w.db.drop_db().await;
}

#[tokio::test]
async fn a_change_of_channel_never_sends_twice() {
    let Some(w) = world("[{ field: provider_id }]").await else {
        return;
    };
    let a = w.agency().await;
    let s = session(&w, &a).await;
    let k = w.k.clone();
    let again = || {
        let intent = DeliveryIntent {
            flow: "automation.told".into(),
            step: "v1.tell".into(),
            recipient: s.provider,
            record: RecordId(s.id),
            occurrence: "once".into(),
            params: json!({ "title": "Maths" }),
            targets: Targets::default(),
        };
        let ctx = RequestCtx::system(a.id, Cause::Flow);
        let writes = vec![Write::Deliver(Box::new(intent))];
        let k = k.clone();
        async move { k.batch(&ctx, writes).await.unwrap() }
    };
    again().await;
    set(
        &w,
        &a,
        "messaging.channels",
        json!({ T: { "in_app": "sms" } }),
    )
    .await
    .unwrap();
    again().await;
    let rows = w.db.deliveries(a.id).await;
    let channels: Vec<_> = rows.iter().map(|r| r.channel.as_str()).collect();
    assert_eq!(channels, ["in_app"], "queued again on the new channel");
    w.db.drop_db().await;
}
