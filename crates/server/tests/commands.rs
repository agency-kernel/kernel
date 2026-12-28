//! Planning step 10 (commands as config) over HTTP on a real database: the cancel's messages and its effect on
//! reports (T5a), and the provider move (T6): who may move, its declared inputs and guards, its messages, its
//! timers and its replay key. Every refusal is asserted after the positive case on the same data (GQ1).
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::{DateTime, SubsecRound, Utc};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{
    ActorId, Cause, Clock, PortError, Record, RecordId, Records, RequestCtx, TenantId, Uuid, Value,
};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    site: Uuid,
    admin: String,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (site, Some(net))]).await;
    let admin = Uuid::new_v4();
    db.bootstrap_member(tenant, ActorId(admin), net, "coordinator", &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(admin), net, "test_admin", &[])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone())),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let admin = s.auth.issue(tenant, ActorId(admin), 3600).unwrap();
    Some(W {
        db,
        s,
        tenant,
        site,
        admin,
    })
}

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

fn uuid(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

impl W {
    async fn call(
        &self,
        path: &str,
        tok: &str,
        key: Option<&str>,
        body: Option<J>,
    ) -> (StatusCode, J) {
        self.req(
            if body.is_some() { "POST" } else { "GET" },
            path,
            tok,
            key,
            body,
        )
        .await
    }

    async fn req(
        &self,
        method: &str,
        path: &str,
        tok: &str,
        key: Option<&str>,
        body: Option<J>,
    ) -> (StatusCode, J) {
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"));
        if let Some(k) = key {
            b = b.header("idempotency-key", k);
        }
        let req = match body {
            Some(j) => b
                .header("content-type", "application/json")
                .body(Body::from(j.to_string()))
                .unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn ok(&self, method: &str, path: &str, body: Option<J>) -> J {
        let (st, j) = self
            .req(method, path, &self.admin.clone(), None, body)
            .await;
        assert!(st.is_success(), "{method} {path}: {st} {j}");
        j
    }

    async fn clock(&self, t: DateTime<Utc>) {
        self.ok("POST", "/test/clock", Some(json!({ "set": t })))
            .await;
    }

    async fn run_timers(&self) {
        let j = self.ok("POST", "/test/timers/run", None).await;
        assert_eq!(
            (&j["jobs"]["dead"], &j["jobs"]["retried"]),
            (&json!(0), &json!(0)),
            "job failures: {j}"
        );
    }

    /// (recipient, channel) of every captured message with this template, sorted.
    async fn sent(&self, template: &str) -> Vec<(String, String)> {
        let j = self.ok("GET", "/test/messages", None).await;
        let mut v: Vec<(String, String)> = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["template"] == template)
            .map(|m| {
                (
                    m["to"].as_str().unwrap_or_default().to_string(),
                    m["channel"].as_str().unwrap_or_default().to_string(),
                )
            })
            .collect();
        v.sort();
        v
    }

    async fn scenario(&self, name: &str) -> J {
        self.ok(
            "POST",
            &format!("/test/scenarios/{name}"),
            Some(json!({ "site": self.site })),
        )
        .await
    }

    /// (tutor id, tutor token)
    async fn tutor(&self) -> (Uuid, String) {
        let j = self.scenario("provider_ready").await;
        (uuid(&j["tutor"]), j["token"].as_str().unwrap().to_string())
    }

    /// (parent id, child id, parent token)
    async fn family(&self) -> (Uuid, Uuid, String) {
        let j = self.scenario("family_with_child").await;
        // The child has no phone of their own: the family SMS goes to the parent (fallback `guardian`).
        self.db
            .add_contact_point(
                self.tenant,
                kernel::testkit::ContactPoint::verified(
                    uuid(&j["parent"]),
                    "sms",
                    "+15550101",
                    &["session_updates"],
                ),
            )
            .await;
        (
            uuid(&j["parent"]),
            uuid(&j["child"]),
            j["token"].as_str().unwrap().to_string(),
        )
    }

    async fn occurrence(&self, tutor: Uuid, child: Uuid, start: &str, end: &str) -> Uuid {
        let o = self
            .ok(
                "POST",
                "/v1/occurrences",
                Some(
                    json!({ "site_id": self.site, "provider_id": tutor, "beneficiary_id": child,
                             "title": "Maths", "starts_at": start, "ends_at": end }),
                ),
            )
            .await;
        uuid(&o["id"])
    }

    async fn get(&self, id: Uuid) -> J {
        self.ok("GET", &format!("/v1/occurrences/{id}"), None).await
    }

    /// Trail actions of a record, in order.
    async fn actions(&self, id: Uuid) -> Vec<String> {
        self.db
            .trail(self.tenant, id)
            .await
            .into_iter()
            .map(|t| t.0)
            .collect()
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

fn mv(start: &str, end: &str, reason: &str) -> J {
    json!({ "inputs": { "starts_at": start, "ends_at": end, "reason": reason } })
}

const CANCELLED: &str = "message.occurrence.cancelled";
const MOVED: &str = "message.occurrence.moved";

/// T5a, messages: the tutor's cancel tells the pupil (in the app) and the family (SMS) once each, and not the tutor, who
/// did it; a second cancel is refused and tells nobody.
#[tokio::test]
async fn t5a_cancel_tells_each_party_once() {
    let Some(w) = world().await else {
        return;
    };
    // The tutor cancels: the family is told of a provider's cancel only (F18, `event_actor.rs`).
    let (tutor, tutor_tok) = w.tutor().await;
    let (parent, child, _) = w.family().await;
    w.clock(at("2026-12-01T10:00:00Z")).await;
    let id = w
        .occurrence(tutor, child, "2026-12-08T16:00:00Z", "2026-12-08T17:00:00Z")
        .await;
    let cancel = format!("/v1/commands/occurrences/{id}/cancel");
    let body = json!({ "inputs": { "reason": "provider_unavailable" } });
    w.run_timers().await;
    assert_eq!(w.sent(CANCELLED).await, vec![], "nothing before the cancel");
    let (st, j) = w.call(&cancel, &tutor_tok, None, Some(body.clone())).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.run_timers().await;
    let first = w.sent(CANCELLED).await;
    let mut want = vec![
        (child.to_string(), "in_app".to_string()),
        (parent.to_string(), "sms".to_string()),
    ];
    want.sort();
    assert_eq!(first, want, "one message per recipient and channel");
    // A second cancel is refused and plans nothing.
    let (st, j) = w.call(&cancel, &tutor_tok, None, Some(body.clone())).await;
    assert_eq!(
        (st.as_u16(), j["code"].clone()),
        (409, json!("lifecycle.transition_not_allowed"))
    );
    w.run_timers().await;
    assert_eq!(
        w.sent(CANCELLED).await,
        first,
        "the refused cancel sent nothing"
    );
    assert_eq!(w.sent(MOVED).await, vec![], "a cancel is not a move");

    w.done().await;
}

/// G32 (KD3): the demo's message page shows what the recipient reads: each captured message's variant template in the
/// locale asked for (`?locale=fr`), its values filled in; English without a locale or for a language the pack lacks.
#[tokio::test]
async fn captured_messages_read_as_their_text_in_a_locale() {
    let Some(w) = world().await else {
        return;
    };
    let (tutor, tutor_tok) = w.tutor().await;
    let (parent, child, _) = w.family().await;
    w.clock(at("2026-12-01T10:00:00Z")).await;
    let id = w
        .occurrence(tutor, child, "2026-12-08T16:00:00Z", "2026-12-08T17:00:00Z")
        .await;
    let (st, j) = w
        .call(
            &format!("/v1/commands/occurrences/{id}/cancel"),
            &tutor_tok,
            None,
            Some(json!({ "inputs": { "reason": "provider_unavailable" } })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.run_timers().await;
    // The family's SMS (the guardian variant) and the pupil's in-app message, as each locale renders them.
    let read = |q: &'static str| {
        let w = &w;
        async move {
            let j = w.ok("GET", &format!("/test/messages{q}"), None).await;
            let pick = |to: Uuid| {
                j["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|m| m["template"] == CANCELLED && m["to"] == json!(to))
                    .cloned()
                    .unwrap_or_else(|| panic!("no cancel message to {to}: {j}"))
            };
            (pick(parent), pick(child))
        }
    };
    let (fam, pupil) = read("?locale=fr").await;
    let filled = |m: &J, text: &str| {
        text.replace("{title}", m["params"]["title"].as_str().unwrap())
            .replace("{starts_at}", m["params"]["starts_at"].as_str().unwrap())
    };
    assert_eq!(
        (&fam["text_key"], &fam["text"]),
        (
            &json!("message.occurrence.cancelled_guardian_text"),
            &json!(filled(
                &fam,
                "La séance {title} de votre enfant du {starts_at} est annulée"
            ))
        ),
        "the family reads the guardian variant in French"
    );
    assert_eq!(
        pupil["text"],
        json!(filled(&pupil, "{title} du {starts_at} est annulée")),
        "the pupil reads the default variant in French"
    );
    for q in ["", "?locale=de"] {
        let (fam, _) = read(q).await;
        assert_eq!(
            fam["text"],
            json!(filled(
                &fam,
                "Your child's session {title} on {starts_at} is cancelled"
            )),
            "{q:?}: English without a locale the pack has"
        );
    }
    w.done().await;
}

/// x-locale-per-person: a recipient reads their message in the language stored on their person record (the pack's
/// `recipient_locale`: the individual whose `actor_id` is the reached Party), with no `?locale=`; a reader's
/// `?locale=` still wins; a Party with no stored language reads the pack's default.
#[tokio::test]
async fn a_recipient_reads_messages_in_their_stored_language() {
    let Some(w) = world().await else {
        return;
    };
    let (tutor, tutor_tok) = w.tutor().await;
    let (parent, child, _) = w.family().await;
    // The guardian's person records: one says French, one says nothing (skipped). The pupil's says English. The
    // tutor's holds a value that is no language tag (written behind the edge, which offers only the pack's
    // languages): read as none.
    let person = |actor: Uuid, locale: &str| {
        format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, locale) \
             VALUES ('{}', '{}', '{}', 'Ada', 'Person', 'guardian', '{actor}', {locale});",
            w.tenant.0,
            Uuid::new_v4(),
            w.site
        )
    };
    // The pack's closed list refuses such a value in the column too: dropped here, as for a pack whose locale field
    // has none.
    w.db.exec(&format!(
        "ALTER TABLE individuals DROP CONSTRAINT individuals_locale_check;{}{}{}{}",
        person(parent, "NULL"),
        person(parent, "'fr'"),
        person(child, "'en'"),
        person(tutor, "'not a tag'")
    ))
    .await;
    w.clock(at("2026-12-01T10:00:00Z")).await;
    let id = w
        .occurrence(tutor, child, "2026-12-08T16:00:00Z", "2026-12-08T17:00:00Z")
        .await;
    let (st, j) = w
        .call(
            &format!("/v1/commands/occurrences/{id}/cancel"),
            &tutor_tok,
            None,
            Some(json!({ "inputs": { "reason": "provider_unavailable" } })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // The tutor is not told of their own cancel: staff cancel another session.
    let other = w
        .occurrence(tutor, child, "2026-12-09T16:00:00Z", "2026-12-09T17:00:00Z")
        .await;
    let path = format!("/v1/commands/occurrences/{other}/cancel");
    let why = json!({ "inputs": { "reason": "site_closed" } });
    w.ok("POST", &path, Some(why)).await;
    w.run_timers().await;
    let read = |q: &'static str| {
        let w = &w;
        async move {
            let j = w.ok("GET", &format!("/test/messages{q}"), None).await;
            let pick = |to: Uuid| {
                j["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|m| m["template"] == CANCELLED && m["to"] == json!(to))
                    .cloned()
                    .unwrap_or_else(|| panic!("no cancel message to {to}: {j}"))
            };
            (pick(parent), pick(child), pick(tutor))
        }
    };
    let filled = |m: &J, text: &str| {
        text.replace("{title}", m["params"]["title"].as_str().unwrap())
            .replace("{starts_at}", m["params"]["starts_at"].as_str().unwrap())
    };
    let (fam, pupil, tut) = read("").await;
    assert_ne!(
        fam["locale"],
        json!("en"),
        "the guardian's own language, not the pupil's the message is about"
    );
    assert_eq!(
        (&fam["locale"], &fam["text"]),
        (
            &json!("fr"),
            &json!(filled(
                &fam,
                "La séance {title} de votre enfant du {starts_at} est annulée"
            ))
        ),
        "the guardian reads French, as stored, with no ?locale="
    );
    assert_eq!(
        (&pupil["locale"], &pupil["text"]),
        (
            &json!("en"),
            &json!(filled(&pupil, "{title} on {starts_at} is cancelled"))
        ),
        "the pupil reads English, as stored"
    );
    assert_eq!(
        tut["locale"],
        json!(null),
        "a value that is no language tag reads the pack's default"
    );
    let (fam, _, _) = read("?locale=en").await;
    assert_eq!(
        fam["text"],
        json!(filled(
            &fam,
            "Your child's session {title} on {starts_at} is cancelled"
        )),
        "the reader's ?locale= wins over the stored language"
    );
    w.done().await;
}

/// T5a, reports: a session with a draft report can still be cancelled (dropping the draft is the step 8
/// cascade); then its report is frozen with `occurrence.cancelled`, while the report of a live session is not.
#[tokio::test]
async fn t5a_a_cancelled_sessions_report_is_frozen() {
    let Some(w) = world().await else {
        return;
    };
    let (tutor, _) = w.tutor().await;
    let (_, child, _) = w.family().await;
    w.clock(at("2026-12-01T10:00:00Z")).await;
    let id = w
        .occurrence(tutor, child, "2026-12-08T16:00:00Z", "2026-12-08T17:00:00Z")
        .await;
    let live = w
        .occurrence(tutor, child, "2026-12-09T16:00:00Z", "2026-12-09T17:00:00Z")
        .await;
    let sys = RequestCtx::system(w.tenant, Cause::Timer);
    let draft = |occ: Uuid| {
        Record::from([
            ("occurrence_id".to_string(), Value::Uuid(occ)),
            ("site_id".to_string(), Value::Uuid(w.site)),
            ("author_id".to_string(), Value::Uuid(tutor)),
            ("beneficiary_id".to_string(), Value::Uuid(child)),
        ])
    };
    let mut reports = vec![];
    for occ in [id, live] {
        let r =
            w.s.kernel
                .create(&sys, "reports", draft(occ))
                .await
                .unwrap();
        let Some(Value::Uuid(rid)) = r.get("id") else {
            panic!("{r:?}")
        };
        reports.push(kernel_api::RecordId(*rid));
    }
    let (st, j) = w
        .call(
            &format!("/v1/commands/occurrences/{id}/cancel"),
            &w.admin.clone(),
            None,
            Some(json!({ "inputs": { "reason": "site_closed" } })),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a session with a draft report is cancelled: {j}"
    );
    let author = RequestCtx::user(w.tenant, ActorId(tutor));
    let sign = |r| {
        w.s.kernel
            .command(&author, "reports", r, "sign", Record::new(), Record::new())
    };
    sign(reports[1])
        .await
        .expect("the live session's report is signed");
    match sign(reports[0]).await {
        Err(PortError::Refused(r)) => assert_eq!(r.code, "occurrence.cancelled", "{r:?}"),
        other => panic!("a report of a cancelled session was signed: {other:?}"),
    }
    w.done().await;
}

/// T6: the provider move. The session's provider (and staff) may move it, nobody else; a reason is required (a
/// detail for "other"); it moves this one session only; it must not have started, must go to the future and to
/// another slot; the end stays after the start. A valid move writes one trail entry, leaves the series' rule,
/// tells each party once and plans the session's timers at the new time.
#[tokio::test]
async fn t6_provider_move_inputs_guards_access_messages_and_timers() {
    let Some(w) = world().await else {
        return;
    };
    let (tutor, tutor_tok) = w.tutor().await;
    let (_, other_tok) = w.tutor().await;
    let (parent, child, parent_tok) = w.family().await;
    w.clock(at("2026-12-01T10:00:00Z")).await;
    let id = w
        .occurrence(tutor, child, "2026-12-08T16:00:00Z", "2026-12-08T17:00:00Z")
        .await;
    let path = format!("/v1/commands/occurrences/{id}/move");
    let good = mv(
        "2026-12-07T16:00:00Z",
        "2026-12-07T17:00:00Z",
        "schedule_change",
    );

    // Malformed inputs (422) are refused before the record is read.
    let detail = json!({ "inputs": { "starts_at": "2026-12-07T16:00:00Z", "ends_at": "2026-12-07T17:00:00Z",
                                    "reason": "other" } });
    let scope = json!({ "inputs": { "starts_at": "2026-12-07T16:00:00Z", "ends_at": "2026-12-07T17:00:00Z",
                                   "reason": "schedule_change", "scope": "following" } });
    for (body, code, input) in [
        (
            json!({ "inputs": { "starts_at": "2026-12-07T16:00:00Z", "ends_at": "2026-12-07T17:00:00Z" } }),
            "command.input_required",
            Some("reason"),
        ),
        (detail, "command.input_required", Some("detail")),
        (
            json!({ "inputs": { "reason": "schedule_change" } }),
            "command.input_required",
            Some("starts_at"),
        ),
        (scope, "command.input_unknown", Some("scope")),
        (
            mv("2026-12-07T16:00:00Z", "2026-12-07T17:00:00Z", "rain"),
            "field.not_an_option",
            None,
        ),
        (
            mv("tomorrow", "2026-12-07T17:00:00Z", "schedule_change"),
            "field.wrong_type",
            None,
        ),
    ] {
        let (st, j) = w.call(&path, &tutor_tok, None, Some(body.clone())).await;
        assert_eq!(
            (st.as_u16(), j["code"].as_str()),
            (422, Some(code)),
            "{body}: {j}"
        );
        if let Some(i) = input {
            assert_eq!(j["params"]["input"], i, "{j}");
        }
    }
    // Guards and the record rule (409 / 422), each on the same session that the good move then moves.
    for (body, st, code) in [
        (
            mv(
                "2026-11-30T16:00:00Z",
                "2026-11-30T17:00:00Z",
                "schedule_change",
            ),
            409,
            "occurrence.move_to_past",
        ),
        (
            mv(
                "2026-12-08T16:00:00Z",
                "2026-12-08T17:00:00Z",
                "schedule_change",
            ),
            409,
            "occurrence.same_slot",
        ),
        (
            mv(
                "2026-12-07T17:00:00Z",
                "2026-12-07T16:00:00Z",
                "schedule_change",
            ),
            422,
            "occurrence.ends_before_start",
        ),
    ] {
        let (s, j) = w.call(&path, &tutor_tok, None, Some(body.clone())).await;
        assert_eq!(
            (s.as_u16(), j["code"].as_str()),
            (st, Some(code)),
            "{body}: {j}"
        );
    }
    // A session whose start has passed is not moved, even while its state still lags the clock (no timer has run).
    let soon = w
        .occurrence(tutor, child, "2026-12-01T09:30:00Z", "2026-12-01T10:30:00Z")
        .await;
    let (st, j) = w
        .call(
            &format!("/v1/commands/occurrences/{soon}/move"),
            &tutor_tok,
            None,
            Some(good.clone()),
        )
        .await;
    assert_eq!(
        (
            st.as_u16(),
            j["code"].clone(),
            w.get(soon).await["status"].clone()
        ),
        (409, json!("occurrence.already_started"), json!("planned")),
        "a started session: {j}"
    );
    // Who: another tutor does not see the session (404); the parent sees it but may not move it (403).
    let (st, _) = w.call(&path, &other_tok, None, Some(good.clone())).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = w.call(&path, &parent_tok, None, Some(good.clone())).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(
        w.get(id).await["starts_at"],
        "2026-12-08T16:00:00Z",
        "nothing moved yet"
    );
    w.run_timers().await;
    assert_eq!(w.sent(MOVED).await, vec![], "no message for a refused move");

    // The provider moves it a day earlier.
    let (st, j) = w.call(&path, &tutor_tok, None, Some(good.clone())).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        (
            j["record"]["status"].clone(),
            j["record"]["overridden"].clone(),
            j["replayed"].clone()
        ),
        (json!("planned"), json!(true), json!(false))
    );
    let o = w.get(id).await;
    assert_eq!(
        (o["starts_at"].clone(), o["ends_at"].clone()),
        (json!("2026-12-07T16:00:00Z"), json!("2026-12-07T17:00:00Z"))
    );
    assert_eq!(
        w.actions(id).await.iter().filter(|a| *a == "move").count(),
        1
    );
    w.run_timers().await;
    let sent = w.sent(MOVED).await;
    assert_eq!(sent.len(), 3, "pupil, family, tutor: {sent:?}");
    assert!(
        sent.contains(&(child.to_string(), "in_app".into())),
        "{sent:?}"
    );
    assert!(
        sent.contains(&(tutor.to_string(), "in_app".into())),
        "{sent:?}"
    );
    assert!(
        sent.contains(&(parent.to_string(), "sms".into())),
        "{sent:?}"
    );
    let pairs: std::collections::BTreeSet<_> = sent.iter().collect();
    assert_eq!(
        pairs.len(),
        sent.len(),
        "one message per recipient and channel"
    );

    // Timers follow the move: the day before the old slot, the session starts (derived status).
    w.clock(at("2026-12-07T16:01:00Z")).await;
    w.run_timers().await;
    assert_eq!(
        w.get(id).await["status"],
        "in_progress",
        "the move's new start was planned"
    );
    // A session that has started is not moved any more.
    let (st, j) = w
        .call(
            &path,
            &tutor_tok,
            None,
            Some(mv(
                "2026-12-10T16:00:00Z",
                "2026-12-10T17:00:00Z",
                "schedule_change",
            )),
        )
        .await;
    assert_eq!(
        (st.as_u16(), j["code"].clone()),
        (409, json!("lifecycle.transition_not_allowed")),
        "{j}"
    );
    w.done().await;
}

/// An expired key deleted between its read and its lock: the command starts again, and the key is taken anew.
#[tokio::test]
async fn t6_an_expired_key_purged_meanwhile_is_taken_anew() {
    let Some(w) = world().await else {
        return;
    };
    let (tutor, tok) = w.tutor().await;
    let (_, child, _) = w.family().await;
    w.clock(at("2026-12-01T10:00:00Z")).await;
    let id = w
        .occurrence(tutor, child, "2026-12-08T16:00:00Z", "2026-12-08T17:00:00Z")
        .await;
    let path = format!("/v1/commands/occurrences/{id}/move");
    let to = |day: &str| {
        mv(
            &format!("{day}T16:00:00Z"),
            &format!("{day}T17:00:00Z"),
            "schedule_change",
        )
    };
    let (st, j) = w.call(&path, &tok, Some("k"), Some(to("2026-12-09"))).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.clock(at("2026-12-02T10:01:00Z")).await;

    // Another worker has the key of the day before, about to delete it.
    let purge = w.db.hold("SELECT 1 FROM command_replays FOR UPDATE").await;
    let waits = "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() \
                 AND wait_event_type = 'Lock' AND query LIKE '%command_replays%'";
    let goes = async {
        while w.db.scalar(waits).await == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        purge.exec("DELETE FROM command_replays").await;
        purge.release().await;
    };
    let both = async { tokio::join!(w.call(&path, &tok, Some("k"), Some(to("2026-12-10"))), goes) };
    let ((st, j), ()) = tokio::time::timeout(std::time::Duration::from_secs(30), both)
        .await
        .expect("the command waits for the key");
    assert_eq!(
        st,
        StatusCode::OK,
        "A KEY PURGED MEANWHILE FAILS THE COMMAND: {j}"
    );
    assert_eq!(j["replayed"], false, "{j}");
    assert_eq!(w.db.count(w.tenant, "command_replays").await, 1);
}

/// T6, replay: the same move with the same `Idempotency-Key` within the window answers the first result and
/// writes and sends nothing; the key with another body is refused; another caller's key is theirs; after the
/// window the key runs the command again (here refused: the session is already at that slot).
#[tokio::test]
async fn t6_move_replay_key_answers_the_first_result_once() {
    let Some(w) = world().await else {
        return;
    };
    let (tutor, tutor_tok) = w.tutor().await;
    let (_, child, _) = w.family().await;
    w.clock(at("2026-12-01T10:00:00Z")).await;
    let id = w
        .occurrence(tutor, child, "2026-12-08T16:00:00Z", "2026-12-08T17:00:00Z")
        .await;
    let path = format!("/v1/commands/occurrences/{id}/move");
    let good = mv(
        "2026-12-09T16:00:00Z",
        "2026-12-09T17:00:00Z",
        "schedule_change",
    );
    let (st, first) = w
        .call(&path, &tutor_tok, Some("move-1"), Some(good.clone()))
        .await;
    assert_eq!(st, StatusCode::OK, "{first}");
    assert_eq!(first["replayed"], false);
    w.run_timers().await;
    let sent = w.sent(MOVED).await;
    assert_eq!(sent.len(), 3, "{sent:?}");
    // Replayed: the first record, nothing new.
    let (st, again) = w
        .call(&path, &tutor_tok, Some("move-1"), Some(good.clone()))
        .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a replay answers the first result: {again}"
    );
    assert_eq!(
        (again["replayed"].clone(), again["record"].clone()),
        (json!(true), first["record"].clone()),
        "a replay answers the first result: {again}"
    );
    w.run_timers().await;
    assert_eq!(w.sent(MOVED).await, sent, "a replay sends nothing");
    assert_eq!(
        w.actions(id).await.iter().filter(|a| *a == "move").count(),
        1,
        "a replay writes nothing"
    );
    assert_eq!(w.get(id).await["starts_at"], first["record"]["starts_at"]);
    // Without the key the same body is a new command: the session is already there.
    let (st, j) = w.call(&path, &tutor_tok, None, Some(good.clone())).await;
    assert_eq!(
        (st.as_u16(), j["code"].clone()),
        (409, json!("occurrence.same_slot"))
    );
    // The same key for another body is refused.
    let other = mv(
        "2026-12-10T16:00:00Z",
        "2026-12-10T17:00:00Z",
        "schedule_change",
    );
    let (st, j) = w
        .call(&path, &tutor_tok, Some("move-1"), Some(other.clone()))
        .await;
    assert_eq!(
        (st.as_u16(), j["code"].clone()),
        (422, json!("command.replay_mismatch"))
    );
    // Keys are per caller: the coordinator's "move-1" is a new key, and runs.
    let (st, j) = w
        .call(&path, &w.admin.clone(), Some("move-1"), Some(other.clone()))
        .await;
    assert_eq!(
        (st, j["replayed"].clone()),
        (StatusCode::OK, json!(false)),
        "keys are per caller: {j}"
    );
    // A key longer than the declared bound (200 by default) is refused.
    let long = "k".repeat(201);
    let (st, j) = w
        .call(&path, &tutor_tok, Some(&long), Some(good.clone()))
        .await;
    assert_eq!(
        (st.as_u16(), j["code"].clone()),
        (422, json!("command.replay_key_invalid"))
    );
    // A key within its window is kept, and so is its answer; after it, the record it holds goes.
    let keys = async || w.db.count(w.tenant, "command_replays").await;
    let held = keys().await;
    w.s.kernel.purge_copies(w.tenant).await.unwrap();
    assert_eq!(keys().await, held, "A KEY WENT BEFORE ITS WINDOW");
    let (_, again) = w
        .call(&path, &tutor_tok, Some("move-1"), Some(good.clone()))
        .await;
    assert_eq!(again["replayed"], true, "{again}");
    // After the window (declared, 1440 minutes by default) the tutor's key runs again.
    w.clock(at("2026-12-02T10:01:00Z")).await;
    let back = mv(
        "2026-12-10T16:00:00Z",
        "2026-12-10T17:00:00Z",
        "schedule_change",
    );
    let (st, j) = w.call(&path, &tutor_tok, Some("move-1"), Some(back)).await;
    assert_eq!(
        (st.as_u16(), j["code"].clone()),
        (409, json!("occurrence.same_slot")),
        "after the window the key runs again: {j}"
    );
    w.s.kernel.purge_copies(w.tenant).await.unwrap();
    assert_eq!(
        keys().await,
        0,
        "A RECORD IS KEPT FOR A REPEAT THAT CANNOT COME"
    );
    // A refused command keeps no key: the first body under a fresh key, refused, then valid, runs once.
    let (st, j) = w
        .call(
            &path,
            &tutor_tok,
            Some("move-2"),
            Some(mv("2026-12-01T09:00:00Z", "2026-12-01T09:30:00Z", "other")),
        )
        .await;
    assert_eq!(
        (st.as_u16(), j["code"].clone()),
        (422, json!("command.input_required"))
    );
    let (st, j) = w
        .call(&path, &tutor_tok, Some("move-2"), Some(good.clone()))
        .await;
    assert_eq!(
        (st, j["replayed"].clone()),
        (StatusCode::OK, json!(false)),
        "a refused command keeps no key: {j}"
    );
    w.done().await;
}

/// T6, replay under a race: two requests with one key at the same time move the session once; both answer the
/// same record, one of them as a replay, and the parties are told once.
#[tokio::test]
async fn t6_two_racing_requests_with_one_key_move_once() {
    let Some(w) = world().await else {
        return;
    };
    let (tutor, tutor_tok) = w.tutor().await;
    let (_, child, _) = w.family().await;
    w.clock(at("2026-12-01T10:00:00Z")).await;
    let id = w
        .occurrence(tutor, child, "2026-12-08T16:00:00Z", "2026-12-08T17:00:00Z")
        .await;
    let path = format!("/v1/commands/occurrences/{id}/move");
    let good = mv(
        "2026-12-09T16:00:00Z",
        "2026-12-09T17:00:00Z",
        "schedule_change",
    );
    let (a, b) = tokio::join!(
        w.call(&path, &tutor_tok, Some("race"), Some(good.clone())),
        w.call(&path, &tutor_tok, Some("race"), Some(good.clone())),
    );
    assert_eq!(
        (a.0, b.0),
        (StatusCode::OK, StatusCode::OK),
        "{} {}",
        a.1,
        b.1
    );
    assert_eq!(a.1["record"], b.1["record"]);
    let replays = [&a.1, &b.1]
        .iter()
        .filter(|j| j["replayed"] == true)
        .count();
    assert_eq!(replays, 1, "{} {}", a.1, b.1);
    assert_eq!(
        w.actions(id).await.iter().filter(|x| *x == "move").count(),
        1
    );
    w.run_timers().await;
    assert_eq!(w.sent(MOVED).await.len(), 3);
    w.done().await;
}

/// Review F2 (C33): a replay answers only a caller who still sees the record. The tutor moves with a key, the
/// session is then given to another tutor (out of the first one's view): the replay with the same key is 404,
/// never the stored record; the new tutor's own key works as usual.
#[tokio::test]
async fn t6_a_replay_is_answered_only_under_the_callers_view() {
    let Some(w) = world().await else {
        return;
    };
    let (tutor, tutor_tok) = w.tutor().await;
    let (other, _) = w.tutor().await;
    let (_, child, _) = w.family().await;
    w.clock(at("2026-12-01T10:00:00Z")).await;
    let id = w
        .occurrence(tutor, child, "2026-12-08T16:00:00Z", "2026-12-08T17:00:00Z")
        .await;
    let path = format!("/v1/commands/occurrences/{id}/move");
    let good = mv(
        "2026-12-09T16:00:00Z",
        "2026-12-09T17:00:00Z",
        "schedule_change",
    );
    let (st, j) = w
        .call(&path, &tutor_tok, Some("k1"), Some(good.clone()))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // A command's result is kept bare, as an image from before write lists keeps and reads it (a rolling deploy, a
    // rollback): never a list of one.
    assert_eq!(
        w.db.scalar(&format!(
            "SELECT count(*) FROM command_replays WHERE tenant_id = '{}' AND replay_key = 'k1' \
             AND jsonb_typeof(result) = 'object'",
            w.tenant.0
        ))
        .await,
        1,
        "REPLAY: A COMMAND'S RESULT IS KEPT AS A LIST"
    );
    // Still theirs: the replay answers.
    let (st, j) = w
        .call(&path, &tutor_tok, Some("k1"), Some(good.clone()))
        .await;
    assert_eq!(
        (st, j["replayed"].clone()),
        (StatusCode::OK, json!(true)),
        "{j}"
    );
    // The session goes to another tutor (seeded as the database owner: no route reassigns a provider yet).
    w.db.exec(&format!(
        "UPDATE occurrences SET provider_id = '{other}' WHERE tenant_id = '{}' AND id = '{id}'",
        w.tenant.0
    ))
    .await;
    let (st, j) = w
        .call(&path, &tutor_tok, Some("k1"), Some(good.clone()))
        .await;
    assert_eq!(
        (st, j["code"].clone()),
        (StatusCode::NOT_FOUND, json!("record.not_found")),
        "a replay of a record out of view: {j}"
    );
    w.done().await;
}

/// G33: a blueprint `default: now` (a learner's `created_at`) is the request's time, the tenant's test clock
/// included, as a command's `set: now`; never the database's `now()`. With no shift it is the real time.
#[tokio::test]
async fn a_default_now_follows_the_tenants_clock() {
    let Some(w) = world().await else { return };
    // A manager creates learners (the world's admin coordinates only).
    let m = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(m), w.site, "manager", &[])
        .await;
    let manager = w.s.auth.issue(w.tenant, ActorId(m), 3600).unwrap();
    let create = |body: J| {
        let (w, manager) = (&w, &manager);
        async move {
            let (st, j) = w
                .call("/v1/records/learner", manager, None, Some(body))
                .await;
            assert!(st.is_success(), "a manager creates a learner: {st} {j}");
            j
        }
    };
    // Answers carry whole seconds.
    let created_at = |j: &J| -> DateTime<Utc> {
        let s = j["created_at"]
            .as_str()
            .unwrap_or_else(|| panic!("no created_at: {j}"));
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    };
    let learner = |last: &str| json!({ "site_id": w.site, "first_name": "Ann", "last_name": last, "level": "high" });
    // No shift: the real time.
    let before = Utc::now().trunc_subsecs(0);
    let j = create(learner("Real")).await;
    let after = Utc::now();
    let t = created_at(&j);
    assert!(
        before <= t && t <= after,
        "an unshifted default now is the real time: {t} not in [{before}, {after}]"
    );
    // A shifted clock (thirty days ahead, still running): the default is the shifted time.
    let shift = chrono::TimeDelta::days(30);
    w.ok(
        "POST",
        "/test/clock",
        Some(json!({ "advance_seconds": shift.num_seconds() })),
    )
    .await;
    let before = (Utc::now() + shift).trunc_subsecs(0);
    let j = create(learner("Shifted")).await;
    let after = Utc::now() + shift;
    let t = created_at(&j);
    assert!(
        before <= t && t <= after,
        "a default now follows the tenant's clock: {t} not in [{before}, {after}]"
    );
    // A pinned clock: exactly that time, as stored.
    let pinned = at("2027-03-01T10:00:00Z");
    w.clock(pinned).await;
    let j = create(learner("Pinned")).await;
    assert_eq!(
        created_at(&j),
        pinned,
        "a default now is the pinned time: {j}"
    );
    let id = uuid(&j["id"]);
    let stored =
        w.db.scalar(&format!(
            "SELECT extract(epoch FROM created_at)::int8 FROM learners WHERE id = '{id}'"
        ))
        .await;
    assert_eq!(
        stored,
        pinned.timestamp(),
        "a default now is stored as the pinned time"
    );
    // A change an hour later on the same clock: `updated_at` is that time too, never before `created_at`.
    let later = pinned + chrono::TimeDelta::hours(1);
    w.clock(later).await;
    let (st, u) = w
        .req(
            "PATCH",
            &format!("/v1/records/learner/{id}"),
            &manager,
            None,
            Some(json!({ "last_name": "Changed", "version": j["version"] })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "a manager changes a learner: {u}");
    let stamps =
        w.db.scalar(&format!(
            "SELECT extract(epoch FROM updated_at)::int8 - extract(epoch FROM created_at)::int8 \
             FROM learners WHERE id = '{id}'"
        ))
        .await;
    assert_eq!(
        stamps, 3600,
        "a change is stamped with the tenant's clock, after its create"
    );
    w.done().await;
}

/// f-video-extend part B (kvl-8): the session's tutor extends a session under way by 15 minutes, only in its last
/// 10 minutes (in person and remote), never after its end; the family may not; the declared conflicts hold on the
/// added time; a session never grows past 3 hours; the outcome is settled from the new end.
#[tokio::test]
async fn the_tutor_extends_a_session_under_way_near_its_end_only() {
    let Some(w) = world().await else {
        return;
    };
    let (tutor, tutor_tok) = w.tutor().await;
    let (_, child, parent_tok) = w.family().await;
    w.clock(at("2026-12-01T10:00:00Z")).await;
    let id = w
        .occurrence(tutor, child, "2026-12-08T16:00:00Z", "2026-12-08T17:00:00Z")
        .await;
    // The tutor's next session starts at 17:20.
    w.occurrence(tutor, child, "2026-12-08T17:20:00Z", "2026-12-08T18:00:00Z")
        .await;
    let long = w
        .occurrence(tutor, child, "2026-12-09T16:00:00Z", "2026-12-09T18:50:00Z")
        .await;
    let extend = |id: Uuid| format!("/v1/commands/occurrences/{id}/add_time");
    let refused =
        |st: StatusCode, j: &J| (st.as_u16(), j["code"].as_str().unwrap_or("").to_string());

    // Before it starts: not in progress.
    let (st, j) = w.call(&extend(id), &tutor_tok, None, Some(json!({}))).await;
    assert_eq!(
        refused(st, &j),
        (409, "lifecycle.transition_not_allowed".into()),
        "{j}"
    );
    w.clock(at("2026-12-08T16:30:00Z")).await;
    w.run_timers().await;
    assert_eq!(w.get(id).await["status"], "in_progress");
    // Half way through: too early.
    let (st, j) = w.call(&extend(id), &tutor_tok, None, Some(json!({}))).await;
    assert_eq!(
        refused(st, &j),
        (409, "occurrence.extend_not_yet".into()),
        "EXTENDED BEFORE ITS END WINDOW: {j}"
    );

    w.clock(at("2026-12-08T16:52:00Z")).await;
    // The family may not extend it.
    let (st, j) = w
        .call(&extend(id), &parent_tok, None, Some(json!({})))
        .await;
    assert!(
        st.is_client_error() && st != StatusCode::CONFLICT,
        "EXTENDED BY SOMEONE NOT RUNNING IT: {st} {j}"
    );
    let (st, j) = w.call(&extend(id), &tutor_tok, None, Some(json!({}))).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        at(w.get(id).await["ends_at"].as_str().unwrap()),
        at("2026-12-08T17:15:00Z"),
        "fifteen minutes more"
    );
    // Once more would run into the 17:20 session: the conflicts hold.
    w.clock(at("2026-12-08T17:08:00Z")).await;
    let (st, j) = w.call(&extend(id), &tutor_tok, None, Some(json!({}))).await;
    assert_eq!(
        refused(st, &j),
        (409, "occurrence.conflict".into()),
        "EXTENDED INTO A TAKEN SLOT: {j}"
    );
    // The outcome follows the new end (settled after the 15 minutes' grace): still under way at the old close
    // (17:15), settled at the new one (17:30; nobody joined here, so missed).
    w.clock(at("2026-12-08T17:16:00Z")).await;
    // Once its end has passed it is too late, even before the end-of-session timer has run.
    let (st, j) = w.call(&extend(id), &tutor_tok, None, Some(json!({}))).await;
    assert_eq!(
        refused(st, &j),
        (409, "occurrence.extend_too_late".into()),
        "EXTENDED AFTER ITS END: {j}"
    );
    w.run_timers().await;
    assert_eq!(
        w.get(id).await["status"],
        "in_progress",
        "the old close no longer settles it"
    );
    w.clock(at("2026-12-08T17:31:00Z")).await;
    w.run_timers().await;
    assert_eq!(
        w.get(id).await["status"],
        "missed",
        "the new close settles it"
    );

    // Never past 3 hours.
    w.clock(at("2026-12-09T18:45:00Z")).await;
    w.run_timers().await;
    let (st, j) = w
        .call(&extend(long), &tutor_tok, None, Some(json!({})))
        .await;
    assert_eq!(
        refused(st, &j),
        (409, "occurrence.extend_too_long".into()),
        "EXTENDED PAST THREE HOURS: {j}"
    );
    // A remote session (settled at its end, not after the grace) has the same window: its last 10 minutes.
    let remote = uuid(
        &w.ok(
            "POST",
            "/v1/occurrences",
            Some(json!({ "site_id": w.site, "provider_id": tutor, "beneficiary_id": child, "title": "Maths online",
                         "delivery_mode": "remote", "starts_at": "2026-12-10T16:00:00Z", "ends_at": "2026-12-10T17:00:00Z" })),
        )
        .await["id"],
    );
    w.clock(at("2026-12-10T16:55:00Z")).await;
    w.run_timers().await;
    assert_eq!(w.get(remote).await["status"], "in_progress");
    let (st, j) = w
        .call(&extend(remote), &tutor_tok, None, Some(json!({})))
        .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a video session is extended in its last minutes: {j}"
    );
    w.clock(at("2026-12-10T17:16:00Z")).await;
    let (st, j) = w
        .call(&extend(remote), &tutor_tok, None, Some(json!({})))
        .await;
    assert_eq!(
        refused(st, &j),
        (409, "occurrence.extend_too_late".into()),
        "{j}"
    );
    w.run_timers().await;
    let (st, j) = w
        .call(&extend(remote), &tutor_tok, None, Some(json!({})))
        .await;
    assert_eq!(
        refused(st, &j),
        (409, "lifecycle.transition_not_allowed".into()),
        "settled at its new end: {j}"
    );

    w.done().await;
}

/// A finished or cancelled session is archived, one still to come or under way is not. From then on its coordinator
/// reads it and nobody changes it; its tutor and its family no longer see it. Who would lose it cannot archive it.
#[tokio::test]
async fn a_finished_session_is_archived_by_those_who_still_read_it() {
    let Some(w) = world().await else { return };
    let (tutor, tutor_tok) = w.tutor().await;
    let (_, child, parent_tok) = w.family().await;
    w.clock(at("2026-12-01T10:00:00Z")).await;
    let other = Uuid::new_v4();
    let elsewhere = Uuid::new_v4();
    w.db.add_org(w.tenant, &[(elsewhere, None)]).await;
    w.db.bootstrap_member(
        w.tenant,
        ActorId(other),
        elsewhere,
        "coordinator",
        &[elsewhere],
    )
    .await;
    let other = w.s.auth.issue(w.tenant, ActorId(other), 3600).unwrap();
    // A coordinator of the school writes a session's title: only the access policies stand in the way.
    let own = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(own), w.site, "coordinator", &[w.site])
        .await;
    let own = RequestCtx::user(w.tenant, ActorId(own));
    let retitle = async |id: Uuid| {
        let now = w.s.kernel.get(&own, "occurrences", RecordId(id)).await?;
        let set = Record::from([
            ("title".into(), Value::Text("Changed".into())),
            ("version".into(), now["version"].clone()),
        ]);
        w.s.kernel
            .update(&own, "occurrences", RecordId(id), set)
            .await
    };
    let all = [
        ("planned", false),
        ("in_progress", false),
        ("done", true),
        ("beneficiary_absent", true),
        ("provider_absent", true),
        ("missed", true),
        ("cancelled", true),
    ];
    for (day, (state, may)) in (7..).zip(all) {
        let id = w
            .occurrence(
                tutor,
                child,
                &format!("2026-12-{day:02}T16:00:00Z"),
                &format!("2026-12-{day:02}T17:00:00Z"),
            )
            .await;
        let part = Uuid::new_v4();
        w.db.exec(&format!(
            "UPDATE occurrences SET status = '{state}' WHERE id = '{id}';
             INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role)
             VALUES ('{}', '{part}', '{id}', '{}', '{child}', 'beneficiary')",
            w.tenant.0, w.site
        ))
        .await;
        let part = format!("/v1/records/participation/{part}");
        let attend = async |value: &str| {
            let version = w.ok("GET", &part, None).await["version"].clone();
            let set = json!({ "attendance": value, "version": version });
            w.req("PATCH", &part, &w.admin, None, Some(set)).await
        };
        let read = format!("/v1/occurrences/{id}");
        let archive = format!("/v1/commands/occurrences/{id}/archive");
        let run = async |tok: &str| {
            w.call(&archive, tok, None, Some(json!({ "inputs": {} })))
                .await
        };
        // Too early for anyone; later, refused to who would no longer read it.
        let refused = if may { 403 } else { 409 };
        let (st, j) = run(&tutor_tok).await;
        assert_eq!(st, refused, "a tutor archives a {state} session: {j}");
        let (st, j) = run(&parent_tok).await;
        assert_eq!(st, refused, "a parent archives a {state} session: {j}");
        assert_eq!(
            run(&other).await.0,
            StatusCode::NOT_FOUND,
            "another school's coordinator learns of a {state} session"
        );
        assert_eq!(w.get(id).await["status"], json!(state));

        let before = retitle(id).await;
        assert!(
            !may || before.is_ok(),
            "a {state} session takes a title: {before:?}"
        );
        // Who came may still be corrected before (which may derive the state again: set back here).
        if state == "missed" {
            let (st, j) = attend("late").await;
            assert_eq!(st, StatusCode::OK, "attendance before: {j}");
            w.db.exec(&format!(
                "UPDATE occurrences SET status = 'missed' WHERE id = '{id}'"
            ))
            .await;
        }
        let (st, j) = run(&w.admin).await;
        assert_eq!(st.is_success(), may, "a {state} session is archived: {j}");
        assert_eq!(
            w.get(id).await["status"],
            json!(if may { "archived" } else { state })
        );
        for tok in [&tutor_tok, &parent_tok] {
            let sees = w.call(&read, tok, None, None).await.0 == StatusCode::OK;
            assert_eq!(sees, !may, "who sees a {state} session once archived");
        }
        if may {
            let (st, _) = run(&w.admin).await;
            assert!(st.is_client_error(), "archived twice");
            // Read, and changed no more: neither the session nor who came to it.
            let (st, j) = attend("present").await;
            assert_eq!(
                (st, &j["code"]),
                (StatusCode::CONFLICT, &json!("occurrence.archived")),
                "ATTENDANCE of an archived session: {j}"
            );
            let after = retitle(id).await;
            assert!(
                matches!(after, Err(PortError::Forbidden)),
                "an archived session is changed: {after:?}"
            );
        }
    }
    w.done().await;
}
