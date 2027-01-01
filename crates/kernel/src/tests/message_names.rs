//! People's names in messages (`names` of a step, docs/messaging.md), on a real database: what the reader's own screen
//! shows of the record, read when the message is sent and when the inbox shows it, never stored.
use kernel_api::{ActorId, RecordId, RequestCtx, Value};
use manifest::Manifest;
use serde_json::{Value as J, json};
use uuid::Uuid;

use super::notify_recipients::{Agency, Session, W, pack_with, world_on};

/// A new session tells the pupil in the app and their guardian by sms, naming the pupil and the tutor. With
/// `tutor_shown` the session names its tutor to them, as the pack ships; without, only to who may view the tutor.
fn naming(tutor_shown: bool) -> &'static Manifest {
    let step = |id: &str, to: &str, channel: &str| {
        format!(
            "      - notify:
          id: {id}
          recipients: [{to}]
          channel: {channel}
          template: message.test.pairing
          purpose: session_updates
          payload: {{ title: title }}
          names: {{ pupil_name: beneficiary_label, tutor_name: provider_label }}
"
        )
    };
    let auto = format!(
        "automations:
  - id: told
    version: 1
    label: automation.report_nudge
    run_as: reminders
    trigger: {{ record_created: {{ entity: occurrence }} }}
    actions:
{}{}",
        step("pupil", "{ field: beneficiary_id }", "in_app"),
        step("family", "{ guardians_of: beneficiary_id }", "sms"),
    );
    let template = "templates:
  - key: message.test.pairing
    variables: { title: text, pupil_name: text, tutor_name: text }
    variants:
      - { id: default, text: message.test.pairing }
";
    let text = "message.report.write_now:";
    let words =
        format!("message.test.pairing: \"{{title}} {{pupil_name}} {{tutor_name}}\"\n{text}");
    let label = "{ field: beneficiary_id, role: learner }, { guardians_of: beneficiary_id, role: parent }, ";
    let own_view = "";
    pack_with(&[
        ("packs/tutoring/automations.yaml", "automations:\n", &auto),
        ("packs/tutoring/messaging.yaml", "templates:\n", template),
        ("packs/tutoring/i18n/en.yaml", text, &words),
        ("packs/tutoring/i18n/fr.yaml", text, &words),
        (
            "packs/tutoring/blueprints/occurrence.yaml",
            label,
            if tutor_shown { label } else { own_view },
        ),
    ])
}

pub(super) async fn person(
    w: &W,
    a: &Agency,
    who: (Uuid, &str),
    (first, last): (&str, &str),
    locale: &str,
) {
    let (actor, kind) = who;
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, locale) \
         VALUES ('{}', '{}', '{}', '{first}', '{last}', '{kind}', '{actor}', '{locale}')",
        a.id.0,
        Uuid::new_v4(),
        a.here
    ))
    .await;
}

/// A session of Kit Bee with Noor Ash, whose guardian Lou reads French.
async fn told(w: &W, a: &Agency) -> (Session, Uuid) {
    let s = w.session(a).await;
    let guardian = Uuid::new_v4();
    w.db.add_guardian(a.id, ActorId(guardian), a.here, &[s.beneficiary])
        .await;
    w.phone(a, guardian, "+15550140", false).await;
    w.db.bootstrap_member(a.id, ActorId(s.beneficiary), a.here, "learner", &[])
        .await;
    person(w, a, (s.beneficiary, "learner"), ("Kit", "Bee"), "en").await;
    person(w, a, (s.provider, "tutor"), ("Noor", "Ash"), "en").await;
    person(w, a, (guardian, "guardian"), ("Lou", "Bee"), "fr").await;
    w.told(a).await;
    (s, guardian)
}

fn names(params: &J) -> [&str; 2] {
    ["pupil_name", "tutor_name"].map(|v| params[v].as_str().expect("a name"))
}

/// The rows of the outbox that hold `name` anywhere.
async fn stored(w: &W, name: &str) -> i64 {
    let sql = format!("SELECT count(*) FROM deliveries d WHERE d::text ILIKE '%{name}%'");
    w.db.scalar(&sql).await
}

/// The agency's own words in the app are those of the reader's language, and may show a name.
#[tokio::test]
async fn an_inbox_shows_own_words_with_names_in_the_readers_language() {
    let Some(w) = world_on(naming(true)).await else {
        return;
    };
    let a = w.agency().await;
    let (s, _) = told(&w, &a).await;
    let words = json!({ "message.test.pairing": { "default": { "in_app": {
        "en": "{title} with {tutor_name}", "fr": "{title} avec {tutor_name}" } } } });
    let admin = RequestCtx::user(a.id, a.admin);
    w.k.set_tenant_setting(&admin, "messaging.texts", words)
        .await
        .unwrap();
    w.captured(&a).await;
    let ctx = RequestCtx::user(a.id, ActorId(s.beneficiary));
    for (locale, own) in [("en", "Maths with Noor Ash"), ("fr", "Maths avec Noor Ash")] {
        w.db.exec(&format!(
            "UPDATE individuals SET locale = '{locale}' WHERE actor_id = '{}'",
            s.beneficiary
        ))
        .await;
        let page = w.k.inbox(&ctx, false).await.unwrap();
        assert_eq!(page.items.len(), 1, "{page:?}");
        let listed = page.items[0].text.as_deref();
        assert!(listed.is_some(), "own words that show a name are lost");
        assert_eq!(listed, Some(own), "own words in another language");
        let marked = w.k.mark_inbox(&ctx, page.items[0].id, true).await.unwrap();
        assert_eq!(marked.text.as_deref(), Some(own), "the mark's own words");
    }
    w.db.drop_db().await;
}

/// Seeing the session is not enough: a name shows where the session's own screen shows it to that reader, because they
/// may view the person (themselves, their child) or because the label is shown to the people the session names. Else the pack's word, in the
/// reader's language.
#[tokio::test]
async fn a_message_names_only_whom_its_readers_screen_names() {
    for tutor_shown in [false, true] {
        let Some(w) = world_on(naming(tutor_shown)).await else {
            return;
        };
        let a = w.agency().await;
        let (s, guardian) = told(&w, &a).await;
        let got = w.captured(&a).await;
        let to = |who: Uuid| &got.iter().find(|m| m.to == who).expect("told").params;
        let (tutor, tuteur) = match tutor_shown {
            true => ("Noor Ash", "Noor Ash"),
            false => ("someone", "quelqu'un"),
        };
        assert_eq!(
            names(to(s.beneficiary)),
            ["Kit Bee", tutor],
            "the pupil's message, tutor shown: {tutor_shown}"
        );
        assert_eq!(
            names(to(guardian)),
            ["Kit Bee", tuteur],
            "the guardian's message, tutor shown: {tutor_shown}"
        );
        // The inbox and the screen agree with the message.
        let ctx = RequestCtx::user(a.id, ActorId(s.beneficiary));
        let page = w.k.inbox(&ctx, false).await.unwrap();
        assert_eq!(page.items.len(), 1, "{page:?}");
        assert_eq!(names(&page.items[0].params), ["Kit Bee", tutor]);
        let screen = w.k.read_detail(&ctx, "occurrences", RecordId(s.id), false);
        let shown = match &screen.await.unwrap()["provider_label"] {
            Value::Text(t) => t.clone(),
            _ => "someone".into(),
        };
        assert_eq!(shown, tutor, "the message and the screen differ");
        // The tutor's screen names their pupil (the pack's own label).
        w.db.bootstrap_member(a.id, ActorId(s.provider), a.here, "tutor", &[])
            .await;
        let ctx = RequestCtx::user(a.id, ActorId(s.provider));
        let screen = w.k.read_detail(&ctx, "occurrences", RecordId(s.id), false);
        let label = screen.await.unwrap()["beneficiary_label"].clone();
        assert_eq!(
            label,
            Value::Text("Kit Bee".into()),
            "the pupil's name on the tutor's screen"
        );
        w.db.drop_db().await;
    }
}

#[tokio::test]
async fn names_are_read_when_sent_and_never_stored() {
    let Some(w) = world_on(naming(true)).await else {
        return;
    };
    let (a, other) = (w.agency().await, w.agency().await);
    let (s, guardian) = told(&w, &a).await;
    // The same people under other names in another agency.
    for who in [(s.beneficiary, "learner"), (s.provider, "tutor")] {
        person(&w, &other, who, ("Wrong", "Agency"), "en").await;
    }
    let rename = |who: Uuid, to: &str| {
        format!(
            "UPDATE individuals SET first_name = '{to}' WHERE tenant_id = '{}' AND actor_id = '{who}'",
            a.id.0
        )
    };
    w.db.exec(&rename(s.provider, "Maxine")).await;
    let got = w.captured(&a).await;
    let family = got.iter().find(|m| m.to == guardian).expect("told");
    assert_eq!(
        family.params,
        json!({ "title": "Maths", "pupil_name": "Kit Bee", "tutor_name": "Maxine Ash" }),
        "the names as they are when the message is sent"
    );
    for name in ["Kit", "Maxine", "Noor"] {
        assert_eq!(stored(&w, name).await, 0, "{name} is kept in the outbox");
    }

    // The pupil's inbox reads the names again: renamed since, then erased.
    let ctx = RequestCtx::user(a.id, ActorId(s.beneficiary));
    w.db.exec(&rename(s.beneficiary, "Robin")).await;
    let page = w.k.inbox(&ctx, false).await.unwrap();
    let i = &page.items[0];
    let now = ["Robin Bee", "Maxine Ash"];
    assert_eq!(names(&i.params), now, "the inbox shows an old name");
    let marked = w.k.mark_inbox(&ctx, i.id, true).await.unwrap();
    assert_eq!(names(&marked.params), now, "the mark loses a name");
    w.db.exec("DELETE FROM individuals").await;
    let page = w.k.inbox(&ctx, false).await.unwrap();
    assert_eq!(names(&page.items[0].params), ["someone", "someone"]);
    w.db.drop_db().await;
}

/// A reader whose access is closed (their own record suspended, k-access-end) reads no name, like one with no
/// membership: the pack's word, never an error that sends the message back for another try.
#[tokio::test]
async fn a_reader_whose_access_is_closed_reads_no_name() {
    let Some(w) = world_on(naming(false)).await else {
        return;
    };
    let a = w.agency().await;
    let (s, guardian) = told(&w, &a).await;
    w.db.exec(&format!(
        "UPDATE individuals SET status = 'suspended' WHERE tenant_id = '{}' AND actor_id = '{guardian}'",
        a.id.0
    ))
    .await;
    let names = std::collections::BTreeMap::from([(
        "pupil_name".to_string(),
        "beneficiary_label".to_string(),
    )]);
    let mut params = json!({});
    let r =
        w.k.put_names_for(
            (a.id, guardian),
            ("occurrences", s.id),
            &names,
            Some("fr"),
            &mut params,
        )
        .await
        .map_err(|e| format!("{e:?}"));
    assert_eq!(
        (r, params["pupil_name"].as_str()),
        (Ok(()), Some("quelqu'un")),
        "a reader whose access is closed reads the pack's word"
    );
    w.db.drop_db().await;
}

/// `session_planned`: the pupil, each guardian of theirs and the tutor, once each, whatever else was planned; nobody
/// for a session of a series, one that is over, a meeting, nor one of another agency. In the app: the emails beside it are
/// message files (server `session_messages`).
#[tokio::test]
async fn a_planned_session_tells_the_pupil_the_family_and_the_tutor() {
    let shipped = super::commands::pack_of(super::commands::without_message_files(), &[]);
    let Some(w) = world_on(shipped).await else {
        return;
    };
    let (a, other) = (w.agency().await, w.agency().await);
    let s = w.session(&a).await;
    let guardians = [Uuid::new_v4(), Uuid::new_v4()];
    for g in guardians {
        w.db.add_guardian(a.id, ActorId(g), a.here, &[s.beneficiary])
            .await;
    }
    w.db.bootstrap_member(a.id, ActorId(s.provider), a.here, "tutor", &[])
        .await;
    // Someone else's guardian, at the same site.
    w.db.add_guardian(a.id, ActorId(Uuid::new_v4()), a.here, &[Uuid::new_v4()])
        .await;
    let elsewhere = w.session(&other).await;
    let mut want = vec![s.beneficiary, s.provider, guardians[0], guardians[1]];
    want.sort();
    assert_eq!(w.told(&a).await, want, "who hears of a planned session");
    assert_eq!(w.told(&a).await, want, "told again");
    // The family reads who comes, the tutor whom they teach.
    person(&w, &a, (s.beneficiary, "learner"), ("Kit", "Bee"), "en").await;
    person(&w, &a, (s.provider, "tutor"), ("Noor", "Ash"), "en").await;
    w.captured(&a).await;
    for (who, whom, at, name) in [
        (guardians[0], "the tutor", 1, "Noor Ash"),
        (s.provider, "the pupil", 0, "Kit Bee"),
    ] {
        let ctx = RequestCtx::user(a.id, ActorId(who));
        let page = w.k.inbox(&ctx, false).await.unwrap();
        assert_eq!(
            names(&page.items[0].params)[at],
            name,
            "{whom} is not named"
        );
    }
    let mut want = vec![elsewhere.beneficiary, elsewhere.provider];
    want.sort();
    assert_eq!(w.told(&other).await, want, "another agency's session");

    // What stays silent.
    let quiet = w.agency().await;
    for (set, what) in [
        (
            format!("series_id = '{}'", Uuid::new_v4()),
            "one of a series",
        ),
        (
            "starts_at = '2026-11-01T10:00Z', ends_at = '2026-11-01T11:00Z'".into(),
            "one that is over",
        ),
        ("kind = 'meeting'".to_string(), "a meeting"),
    ] {
        let one = w.session(&quiet).await;
        w.db.exec(&format!(
            "UPDATE occurrences SET {set} WHERE id = '{}'",
            one.id
        ))
        .await;
        let told = w.told(&quiet).await;
        assert_eq!(told, Vec::<Uuid>::new(), "{what} was announced");
    }
    w.db.drop_db().await;
}
