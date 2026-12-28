//! A person's own activity feed (k-person-history, G-TRI-ACTFED-1; `GET /v1/me/activity`): the sessions they gave and the
//! reports they handed in, newest first, theirs alone. Real database, real HTTP router, controlled clock.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid, Value};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// An agency with one school, its coordinator and a school year.
struct Agency {
    tenant: TenantId,
    site: Uuid,
    staff: String,
}

struct W {
    db: TestDb,
    s: Shared,
    a: Agency,
    b: Agency,
}

async fn world() -> Option<W> {
    let m = manifest::tutoring();
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s: Shared = Arc::new(AppState {
        kernel: Arc::new(
            server::edge::widest_rates(m)
                .into_iter()
                .fold(db.kernel_on(clock.clone(), m), |k, (key, v)| {
                    k.with_platform_setting(key, v).unwrap()
                }),
        ),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let a = agency(&db, &s).await;
    let b = agency(&db, &s).await;
    Some(W { db, s, a, b })
}

async fn agency(db: &TestDb, s: &Shared) -> Agency {
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site, staff) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (site, Some(net))]).await;
    for role in ["coordinator", "test_admin"] {
        db.bootstrap_member(tenant, ActorId(staff), net, role, &[net])
            .await;
    }
    let staff = s.auth.issue(tenant, ActorId(staff), 3600).unwrap();
    let post = |path, b| send(s, "POST", path, &staff, Some(b));
    let (st, j) = post("/test/clock", json!({ "set": "2027-01-02T10:00:00Z" })).await;
    assert_eq!(st, 200, "{j}");
    let (st, j) = post(
        "/v1/periods",
        json!({ "org_unit_id": site, "kind": "school_year", "name": "2026-2027", "starts_on": "2026-09-01",
            "ends_on": "2027-06-30", "time_zone": "Europe/Paris", "closed_days": [] }),
    )
    .await;
    assert_eq!(st, 201, "{j}");
    Agency {
        tenant,
        site,
        staff,
    }
}

async fn send(s: &Shared, method: &str, path: &str, tok: &str, body: Option<J>) -> (u16, J) {
    send_for(s, method, path, tok, None, body).await
}

/// `send`, acting for `subject` when one is given (the `x-acting-for` header).
async fn send_for(
    s: &Shared,
    method: &str,
    path: &str,
    tok: &str,
    subject: Option<Uuid>,
    body: Option<J>,
) -> (u16, J) {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(subject) = subject {
        req = req.header("x-acting-for", subject.to_string());
    }
    let req = req
        .header("authorization", format!("Bearer {tok}"))
        .header("content-type", "application/json")
        .body(body.map_or(Body::empty(), |j| Body::from(j.to_string())))
        .unwrap();
    let resp = app(s.clone()).oneshot(req).await.unwrap();
    let st = resp.status().as_u16();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
}

fn id(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

impl W {
    async fn ok(&self, a: &Agency, method: &str, path: &str, body: Option<J>) -> J {
        let (st, j) = send(&self.s, method, path, &a.staff, body).await;
        assert!((200..300).contains(&st), "{method} {path}: {st} {j}");
        j
    }

    async fn people(&self, a: &Agency) -> (Uuid, Uuid) {
        let at = Some(json!({ "site": a.site }));
        let t = self
            .ok(a, "POST", "/test/scenarios/provider_ready", at.clone())
            .await;
        let f = self
            .ok(a, "POST", "/test/scenarios/family_with_child", at)
            .await;
        (id(&t["tutor"]), id(&f["child"]))
    }

    async fn set(&self, a: &Agency, key: &str, value: J) {
        self.db
            .exec(&format!(
                "DELETE FROM config_values WHERE tenant_id = '{0}' AND key = '{key}';
                 INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{0}', '{1}', '{key}', '{value}')",
                a.tenant.0,
                Uuid::now_v7()
            ))
            .await;
    }

    /// A session of `tutor` with `child` on `day` of January at 16:00, now in `state`.
    async fn session(&self, a: &Agency, who: (Uuid, Uuid), day: u8, state: &str) -> Uuid {
        let b = json!({ "site_id": a.site, "provider_id": who.0, "beneficiary_id": who.1, "title": format!("Day {day}"),
            "starts_at": format!("2027-01-{day:02}T16:00:00Z"), "ends_at": format!("2027-01-{day:02}T17:00:00Z"),
            "delivery_mode": "in_person" });
        let o = id(&self.ok(a, "POST", "/v1/occurrences", Some(b)).await["id"]);
        self.db
            .exec(&format!(
                "UPDATE occurrences SET status = '{state}' WHERE id = '{o}'"
            ))
            .await;
        o
    }

    /// `author`'s part of the report on the session, in `state`, handed in at `at`.
    async fn report(
        &self,
        a: &Agency,
        o: Uuid,
        author: (Uuid, Uuid),
        state: &str,
        at: &str,
    ) -> Uuid {
        let n = Uuid::now_v7();
        self.db
            .exec(&format!(
                "INSERT INTO report_sections (tenant_id, id, report_id, occurrence_id, site_id, author_id,
                   beneficiary_id, role, status, due_at, submitted_at)
                 VALUES ('{}', '{n}', '{}', '{o}', '{}', '{}', '{}', 'provider', '{state}', '{at}', '{at}')",
                a.tenant.0,
                Uuid::now_v7(),
                a.site,
                author.0,
                author.1
            ))
            .await;
        n
    }

    /// `who` is on the roster of `o` in `role`.
    async fn on_roster(&self, a: &Agency, o: Uuid, who: Uuid, role: &str) {
        self.db
            .exec(&format!(
                "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role)
                 VALUES ('{}', '{}', '{o}', '{}', '{who}', '{role}')",
                a.tenant.0,
                Uuid::now_v7(),
                a.site
            ))
            .await;
    }

    async fn feed(&self, a: &Agency, who: Uuid, q: &str) -> (u16, J) {
        let tok = self.s.auth.issue(a.tenant, ActorId(who), 3600).unwrap();
        send(&self.s, "GET", &format!("/v1/me/activity{q}"), &tok, None).await
    }

    /// The feed's entries as (kind, id of the session).
    async fn entries(&self, a: &Agency, who: Uuid, q: &str) -> Vec<(String, Uuid)> {
        let (st, j) = self.feed(a, who, q).await;
        assert_eq!(st, 200, "{j}");
        let items = j["items"].as_array().unwrap().iter();
        items
            .map(|i| {
                (
                    i["kind"].as_str().unwrap().to_string(),
                    id(&i.get("about").unwrap_or(i)["id"]),
                )
            })
            .collect()
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

const GIVEN: &str = "session_given";
const HANDED: &str = "report_handed_in";

fn e(kind: &str, o: Uuid) -> (String, Uuid) {
    (kind.to_string(), o)
}

/// Sessions held, whoever came, and reports handed in, merged by date. Not there: what is planned, cancelled or put
/// away, a report not handed in, a session the person was taken off, one they attended, and whatever another did.
#[tokio::test]
async fn a_person_reads_what_they_did_newest_first() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (one, two) = (w.people(a).await, w.people(a).await);
    let mut held = vec![];
    for (day, state) in [
        (4, "done"),
        (5, "beneficiary_absent"),
        (6, "provider_absent"),
        (7, "missed"),
        (8, "planned"),
        (11, "in_progress"),
        (12, "cancelled"),
        (13, "archived"),
    ] {
        held.push(w.session(a, one, day, state).await);
    }
    let theirs = w.session(a, two, 5, "done").await;
    w.report(a, held[0], one, "submitted", "2027-01-05T20:00:00Z")
        .await;
    w.report(a, held[1], one, "validated", "2027-01-05T09:00:00Z")
        .await;
    w.report(a, held[2], one, "draft", "2027-01-07T09:00:00Z")
        .await;
    w.report(a, theirs, two, "submitted", "2027-01-08T09:00:00Z")
        .await;
    let all = [
        e(GIVEN, held[3]),
        e(GIVEN, held[2]),
        e(HANDED, held[0]),
        e(GIVEN, held[1]),
        e(HANDED, held[1]),
        e(GIVEN, held[0]),
    ];
    let got = w.entries(a, one.0, "").await;
    let has = |o: Uuid| got.iter().any(|x| x.1 == o);
    assert!(!has(theirs), "ANOTHER'S TOO: {got:?}");
    assert!(
        !held[4..].iter().any(|o| has(*o)),
        "STILL PLANNED, CANCELLED OR PUT AWAY: {got:?}"
    );
    assert_eq!(got, all, "NOT WHAT THEY DID, NEWEST FIRST");
    let (_, j) = w.feed(a, one.0, "?limit=1").await;
    let i = &j["items"][0];
    assert_eq!(
        (&i["at"], &i["entity"], &i["fields"]["title"]),
        (
            &json!("2027-01-07T16:00:00Z"),
            &json!("occurrence"),
            &json!("Day 7")
        ),
        "THE NEWEST ONE: {j}"
    );
    assert_eq!(w.entries(a, one.0, "?limit=3").await, all[..3]);
    // Theirs alone: the other tutor's own, nobody else's; a pupil gave none, staff who see every session did none.
    assert_eq!(
        w.entries(a, two.0, "").await,
        [e(HANDED, theirs), e(GIVEN, theirs)],
        "ANOTHER TUTOR'S"
    );
    assert_eq!(
        w.entries(a, one.1, "").await,
        [],
        "THE PUPIL OF THE SESSIONS"
    );
    let (st, j) = send(&w.s, "GET", "/v1/me/activity", &a.staff, None).await;
    assert_eq!(
        (st, &j["items"]),
        (200, &json!([])),
        "STAFF SEE THEIR OWN ONLY"
    );
    let (_, j) = w.feed(a, two.0, "?limit=1").await;
    let about = &j["items"][0]["about"];
    assert_eq!(
        (&about["entity"], &about["fields"]),
        (
            &json!("occurrence"),
            &json!({ "title": "Day 5", "starts_at": "2027-01-05T16:00:00Z" })
        ),
        "THE SESSION OF A REPORT: {j}"
    );
    // The same person in another agency has nothing there.
    let tok = w.s.auth.issue(w.b.tenant, ActorId(one.0), 3600).unwrap();
    let (st, j) = send(&w.s, "GET", "/v1/me/activity", &tok, None).await;
    assert!(
        st == 403 || j["items"] == json!([]),
        "ANOTHER AGENCY: {st} {j}"
    );
    w.done().await;
}

/// Beside its main tutor, another gives a session through its roster, until they are taken off it. Its main tutor on the
/// roster too has it once, whatever its start; whoever only watched, or sees every roster, gave nothing.
#[tokio::test]
async fn the_givers_of_a_session_are_its_main_tutor_and_its_rosters() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let who = w.people(a).await;
    let (other, watching) = (w.people(a).await.0, w.people(a).await.0);
    let o = w.session(a, who, 4, "done").await;
    w.db.exec("UPDATE occurrences SET starts_at = starts_at + interval '500 milliseconds'")
        .await;
    w.on_roster(a, o, other, "provider").await;
    w.on_roster(a, o, who.0, "provider").await;
    w.on_roster(a, o, watching, "observer").await;
    let given = [e(GIVEN, o)];
    assert_eq!(w.entries(a, who.0, "").await, given, "FOUND TWICE");
    assert_eq!(
        w.entries(a, other, "").await,
        given,
        "BESIDE THE MAIN TUTOR"
    );
    assert_eq!(w.entries(a, watching, "").await, [], "WHO ONLY WATCHED");
    let (st, j) = send(&w.s, "GET", "/v1/me/activity", &a.staff, None).await;
    assert_eq!((st, &j["items"]), (200, &json!([])), "WHO SEES THE ROSTER");
    // Staff of the school too, they still see the session.
    w.db.bootstrap_member(a.tenant, ActorId(other), a.site, "coordinator", &[a.site])
        .await;
    w.db.exec("UPDATE participations SET status = 'removed'")
        .await;
    assert_eq!(w.entries(a, other, "").await, [], "TAKEN OFF IT");
    w.done().await;
}

/// Records of one date keep one order whatever the number asked for; one without a date hides none; a session the
/// author may not see is not told of, nor is anything of a module the agency has not.
#[tokio::test]
async fn a_feed_is_whole_at_every_length() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (who, two) = (w.people(a).await, w.people(a).await);
    let mut held = vec![];
    for day in [4, 5, 6] {
        held.push(w.session(a, who, day, "done").await);
    }
    w.on_roster(a, held[1], who.0, "provider").await;
    w.db.exec("UPDATE occurrences SET starts_at = '2027-01-04T16:00:00Z'")
        .await;
    let all = w.entries(a, who.0, "").await;
    assert_eq!(all.len(), 3);
    for n in 1..=3 {
        let got = w.entries(a, who.0, &format!("?limit={n}")).await;
        assert_eq!(got, all[..n], "THE START OF THE LONGER ONE");
    }
    w.report(a, held[0], who, "submitted", "2027-01-06T09:00:00Z")
        .await;
    let undated = w
        .report(a, held[1], who, "submitted", "2027-01-07T09:00:00Z")
        .await;
    w.db.exec(&format!(
        "UPDATE report_sections SET submitted_at = NULL WHERE id = '{undated}'"
    ))
    .await;
    let (st, j) = w.feed(a, who.0, "?limit=1").await;
    assert_eq!(
        (st, &j["items"][0]["about"]["id"]),
        (200, &json!(held[0])),
        "ONE WITHOUT A DATE: {j}"
    );
    w.report(a, held[2], two, "submitted", "2027-01-08T09:00:00Z")
        .await;
    let (_, j) = w.feed(a, two.0, "").await;
    let i = &j["items"][0];
    assert_eq!(
        (&i["kind"], &i["about"]),
        (&json!(HANDED), &J::Null),
        "A SESSION THEY DO NOT SEE: {j}"
    );
    w.set(a, "modules.enabled", json!(["scheduling", "roster"]))
        .await;
    let (st, j) = w.feed(a, who.0, "").await;
    let n = j["items"].as_array().map(Vec::len);
    assert_eq!((st, n), (200, Some(3)), "A MODULE SWITCHED OFF: {j}");
    w.done().await;
}

/// What the feed asks of a list: the rows alone, holding what it named; the rest is left out, or reads as hidden.
#[tokio::test]
async fn a_list_reads_only_the_columns_asked_for() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let who = w.people(a).await;
    let o = w.session(a, who, 4, "done").await;
    w.report(a, o, who, "submitted", "2027-01-05T09:00:00Z")
        .await;
    let ctx = kernel_api::RequestCtx::user(a.tenant, ActorId(who.0));
    let read = async |table: &str, only: Option<&str>| {
        let b = kernel::Browse {
            only: only.map(|f| [f.to_string()].into()),
            ..Default::default()
        };
        w.s.kernel.browse(&ctx, table, b).await.unwrap()
    };
    let whole = read("report_sections", None).await;
    let author = Some(&Value::Uuid(who.0));
    assert_eq!(whole.rows[0].get("author_id"), author);
    let some = read("report_sections", Some("author_id")).await;
    assert_eq!(some.rows[0].get("author_id"), author);
    let some = read("report_sections", Some("status")).await;
    let row = &some.rows[0];
    assert_eq!(
        (row.get("author_id"), row.get("occurrence_title")),
        (Some(&Value::Null), Some(&Value::Null)),
        "A FIELD NOBODY ASKED FOR"
    );
    let some = read("occurrences", Some("site_label")).await;
    let row = &some.rows[0];
    assert!(row.contains_key("site_label"));
    assert!(
        !row.contains_key("provider_label"),
        "ANOTHER RECORD'S FIELD NOBODY ASKED FOR"
    );
    assert!(!row.contains_key("head_count"), "A COUNT NOBODY ASKED FOR");
    assert!(some.permits.is_empty() && !whole.permits.is_empty());
    // Theirs, and still only what they may see: a part of a report that staff deleted is not there.
    w.report(a, o, who, "deleted", "2027-01-06T09:00:00Z").await;
    let b = kernel::Browse {
        own_by: Some("author".into()),
        ..Default::default()
    };
    let own = w.s.kernel.browse(&ctx, "report_sections", b).await.unwrap();
    assert_eq!(own.rows.len(), 1, "THEIRS, BUT NOT TO BE SEEN");
    w.done().await;
}

/// Each tutor of a joint session has a session of their own within it: they see that one, the lead no second one.
#[tokio::test]
async fn a_joint_session_shows_once_to_each_tutor() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (lead, second) = (w.people(a).await, w.people(a).await);
    let body = |who: (Uuid, Uuid), more: J| {
        let mut b = json!({ "site_id": a.site, "provider_id": who.0, "beneficiary_id": who.1, "title": "Science day",
            "starts_at": "2027-01-04T16:00:00Z", "ends_at": "2027-01-04T17:00:00Z", "delivery_mode": "in_person" });
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        Some(b)
    };
    let whole = body(lead, json!({ "kind": "joint" }));
    let whole = id(&w.ok(a, "POST", "/v1/occurrences", whole).await["id"]);
    let mut own = vec![];
    for who in [lead, second] {
        let b = body(who, json!({ "parent_id": whole }));
        own.push(id(&w.ok(a, "POST", "/v1/occurrences", b).await["id"]));
    }
    w.db.exec("UPDATE occurrences SET status = 'done'").await;
    let got = w.entries(a, lead.0, "").await;
    assert_eq!(got, [e(GIVEN, own[0])], "THE SHARED SESSION TOO");
    w.on_roster(a, whole, second.0, "provider").await;
    let got = w.entries(a, second.0, "").await;
    assert_eq!(got, [e(GIVEN, own[1])], "ON THE SHARED ROSTER");
    w.done().await;
}

/// Nobody opens the feed of the person they act for.
#[tokio::test]
async fn acting_for_someone_opens_no_feed() {
    let Some(w) = world().await else { return };
    let (tutor, child) = w.people(&w.a).await;
    w.session(&w.a, (tutor, child), 4, "done").await;
    let parent = Uuid::new_v4();
    w.db.add_guardian(w.a.tenant, ActorId(parent), w.a.site, &[child])
        .await;
    let tok = w.s.auth.issue(w.a.tenant, ActorId(parent), 3600).unwrap();
    let own = send(&w.s, "GET", "/v1/me/activity", &tok, None).await;
    assert_eq!((own.0, &own.1["items"]), (200, &json!([])));
    let (st, j) = send_for(&w.s, "GET", "/v1/me/activity", &tok, Some(child), None).await;
    assert_eq!(st, 403, "ACTING FOR SOMEONE: {j}");
    w.done().await;
}

/// The agency says which kinds show and how many entries a page gets unasked; a request asks for 1 to the largest.
#[tokio::test]
async fn an_agency_chooses_what_a_feed_shows() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let who = w.people(a).await;
    let (x, y) = (
        w.session(a, who, 4, "done").await,
        w.session(a, who, 5, "done").await,
    );
    w.report(a, x, who, "submitted", "2027-01-06T09:00:00Z")
        .await;
    w.set(a, "activity_feed.entries", json!(2)).await;
    assert_eq!(
        w.entries(a, who.0, "").await,
        [e(HANDED, x), e(GIVEN, y)],
        "THE AGENCY'S NUMBER"
    );
    for (kinds, want) in [
        (json!([GIVEN]), vec![e(GIVEN, y), e(GIVEN, x)]),
        (json!([HANDED]), vec![e(HANDED, x)]),
        (json!([]), vec![]),
    ] {
        w.set(a, "activity_feed.kinds", kinds.clone()).await;
        assert_eq!(
            w.entries(a, who.0, "?limit=100").await,
            want,
            "KINDS {kinds}"
        );
    }
    for (q, code) in [
        ("?limit=0", "field.too_small"),
        ("?limit=101", "field.too_large"),
        ("?limit=x", "field.wrong_type"),
        ("?person=x", "field.unknown"),
    ] {
        let (st, j) = w.feed(a, who.0, q).await;
        assert_eq!((st, &j["code"]), (422, &json!(code)), "{q}: {j}");
    }
    w.done().await;
}
