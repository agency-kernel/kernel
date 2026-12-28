//! The tutoring pack's messages about a series, a pair and a session nobody, or only one side, came to (`session_missed_*`), on a real
//! database: exactly who is told, and the agency's own help address in the text.
use std::sync::Arc;

use kernel_api::messaging::Message;
use kernel_api::{ActorId, Cause, Record, RecordId, Records, RequestCtx, TenantId, Value};
use serde_json::json;
use uuid::Uuid;

use super::message_names::person;
use super::notify_recipients::{Agency, Session, W, world_on};
use crate::access::Residual;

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
    // The matching module judges every new pair (its own tests, at the server); not what this test is about.
    let unregistered = w.k.check_write_checks().map_err(|e| e.to_string());
    assert!(
        unregistered
            .as_ref()
            .is_err_and(|e| e.contains("module matching")),
        "a module's write check nobody registered passes the start check: {unregistered:?}"
    );
    w.k.register_write_check(Arc::new(PairsPass));
    assert!(
        w.k.check_write_checks().is_ok(),
        "the start check with the check registered"
    );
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

/// A weekly series for the people of `s` from `starts_at` on, made through the kernel; `split_from` for the new half
/// of an edit.
pub(super) async fn series(
    w: &W,
    a: &Agency,
    s: &Session,
    starts_at: &str,
    split_from: Option<Uuid>,
) -> Uuid {
    let ctx = RequestCtx::user(a.id, a.admin);
    let text = |v: &str| Value::Text(v.into());
    let day = |v: &str| Value::Date(v.parse().unwrap());
    let at = |v: &str| Value::Time(v.parse().unwrap());
    let make = async |table: &str, fields: Vec<(&str, Value)>| {
        let fields: Record = (fields.into_iter())
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        match w.k.create(&ctx, table, fields).await.unwrap()["id"] {
            Value::Uuid(id) => id,
            ref other => panic!("{other:?}"),
        }
    };
    let name = Uuid::new_v4().to_string();
    let year = vec![
        ("org_unit_id", Value::Uuid(a.here)),
        ("kind", text("school_year")),
        ("name", text(&name)),
        ("starts_on", day("2026-09-01")),
        ("ends_on", day("2027-06-30")),
        ("time_zone", text("Europe/Paris")),
    ];
    let period = make("periods", year).await;
    let mut fields = vec![
        ("site_id", Value::Uuid(a.here)),
        ("provider_id", Value::Uuid(s.provider)),
        ("beneficiary_id", Value::Uuid(s.beneficiary)),
        ("period_id", Value::Uuid(period)),
        ("title", text("Maths")),
        ("starts_at", at(starts_at)),
        ("time_zone", text("Europe/Paris")),
        ("rrule", text("FREQ=WEEKLY")),
        ("duration_minutes", Value::Int(60)),
        ("horizon_end", at("2027-06-30T00:00:00Z")),
    ];
    fields.extend(split_from.map(|id| ("split_from", Value::Uuid(id))));
    make("series", fields).await
}

/// A new series is announced once, with both names; the new half of a split is an edit, and one that began long ago, is
/// over or was ended is not news. A pupil and a family see their own series only, and the reminders only see them.
#[tokio::test]
async fn a_series_is_announced_once_and_a_split_is_not() {
    let Some(w) = world_on(manifest::tutoring()).await else {
        return;
    };
    let a = w.agency().await;
    let (s, guardian) = ends(&w, &a, "done").await;
    let (stranger, _) = ends(&w, &a, "done").await;
    person(&w, &a, (s.beneficiary, "learner"), ("Kit", "Bee"), "en").await;
    person(&w, &a, (s.provider, "tutor"), ("Tam", "Oak"), "en").await;
    let next = "2026-12-08T15:00:00Z";
    for (what, starts_at, then) in [
        ("that began long ago", "2026-10-06T15:00:00Z", ""),
        (
            "already over",
            "2026-11-28T15:00:00Z",
            "horizon_end = '2026-11-30T00:00Z'",
        ),
        ("ended since", next, "status = 'ended'"),
        ("of meetings", next, "kind = 'meeting'"),
    ] {
        let id = series(&w, &a, &s, starts_at, None).await;
        if !then.is_empty() {
            w.db.exec(&format!("UPDATE series SET {then} WHERE id = '{id}'"))
                .await;
        }
        w.told(&a).await;
        let got = w.captured(&a).await;
        let told = got.iter().any(|m| m.template == "message.series.planned");
        assert!(!told, "a series {what} is announced");
    }
    let first = series(&w, &a, &s, next, None).await;
    series(&w, &a, &s, next, Some(first)).await;
    w.told(&a).await;
    let got: Vec<Message> = (w.captured(&a).await.into_iter())
        .filter(|m| m.template == "message.series.planned")
        .collect();
    let mut told: Vec<Uuid> = got.iter().map(|m| m.to).collect();
    told.sort();
    let mut want = vec![s.beneficiary, s.provider, guardian];
    want.sort();
    assert_eq!(told, want, "who hears of a series and its split");
    for m in got {
        let names = (&m.params["pupil_name"], &m.params["tutor_name"]);
        assert_eq!(
            names,
            (&json!("Kit Bee"), &json!("Tam Oak")),
            "names read by {}",
            m.to
        );
    }
    for (who, sees) in [(s.beneficiary, true), (stranger.beneficiary, false)] {
        let ok =
            w.k.may_view(a.id, who, "series", first, false)
                .await
                .unwrap();
        assert_eq!(ok, sees, "a pupil's view of a series");
    }
    let ctx = crate::automations::principal_ctx(a.id, "reminders");
    let open = w.k.open(&ctx, false).await.unwrap();
    let t = w.k.exposed("series").unwrap();
    for (action, may) in [("view", true), ("create", false), ("edit", false)] {
        let got = w.k.residual(&open, &ctx, t, action).unwrap();
        assert_eq!(
            got != Residual::Never,
            may,
            "the reminders' {action} of a series"
        );
    }
    drop(open);
    w.db.drop_db().await;
}

/// The matching module's write check, letting every pair through.
struct PairsPass;

impl kernel_api::write_check::WriteCheck for PairsPass {
    fn module(&self) -> &str {
        "matching"
    }
    fn check<'a>(
        &'a self,
        _: &'a RequestCtx,
        _: kernel_api::write_check::Written<'a>,
        _: &'a dyn kernel_api::write_check::WriteReads,
    ) -> kernel_api::write_check::CheckFuture<'a, kernel_api::PortResult<()>> {
        Box::pin(async { Ok(()) })
    }
}
