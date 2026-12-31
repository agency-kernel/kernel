//! How an agency sends (`messaging.sender_name`, `messaging.channels`) on a real database: each agency its own name
//! and channel, and never one message twice because the channel changed.
use kernel_api::messaging::{DeliveryIntent, Message, Targets};
use kernel_api::{ActorId, Cause, PortError, RecordId, Records, RequestCtx, Write};
use serde_json::{Value as J, json};

use super::notify_recipients::{Agency, Session, W, pack_with, telling_on, world, world_on};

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

/// On which channels a new session of `a` was told, in order.
async fn on(w: &W, a: &Agency) -> Vec<String> {
    session(w, a).await;
    w.told(a).await;
    let mut on: Vec<_> = (w.captured(a).await.into_iter().map(|m| m.channel)).collect();
    on.sort();
    on
}

/// An agency sends a message on a list of channels, one message on each, and another agency is not affected. A list
/// replayed after it grew sends nothing more.
#[tokio::test]
async fn an_agency_sends_a_message_on_several_channels() {
    let Some(w) = world("[{ field: provider_id }]").await else {
        return;
    };
    let (own, standard) = (w.agency().await, w.agency().await);
    let both = json!({ T: { "in_app": ["in_app", "sms"] } });
    set(&w, &own, "messaging.channels", both.clone())
        .await
        .unwrap();
    assert_eq!(on(&w, &own).await, ["in_app", "sms"], "EACH of the list");
    assert_eq!(on(&w, &standard).await, ["in_app"], "another agency's");

    let s = session(&w, &standard).await;
    let ctx = RequestCtx::system(standard.id, Cause::Flow);
    let deliver = async |occurrence: &str| {
        let intent = DeliveryIntent {
            flow: "automation.told".into(),
            step: "v1.tell".into(),
            recipient: s.provider,
            record: RecordId(s.id),
            occurrence: occurrence.into(),
            params: json!({ "title": "Maths" }),
            targets: Targets::default(),
        };
        let writes = vec![Write::Deliver(Box::new(intent))];
        let r = w.k.batch(&ctx, writes).await.unwrap();
        r[0]["duplicate"] == kernel_api::Value::Bool(true)
    };
    let count = async || {
        let rows = w.db.deliveries(standard.id).await;
        rows.iter().filter(|r| r.recipient == s.provider).count()
    };
    assert!(!deliver("before").await);
    set(&w, &standard, "messaging.channels", both)
        .await
        .unwrap();
    for (when, again, rows, what) in [
        ("before", true, 1, "told before the list GREW"),
        ("after", false, 3, "told on both"),
        ("after", true, 3, "told on both, again"),
    ] {
        assert_eq!(
            (deliver(when).await, count().await),
            (again, rows),
            "{what}"
        );
    }
    w.db.drop_db().await;
}

/// A step the pack sends on two channels: an agency changes each apart, but cannot leave the message on none.
#[tokio::test]
async fn the_packs_own_channels_are_changed_one_by_one() {
    let pack = telling_on(
        "[{ field: provider_id }]",
        "in_app",
        "          also: [sms]\n",
    );
    let Some(w) = world_on(pack).await else {
        return;
    };
    for (value, want) in [
        (json!({}), vec!["in_app", "sms"]),
        (json!({ T: { "sms": [] } }), vec!["in_app"]),
        (json!({ T: { "in_app": "sms" } }), vec!["sms"]),
        (json!({ T: { "sms": "in_app" } }), vec!["in_app"]),
    ] {
        let a = w.agency().await;
        set(&w, &a, "messaging.channels", value.clone())
            .await
            .unwrap();
        assert_eq!(on(&w, &a).await, want, "the pack's two CHANNELS: {value}");
    }
    let a = w.agency().await;
    for (value, code) in [
        // The pack's nudge about a report goes in the app only: it would go nowhere.
        (json!({ T: { "in_app": [] } }), "messaging.no_channel"),
        (
            json!({ T: { "in_app": [], "sms": [] } }),
            "messaging.no_channel",
        ),
        (
            json!({ T: { "in_app": ["sms", "pigeon"] } }),
            "messaging.channel_unknown",
        ),
        (
            json!({ T: { "in_app": ["sms", "sms"] } }),
            "config.bad_value",
        ),
        (json!({ T: { "in_app": [1] } }), "config.bad_value"),
        (json!({ T: ["sms"] }), "config.bad_value"),
    ] {
        let r = set(&w, &a, "messaging.channels", value.clone()).await;
        let got = r.err().map(|e| e.reason().code);
        assert_eq!(
            got.as_deref(),
            Some(code),
            "a value that says NOTHING CLEAR: {value}"
        );
    }
    w.db.drop_db().await;
}

/// A stored value that leaves a step on no channel, as when the pack changes after the agency chose: the message goes
/// out on the pack's channels.
#[tokio::test]
async fn a_choice_the_pack_outgrew_silences_nothing() {
    let Some(w) = world("[{ field: provider_id }]").await else {
        return;
    };
    let steps = &w.k.config.as_ref().unwrap().messaging.steps;
    let step = steps.values().find(|s| s.template == T).unwrap();
    let stored = crate::messaging::channels::moved_in(json!({ T: { "in_app": [] } }));
    let on: Vec<_> = step.channels_in(&stored).into_iter().collect();
    assert_eq!(on, ["in_app"], "a stored value SILENCES the message");
    w.db.drop_db().await;
}

/// A trial run names every channel its message would go out on.
#[tokio::test]
async fn a_trial_run_names_each_channel() {
    let more = "          also: [sms]\n";
    let Some(w) = world_on(telling_on("[{ field: provider_id }]", "in_app", more)).await else {
        return;
    };
    let a = w.agency().await;
    set(&w, &a, "automations.shadow", json!(["told"]))
        .await
        .unwrap();
    session(&w, &a).await;
    assert!(w.told(&a).await.is_empty(), "a trial run sends nothing");
    let lines = "SELECT count(*) FROM trail WHERE action LIKE '%told@v1.shadow' \
         AND inputs->'would'->0->'channel' = '[\"in_app\", \"sms\"]'::jsonb";
    assert_eq!(w.db.scalar(lines).await, 1, "a trial run names ONE CHANNEL");
    w.db.drop_db().await;
}

/// A channel the pack only offers: nothing goes out on it until an agency asks, and it may stop asking.
#[tokio::test]
async fn an_offered_channel_waits_for_the_agency() {
    let more = "          also: [sms]\n          offered: [sms]\n";
    let pack = telling_on("[{ field: provider_id }]", "in_app", more);
    let Some(w) = world_on(pack).await else {
        return;
    };
    let a = w.agency().await;
    for (value, want) in [
        (json!({}), vec!["in_app"]),
        (json!({ T: { "sms": "sms" } }), vec!["in_app", "sms"]),
        (json!({ T: { "sms": "in_app" } }), vec!["in_app"]),
        (json!({ T: { "sms": [] } }), vec!["in_app"]),
    ] {
        set(&w, &a, "messaging.channels", value.clone())
            .await
            .unwrap();
        let before = w.captured(&a).await.len();
        session(&w, &a).await;
        w.told(&a).await;
        let new = w.captured(&a).await.split_off(before);
        let mut on: Vec<_> = new.into_iter().map(|m| m.channel).collect();
        on.sort();
        assert_eq!(on, want, "a channel only OFFERED: {value}");
    }
    // Its other channel is only offered: nothing would go out.
    let none = json!({ T: { "in_app": [] } });
    let r = set(&w, &a, "messaging.channels", none).await;
    assert_eq!(r.unwrap_err().reason().code, "messaging.no_channel");

    // A copy: every channel of it is offered, so saying nothing is no silence to refuse.
    let copy = telling_on(
        "[{ field: provider_id }]",
        "sms",
        "          offered: [sms]\n",
    );
    let w2 = W {
        k: super::notify_recipients::kernel(&w.db, copy),
        db: w.db,
    };
    let b = w2.agency().await;
    assert!(on(&w2, &b).await.is_empty(), "a copy NOBODY ASKED FOR");
    let lines = &format!(
        "SELECT count(*) FROM trail WHERE tenant_id = '{}' AND action LIKE 'automation.told@v%'",
        b.id.0
    );
    let before = w2.db.scalar(lines).await;
    assert_eq!(before, 0, "the HISTORY tells of a copy nobody asked for");
    let asked = json!({ T: { "sms": ["sms"] } });
    set(&w2, &b, "messaging.channels", asked).await.unwrap();
    assert_eq!(on(&w2, &b).await, ["sms"], "the copy ASKED FOR");
    assert!(w2.db.scalar(lines).await > 0, "and the history tells of it");
    let r = set(&w2, &b, "messaging.channels", json!({ T: { "sms": [] } })).await;
    r.unwrap();
    assert!(on(&w2, &b).await.is_empty());
    w2.db.drop_db().await;
}

/// A copy nobody asked for stops nothing else of its rule: the message the pack sends beside it goes out, and a command
/// is run.
#[tokio::test]
async fn a_copy_nobody_asked_for_stops_nothing_else_of_its_rule() {
    let rule = |id: &str, run_as: &str, first: &str| {
        format!(
            "  - id: {id}\n    version: 1\n    label: automation.report_nudge\n    run_as: {run_as}\n    \
             trigger: {{ record_created: {{ entity: occurrence }} }}\n    actions:\n{first}{}",
            notify("copy", "sms", "          offered: [sms]\n")
        )
    };
    let message = notify("tell", "in_app", "");
    let command =
        "      - command: { name: cancel, inputs: { reason: beneficiary_unavailable } }\n";
    let both = format!(
        "automations:\n{}{}",
        rule("beside_a_message", "reminders", &message),
        rule("beside_a_command", "planning", command)
    );
    let pack = pack_with(&[("packs/tutoring/automations.yaml", "automations:\n", &both)]);
    let Some(w) = world_on(pack).await else {
        return;
    };
    let a = w.agency().await;
    let s = session(&w, &a).await;
    w.told(&a).await;
    let sent = "SELECT count(*) FROM deliveries WHERE flow LIKE '%beside_a_%'";
    assert_eq!(
        w.db.scalar(sent).await,
        1,
        "the MESSAGE beside a copy is not sent"
    );
    let done = format!(
        "SELECT count(*) FROM occurrences WHERE id = '{}' AND status = 'cancelled'",
        s.id
    );
    assert_eq!(
        w.db.scalar(&done).await,
        1,
        "the COMMAND beside a copy is not run"
    );
    w.db.drop_db().await;
}

fn notify(id: &str, channel: &str, more: &str) -> String {
    format!(
        "      - notify:\n          id: {id}\n          recipients: [{{ field: provider_id }}]\n          \
         channel: {channel}\n{more}          template: {T}\n          purpose: session_updates\n          \
         payload: {{ title: title }}\n"
    )
}
