//! The tutoring pack's messages about a session nobody, or only one side, came to (`session_missed_*`), on a real
//! database: exactly who is told, and the agency's own help address in the text.
use kernel_api::messaging::Message;
use kernel_api::{ActorId, Cause, Record, RecordId, Records, RequestCtx, TenantId, Value};
use serde_json::json;
use uuid::Uuid;

use super::message_names::person;
use super::notify_recipients::{Agency, Session, W, world_on};

const HELP: &str = "help.link";

/// A session with its people as members, one guardian of the pupil, and the state it ends in.
async fn ends(w: &W, a: &Agency, state: &str) -> (Session, Uuid) {
    let s = w.session(a).await;
    let guardian = Uuid::new_v4();
    w.db.add_guardian(a.id, ActorId(guardian), a.here, &[s.beneficiary])
        .await;
    for (p, role) in [(s.provider, "tutor"), (s.beneficiary, "learner")] {
        w.db.bootstrap_member(a.id, ActorId(p), a.here, role, &[])
            .await;
    }
    settle(w, a.id, &s, state).await;
    (s, guardian)
}

async fn settle(w: &W, tenant: TenantId, s: &Session, state: &str) {
    let set = Record::from([
        ("status".to_string(), Value::Text(state.into())),
        ("version".to_string(), Value::Int(1)),
    ]);
    let timer = RequestCtx::system(tenant, Cause::Timer);
    w.k.update(&timer, "occurrences", RecordId(s.id), set)
        .await
        .unwrap();
}

async fn help(w: &W, a: &Agency, v: &str) {
    let ctx = RequestCtx::user(a.id, a.admin);
    w.k.set_tenant_setting(&ctx, HELP, json!(v)).await.unwrap();
}

/// The messages sent about a missed session, as an adapter gets them.
async fn missed(w: &W, a: &Agency) -> Vec<Message> {
    w.told(a).await;
    let mut got = w.captured(a).await;
    got.retain(|m| m.template.starts_with("message.occurrence.missed_"));
    got
}

#[tokio::test]
async fn each_kind_of_absence_tells_exactly_its_people() {
    let Some(w) = world_on(manifest::tutoring()).await else {
        return;
    };
    for state in ["beneficiary_absent", "provider_absent", "missed", "done"] {
        let (a, other) = (w.agency().await, w.agency().await);
        help(&w, &a, "https://help.example.test/a").await;
        help(&w, &other, "https://help.example.test/b").await;
        let (s, guardian) = ends(&w, &a, state).await;
        ends(&w, &other, "missed").await;
        let (template, mut want) = match state {
            "beneficiary_absent" => ("missed_beneficiary", vec![s.beneficiary, guardian]),
            "provider_absent" => ("missed_provider", vec![s.provider]),
            "missed" => ("missed_both", vec![s.beneficiary, guardian, s.provider]),
            _ => ("", vec![]),
        };
        want.sort();
        let got = missed(&w, &a).await;
        let mut told: Vec<Uuid> = got.iter().map(|m| m.to).collect();
        told.sort();
        assert_eq!(told, want, "who is told of {state}");
        for m in got {
            assert_eq!(m.template, format!("message.occurrence.{template}"));
            assert_eq!(
                m.params["help_link"], "https://help.example.test/a",
                "the help address of the reader's agency"
            );
        }
    }
    w.db.drop_db().await;
}

/// Staff or the tutor confirm or correct who was absent (`absent_*`): the same answer tells nobody again, another one
/// tells the people it concerns.
#[tokio::test]
async fn a_corrected_absence_is_told_and_a_confirmed_one_is_not() {
    let Some(w) = world_on(manifest::tutoring()).await else {
        return;
    };
    let a = w.agency().await;
    help(&w, &a, "https://help.example.test").await;
    let (s, guardian) = ends(&w, &a, "provider_absent").await;
    // Only a remote session has these commands.
    let remote = "UPDATE occurrences SET delivery_mode = 'remote' WHERE id =";
    w.db.exec(&format!("{remote} '{}'", s.id)).await;
    let first = missed(&w, &a).await;
    assert_eq!(first.iter().map(|m| m.to).collect::<Vec<_>>(), [s.provider]);

    let ctx = RequestCtx::user(a.id, a.admin);
    let answer = |command| {
        let why = Record::from([("reason".to_string(), Value::Text("illness".into()))]);
        let id = RecordId(s.id);
        w.k.command(&ctx, "occurrences", id, command, why, Record::new())
    };
    answer("absent_provider").await.unwrap();
    assert!(missed(&w, &a).await.is_empty(), "told twice of one absence");

    answer("absent_beneficiary").await.unwrap();
    let mut told: Vec<Uuid> = missed(&w, &a).await.iter().map(|m| m.to).collect();
    told.sort();
    let mut want = vec![s.beneficiary, guardian];
    want.sort();
    assert_eq!(told, want, "who is told of the correction");
    w.db.drop_db().await;
}

/// No help address: the message would say "Help:" and nothing, so it is not sent, and says why. The inbox shows the
/// address as it is now.
#[tokio::test]
async fn a_message_with_an_empty_setting_is_not_sent() {
    let Some(w) = world_on(manifest::tutoring()).await else {
        return;
    };
    let (a, b) = (w.agency().await, w.agency().await);
    ends(&w, &a, "provider_absent").await;
    assert!(missed(&w, &a).await.is_empty(), "sent with a gap");
    let rows = w.db.deliveries(a.id).await;
    let why =
        |r: &crate::testkit::OutboxEntry| r.reason.as_deref() == Some("messaging.setting_empty");
    assert_eq!(rows.iter().filter(|r| why(r)).count(), 1, "{rows:?}");

    help(&w, &b, "https://old.example.test").await;
    let (s, _) = ends(&w, &b, "provider_absent").await;
    assert_eq!(missed(&w, &b).await.len(), 1);
    help(&w, &b, "https://new.example.test").await;
    let ctx = RequestCtx::user(b.id, ActorId(s.provider));
    let page = w.k.inbox(&ctx, false).await.unwrap();
    assert_eq!(page.items.len(), 1, "{page:?}");
    assert_eq!(
        page.items[0].params["help_link"],
        "https://new.example.test"
    );
    let kept = "SELECT count(*) FROM deliveries d WHERE d::text LIKE '%example.test%'";
    assert_eq!(
        w.db.scalar(kept).await,
        0,
        "the address is kept in the outbox"
    );
    w.db.drop_db().await;
}

/// A new pair is told to the pupil, their guardians and the tutor, each reading both names, and to nobody else. A pair
/// that began long ago, as when an agency loads the pairs it has, tells nobody.
#[tokio::test]
async fn a_new_pair_learns_who_it_is() {
    let Some(w) = world_on(manifest::tutoring()).await else {
        return;
    };
    let a = w.agency().await;
    help(&w, &a, "https://help.example.test").await;
    let (s, guardian) = ends(&w, &a, "done").await;
    ends(&w, &a, "done").await;
    person(&w, &a, (s.beneficiary, "learner"), ("Kit", "Bee"), "en").await;
    person(&w, &a, (s.provider, "tutor"), ("Tam", "Oak"), "en").await;
    let ctx = RequestCtx::user(a.id, a.admin);
    let kind = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO service_types (tenant_id, id, name, status) VALUES ('{}', '{kind}', 'Tutoring', 'active')",
        a.id.0
    ))
    .await;
    let mut want = vec![s.beneficiary, s.provider, guardian];
    want.sort();
    for (starts_on, told) in [
        ("2023-09-01", vec![]),
        ("2026-11-26", want.clone()),
        ("2026-12-07", want),
    ] {
        let pair = Record::from([
            ("site_id".to_string(), Value::Uuid(a.here)),
            ("title".to_string(), Value::Text("Pair".into())),
            ("service_type_id".to_string(), Value::Uuid(kind)),
            ("provider_id".to_string(), Value::Uuid(s.provider)),
            ("beneficiary_id".to_string(), Value::Uuid(s.beneficiary)),
            (
                "starts_on".to_string(),
                Value::Date(starts_on.parse().unwrap()),
            ),
        ]);
        w.k.create(&ctx, "engagements", pair).await.unwrap();
        w.told(&a).await;
        let mut got: Vec<Message> = (w.captured(&a).await.into_iter())
            .filter(|m| m.template == "message.pair.matched" && m.params["starts_on"] == starts_on)
            .collect();
        got.sort_by_key(|m| m.to);
        let to: Vec<Uuid> = got.iter().map(|m| m.to).collect();
        assert_eq!(to, told, "who hears of a new pair from {starts_on}");
        for m in got {
            let names = (&m.params["pupil_name"], &m.params["tutor_name"]);
            assert_eq!(
                names,
                (&json!("Kit Bee"), &json!("Tam Oak")),
                "names read by {}",
                m.to
            );
        }
    }
    w.db.drop_db().await;
}
