//! `GET /v1/messages/failed` over HTTP on a real database: the messages that were not sent, for whoever sees the
//! agency's settings, each under their own view of the record it is about. No address, no parameters, no provider
//! text; another agency's failures never show.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const PATH: &str = "/v1/messages/failed";

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    /// Coordinator of the whole network, and of one site each.
    admin: Uuid,
    here: Uuid,
    there: Uuid,
    tutor: Uuid,
    /// A session at `here`'s site and one at `there`'s.
    s_here: Uuid,
    s_there: Uuid,
    other_tenant: TenantId,
    other: Uuid,
}

fn uuid(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let (tenant, other_tenant) = (TenantId(Uuid::new_v4()), TenantId(Uuid::new_v4()));
    let [net, site_a, site_b, other_site] = [(); 4].map(|_| Uuid::new_v4());
    let [admin, here, there, other] = [(); 4].map(|_| Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    db.add_tenant(other_tenant, true).await;
    db.add_org(
        tenant,
        &[(net, None), (site_a, Some(net)), (site_b, Some(net))],
    )
    .await;
    db.add_org(other_tenant, &[(other_site, None)]).await;
    for (t, who, at, role, manages) in [
        (tenant, admin, net, "coordinator", vec![net]),
        (tenant, admin, net, "test_admin", vec![]),
        (tenant, here, site_a, "coordinator", vec![site_a]),
        (tenant, there, site_b, "coordinator", vec![site_b]),
        (other_tenant, other, other_site, "manager", vec![]),
    ] {
        db.bootstrap_member(t, ActorId(who), at, role, &manages)
            .await;
    }
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone()).with_manifest(m)),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let mut w = W {
        db,
        s,
        tenant,
        admin,
        here,
        there,
        tutor: Uuid::nil(),
        s_here: Uuid::nil(),
        s_there: Uuid::nil(),
        other_tenant,
        other,
    };
    w.post("/test/clock", json!({ "set": "2026-12-01T10:00:00Z" }))
        .await;
    (w.tutor, w.s_here) = w.session(site_a).await;
    (_, w.s_there) = w.session(site_b).await;
    Some(w)
}

impl W {
    async fn call(&self, method: &str, path: &str, who: Uuid, body: Option<J>) -> (u16, J) {
        let t = if who == self.other {
            self.other_tenant
        } else {
            self.tenant
        };
        let tok = self.s.auth.issue(t, ActorId(who), 3600).unwrap();
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .header("content-type", "application/json")
            .body(body.map_or(Body::empty(), |b| Body::from(b.to_string())))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn post(&self, path: &str, body: J) -> J {
        let (st, j) = self.call("POST", path, self.admin, Some(body)).await;
        assert!((200..300).contains(&st), "{path}: {st} {j}");
        j
    }

    /// A planned session at `site` with its tutor: (tutor, session).
    async fn session(&self, site: Uuid) -> (Uuid, Uuid) {
        let tutor = uuid(
            &self
                .post("/test/scenarios/provider_ready", json!({ "site": site }))
                .await["tutor"],
        );
        let o = self
            .post(
                "/v1/occurrences",
                json!({ "site_id": site, "provider_id": tutor, "beneficiary_id": Uuid::new_v4(), "title": "Maths",
                        "starts_at": "2026-12-08T16:00:00Z", "ends_at": "2026-12-08T17:00:00Z" }),
            )
            .await;
        (tutor, uuid(&o["id"]))
    }

    /// `n` outbox rows about `record` in `state`, settled at noon plus `minute` and the row's number in seconds.
    async fn rows(&self, n: u32, record: Uuid, state: &str, minute: u32, reason: J) {
        self.db
            .exec(&format!(
                "INSERT INTO deliveries (tenant_id, id, flow, step, recipient_id, channel, record_id, occurrence_key, \
                 template, params, targets, state, next_at, reason, sent_at) \
                 SELECT '{}', gen_random_uuid(), 'automation.session_cancelled', 'v2.tell_provider', '{}', 'in_app', '{record}', \
                 gen_random_uuid()::text, 'message.occurrence.cancelled', '{{\"title\": \"private words\"}}', '{{}}', \
                 '{state}', timestamptz '2026-12-01T12:{minute:02}:00Z' + g * interval '1 second', '{reason}', CASE '{state}' WHEN 'sent' THEN now() END \
                 FROM generate_series(1, {n}) AS g",
                self.tenant.0, self.tutor
            ))
            .await;
    }

    async fn failed(&self, who: Uuid) -> J {
        let (st, j) = self.call("GET", PATH, who, None).await;
        assert_eq!(st, 200, "{who} reads the failed messages: {j}");
        j
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

fn records(page: &J) -> Vec<Uuid> {
    let items = page["items"].as_array().unwrap();
    items.iter().map(|i| uuid(&i["record_id"])).collect()
}

fn no_contact() -> J {
    json!({ "code": "messaging.no_contact_point", "params": { "channel": "email" } })
}

/// Staff read their own sites' failures, newest first; a tutor is refused and another agency reads none of them.
#[tokio::test]
async fn staff_read_the_failures_of_records_they_see() {
    let Some(w) = world().await else { return };
    w.rows(1, w.s_here, "refused", 1, no_contact()).await;
    w.rows(1, w.s_there, "dead", 2, no_contact()).await;
    // Neither a message on its way or sent, nor one its person already got, is a failure.
    for state in ["pending", "sent"] {
        w.rows(1, w.s_here, state, 3, no_contact()).await;
    }
    let twice = json!({ "code": "messaging.already_reached", "params": {} });
    w.rows(1, w.s_here, "refused", 4, twice).await;
    let late = json!({ "code": "messaging.no_longer_due", "params": {} });
    w.rows(1, w.s_there, "refused", 5, late).await;

    let all = w.failed(w.admin).await;
    let late = all.to_string().contains("messaging.no_longer_due");
    assert!(!late, "a message NO LONGER TRUE is a failure: {all}");
    assert_eq!(
        records(&all),
        vec![w.s_there, w.s_here],
        "only what failed, newest first"
    );
    assert_eq!(
        records(&w.failed(w.here).await),
        vec![w.s_here],
        "a coordinator reads the failures of their own site only"
    );
    assert_eq!(records(&w.failed(w.there).await), vec![w.s_there]);
    let (st, j) = w.call("GET", PATH, w.tutor, None).await;
    assert_eq!(st, 403, "a tutor may not read the failed messages: {j}");
    let theirs = w.failed(w.other).await;
    assert_eq!(theirs, json!({ "items": [], "more": false }));
    let (st, j) = w.call("GET", &format!("{PATH}?x=1"), w.admin, None).await;
    assert_eq!((st, &j["code"]), (422, &json!("field.unknown")), "{j}");
    w.done().await;
}

/// The answer says what failed and why, and never an address, the message's content or a provider's own words.
#[tokio::test]
async fn a_failure_shows_its_reason_without_the_address() {
    let Some(w) = world().await else { return };
    let reason = json!({ "code": "messaging.attempts_exhausted",
        "params": { "attempts": 5, "last": "channels.not_enabled", "detail": "no mailbox pupil@example.test" } });
    w.rows(1, w.s_here, "dead", 1, reason).await;
    let page = w.failed(w.here).await;
    let i = &page["items"][0];
    assert_eq!(
        i["reason"],
        json!({ "code": "messaging.attempts_exhausted",
                "params": { "attempts": 5, "last": "channels.not_enabled" } }),
        "only the listed parameters of a reason are shown"
    );
    assert_eq!(
        (&i["state"], &i["channel"], &i["template"], &i["entity"]),
        (
            &json!("dead"),
            &json!("in_app"),
            &json!("message.occurrence.cancelled"),
            &json!("occurrence")
        )
    );
    assert_eq!(uuid(&i["recipient_id"]), w.tutor);
    assert_eq!(i["failed_at"], "2026-12-01T12:01:01+00:00");
    let all = page.to_string();
    assert!(
        !all.contains('@') && !all.contains("private words"),
        "{all}"
    );
    // Which setting is empty, and why a connection is not on: the staff who read this can mend both.
    for (minute, code, params) in [
        (
            2,
            "messaging.setting_empty",
            json!({ "key": "messaging.sender_name" }),
        ),
        (3, "connection.not_on", json!({ "why": "expired" })),
    ] {
        let reason = json!({ "code": code, "params": params });
        w.rows(1, w.s_here, "refused", minute, reason.clone()).await;
        assert_eq!(
            w.failed(w.here).await["items"][0]["reason"],
            reason,
            "a reason names the setting or the state to mend"
        );
    }
    w.done().await;
}

/// The list is capped (`messaging.failed_max`, 100) after the view check, and says when there is more; the scan
/// under the reader's view is bounded (`messaging.inbox_scan_max`, 2000).
#[tokio::test]
async fn the_list_is_capped_and_its_scan_bounded() {
    let Some(w) = world().await else { return };
    w.rows(100, w.s_here, "dead", 1, no_contact()).await;
    // Newer failures of a site the reader does not see never push theirs out, nor count.
    w.rows(150, w.s_there, "dead", 10, no_contact()).await;
    let page = w.failed(w.here).await;
    assert_eq!(
        (records(&page), &page["more"]),
        (vec![w.s_here; 100], &json!(false)),
        "a full list that is complete"
    );
    w.rows(1, w.s_here, "dead", 5, no_contact()).await;
    let page = w.failed(w.here).await;
    assert_eq!(
        (records(&page).len(), &page["more"]),
        (100, &json!(true)),
        "one failure over the cap is said, not listed"
    );
    w.rows(2000, w.s_there, "dead", 20, no_contact()).await;
    assert_eq!(
        w.failed(w.here).await,
        json!({ "items": [], "more": true }),
        "the scan of failed messages stops at its bound and says more"
    );
    w.done().await;
}

/// The delivery log of a connection (`GET /v1/settings/connections/{kind}/deliveries`, ADR 037 decision 3): every
/// message of that kind, whatever became of it, newest first, under the same walls; nobody it was for is named.
#[tokio::test]
async fn a_connections_log_shows_its_kinds_messages_without_whom_they_were_for() {
    let Some(w) = world().await else { return };
    let log = "/v1/settings/connections/sms/deliveries";
    let provider = json!({ "code": "messaging.attempts_exhausted",
        "params": { "attempts": 5, "detail": "no line +15550100" } });
    w.rows(1, w.s_here, "sent", 1, json!(null)).await;
    w.rows(1, w.s_here, "dead", 2, provider).await;
    w.rows(1, w.s_there, "pending", 3, no_contact()).await;
    w.db.exec("UPDATE deliveries SET channel = 'sms', created_at = next_at")
        .await;
    // Another kind's message is not in this log.
    w.rows(1, w.s_here, "sent", 4, json!(null)).await;

    let (st, j) = w.call("GET", log, w.admin, None).await;
    assert_eq!(st, 200, "{j}");
    let states: Vec<&J> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| &i["state"])
        .collect();
    assert_eq!(
        states,
        ["pending", "dead", "sent"],
        "THE LOG IS NOT ITS KIND'S MESSAGES, NEWEST FIRST"
    );
    let (_, j) = w.call("GET", log, w.here, None).await;
    assert_eq!(
        records(&j),
        [w.s_here, w.s_here],
        "THE LOG SHOWED A MESSAGE ABOUT A RECORD THE READER DOES NOT SEE"
    );
    assert_eq!(
        j["items"][0]["reason"],
        json!({ "code": "messaging.attempts_exhausted", "params": { "attempts": 5 } })
    );
    let mut said: Vec<&String> = j["items"][0].as_object().unwrap().keys().collect();
    said.sort();
    assert_eq!(
        said,
        [
            "attempts",
            "created_at",
            "entity",
            "id",
            "reason",
            "record_id",
            "sent_at",
            "state",
            "template"
        ],
        "the log says who a message was for, or what it said"
    );
    let all = j.to_string();
    for private in ["private words", "+15550100", &w.tutor.to_string()] {
        assert!(!all.contains(private), "{private} is in the log: {all}");
    }
    let (st, j) = w.call("GET", log, w.tutor, None).await;
    assert_eq!(st, 403, "A TUTOR READ THE DELIVERY LOG: {j}");
    let (_, theirs) = w.call("GET", log, w.other, None).await;
    assert_eq!(theirs, json!({ "items": [], "more": false }));
    // A kind that sends to nobody has no log.
    let (st, j) = w
        .call(
            "GET",
            "/v1/settings/connections/crm/deliveries",
            w.admin,
            None,
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("connection.no_log")),
        "A KIND WITHOUT RECIPIENTS ANSWERED A LOG: {j}"
    );
    // At most `connections.log_max` (50), and it says there are more.
    w.rows(60, w.s_here, "sent", 5, json!(null)).await;
    w.db.exec("UPDATE deliveries SET channel = 'sms'").await;
    let (_, j) = w.call("GET", log, w.here, None).await;
    assert_eq!(
        (records(&j).len(), &j["more"]),
        (50, &json!(true)),
        "THE LOG IS NOT BOUNDED"
    );
    w.done().await;
}
