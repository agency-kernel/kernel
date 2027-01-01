//! Who plans, moves and calls off which session (k-session-planning-rights): the agency lists the roles per kind and
//! mode, under what the access policies permit. Real database, real HTTP router, controlled clock.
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

/// An agency with one school, its coordinator and a school year.
struct Agency {
    tenant: TenantId,
    site: Uuid,
    staff: String,
    period: Uuid,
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
    // The agency's admin (`admin.roles` is the manager), who coordinates the network too.
    for role in ["coordinator", "manager", "test_admin"] {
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
        period: id(&j["id"]),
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

    /// The agency's list `key`, replacing the one it had.
    async fn list(&self, a: &Agency, key: &str, entries: &[&str]) {
        let (t, i, v) = (a.tenant.0, Uuid::now_v7(), json!(entries));
        self.db
            .exec(&format!(
                "DELETE FROM config_values WHERE tenant_id = '{t}' AND key = '{key}';
                 INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{t}', '{i}', '{key}', '{v}')"
            ))
            .await;
    }

    /// A one-hour session of this kind and mode on `day` with new people: the answer and its tutor.
    async fn plan(
        &self,
        a: &Agency,
        tok: &str,
        day: &str,
        kind: &str,
        mode: &str,
    ) -> (u16, J, Uuid) {
        let (tutor, child) = self.people(a).await;
        let mut b = json!({ "site_id": a.site, "provider_id": tutor, "beneficiary_id": child, "title": "Maths",
            "starts_at": format!("{day}T10:00:00Z"), "ends_at": format!("{day}T11:00:00Z"), "kind": kind,
            "delivery_mode": mode });
        if matches!(kind, "field_event" | "meeting") {
            b["organisers"] = json!([tutor]);
        }
        let (st, j) = send(&self.s, "POST", "/v1/occurrences", tok, Some(b)).await;
        (st, j, tutor)
    }

    async fn run(&self, tok: &str, session: &J, command: &str, day: &str) -> (u16, J) {
        let inputs = match command {
            "move" => {
                json!({ "starts_at": format!("{day}T14:00:00Z"), "ends_at": format!("{day}T15:00:00Z"),
                "reason": "schedule_change" })
            }
            _ => json!({ "reason": "site_closed" }),
        };
        let path = format!(
            "/v1/commands/occurrences/{}/{command}",
            session.as_str().unwrap()
        );
        send(
            &self.s,
            "POST",
            &path,
            tok,
            Some(json!({ "inputs": inputs })),
        )
        .await
    }

    /// What the caller's list says they may do with the session.
    async fn can(&self, tok: &str, session: &J) -> (bool, bool) {
        let path = "/v1/records/occurrence?limit=100";
        let (st, j) = send(&self.s, "GET", path, tok, None).await;
        assert_eq!(st, 200, "{j}");
        let row = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == *session);
        let can = &row.unwrap_or_else(|| panic!("not listed: {j}"))["_can"];
        (can["move"] == json!(true), can["cancel"] == json!(true))
    }

    fn token(&self, a: &Agency, who: Uuid) -> String {
        self.s
            .auth
            .issue(a.tenant, ActorId(who), 86400 * 60)
            .unwrap()
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

const KINDS: [(&str, &str); 8] = [
    ("tutorial", "in_person"),
    ("tutorial", "remote"),
    ("meeting", "in_person"),
    ("meeting", "remote"),
    ("field_event", "in_person"),
    ("field_event", "remote"),
    ("joint", "in_person"),
    ("joint", "remote"),
];

/// One agency lets its coordinators plan, move and call off one kind and mode each, the other everything.
#[tokio::test]
async fn an_agency_lists_who_plans_moves_and_cancels_each_kind() {
    let Some(w) = world().await else { return };
    let mut made = vec![];
    for (i, (kind, mode)) in KINDS.iter().enumerate() {
        let day = format!("2027-02-{:02}", i + 8);
        for a in [&w.a, &w.b] {
            let (st, j, tutor) = w.plan(a, &a.staff, &day, kind, mode).await;
            assert_eq!(st, 201, "{kind} {mode}: {j}");
            if a.tenant == w.a.tenant {
                made.push((*kind, *mode, j["id"].clone(), tutor, day.clone()));
            }
        }
    }
    let one = |k: &str| format!("coordinator:{k}");
    let (plan, moved, off) = (
        one("tutorial:remote"),
        one("meeting:in_person"),
        one("joint:remote"),
    );
    w.list(&w.a, "occurrence.may_plan", &[&plan]).await;
    w.list(&w.a, "occurrence.may_move", &[&moved]).await;
    w.list(&w.a, "occurrence.may_cancel", &[&off]).await;
    for (i, (kind, mode)) in KINDS.iter().enumerate() {
        let day = format!("2027-03-{:02}", i + 8);
        let may = plan.ends_with(&format!(":{kind}:{mode}"));
        let (st, j, _) = w.plan(&w.a, &w.a.staff, &day, kind, mode).await;
        assert_eq!(
            st,
            if may { 201 } else { 403 },
            "PLANS AN UNLISTED KIND, {kind} {mode}: {j}"
        );
        let (st, j, _) = w.plan(&w.b, &w.b.staff, &day, kind, mode).await;
        assert_eq!(st, 201, "the other agency plans {kind} {mode}: {j}");
    }
    for (kind, mode, session, _, day) in &made {
        let (mv, cn) = (
            moved.ends_with(&format!(":{kind}:{mode}")),
            off.ends_with(&format!(":{kind}:{mode}")),
        );
        assert_eq!(
            w.can(&w.a.staff, session).await,
            (mv, cn),
            "THE LIST OFFERS WHAT IS REFUSED, {kind} {mode}"
        );
        let r = w.run(&w.a.staff, session, "move", day).await;
        assert_eq!(
            r.0,
            if mv { 200 } else { 403 },
            "RUNS AN UNLISTED KIND, move {kind} {mode}: {}",
            r.1
        );
        let r = w.run(&w.a.staff, session, "cancel", day).await;
        assert_eq!(
            r.0,
            if cn { 200 } else { 403 },
            "RUNS AN UNLISTED KIND, cancel {kind} {mode}: {}",
            r.1
        );
    }
    w.done().await;
}

/// A listed role does only what it could: a tutor their own sessions; and a role held elsewhere opens nothing here.
#[tokio::test]
async fn a_list_opens_nothing_the_policies_do_not() {
    let Some(w) = world().await else { return };
    let (st, j, tutor) = w
        .plan(&w.a, &w.a.staff, "2027-02-08", "tutorial", "in_person")
        .await;
    assert_eq!(st, 201, "{j}");
    let session = j["id"].clone();
    let (st, j, other) = w
        .plan(&w.a, &w.a.staff, "2027-02-09", "tutorial", "in_person")
        .await;
    assert_eq!(st, 201, "{j}");
    let theirs = j["id"].clone();
    // Tutors move, coordinators do not: whoever is both moves only the sessions they run.
    let only = ["tutor:tutorial:in_person"];
    w.list(&w.a, "occurrence.may_move", &only).await;
    w.list(&w.a, "occurrence.may_cancel", &only).await;
    w.db.bootstrap_member(
        w.a.tenant,
        ActorId(tutor),
        w.a.site,
        "coordinator",
        &[w.a.site],
    )
    .await;
    let both = w.token(&w.a, tutor);
    assert_eq!(w.can(&both, &session).await, (true, true));
    assert_eq!(
        w.can(&both, &theirs).await,
        (false, false),
        "A ROLE LENDS ITS REACH"
    );
    assert_eq!(w.run(&both, &theirs, "move", "2027-02-09").await.0, 403);
    assert_eq!(w.run(&both, &theirs, "cancel", "2027-02-09").await.0, 403);
    let r = w.run(&both, &session, "move", "2027-02-08").await;
    assert_eq!(r.0, 200, "{}", r.1);
    // Another tutor, a coordinator of another site and another agency find no such session.
    let far = Uuid::new_v4();
    let at = Uuid::new_v4();
    w.db.add_org(w.a.tenant, &[(at, None)]).await;
    w.db.bootstrap_member(w.a.tenant, ActorId(far), at, "coordinator", &[at])
        .await;
    w.list(
        &w.a,
        "occurrence.may_cancel",
        &["coordinator:tutorial:in_person"],
    )
    .await;
    for tok in [w.token(&w.a, other), w.token(&w.a, far), w.b.staff.clone()] {
        assert_eq!(w.run(&tok, &session, "cancel", "2027-02-08").await.0, 404);
    }
    w.done().await;
}

/// A series is planned, given another time and has a session called off by whom the lists name, as single sessions.
#[tokio::test]
async fn a_series_follows_the_same_lists() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (tutor, child) = w.people(a).await;
    let body = json!({ "site_id": a.site, "provider_id": tutor, "beneficiary_id": child, "period_id": a.period,
        "title": "Maths", "starts_at": "2027-02-08T10:00:00Z", "time_zone": "Europe/Paris", "duration_minutes": 60,
        "repeat": "weekly" });
    w.list(a, "occurrence.may_plan", &["coordinator:meeting:in_person"])
        .await;
    let (st, j) = send(&w.s, "POST", "/v1/series", &a.staff, Some(body.clone())).await;
    assert_eq!(st, 403, "{j}");
    w.list(
        a,
        "occurrence.may_plan",
        &["coordinator:tutorial:in_person"],
    )
    .await;
    let series = w.ok(a, "POST", "/v1/series", Some(body)).await;
    let first = series["occurrences"][0]["id"].clone();
    let path = format!("/v1/occurrences/{}/edit", first.as_str().unwrap());
    let later = json!({ "local_time": "15:00:00" });
    w.list(a, "occurrence.may_move", &["coordinator:tutorial:remote"])
        .await;
    for scope in ["this", "following", "all"] {
        let mut b = later.clone();
        b["scope"] = json!(scope);
        let (st, j) = send(&w.s, "POST", &path, &a.staff, Some(b)).await;
        assert_eq!(st, 403, "A NEW TIME BY ANOTHER PATH, {scope}: {j}");
    }
    // Its end is its time too.
    let longer = json!({ "scope": "this", "duration_minutes": 90 });
    let (st, j) = send(&w.s, "POST", &path, &a.staff, Some(longer)).await;
    assert_eq!(st, 403, "A NEW END BY ANOTHER PATH: {j}");
    // A new title is no new time.
    let b = json!({ "scope": "all", "title": "Algebra" });
    w.ok(a, "POST", &path, Some(b)).await;
    w.list(
        a,
        "occurrence.may_move",
        &["coordinator:tutorial:in_person"],
    )
    .await;
    let mut b = later;
    b["scope"] = json!("following");
    w.ok(a, "POST", &path, Some(b)).await;
    w.done().await;
}

/// The page of what each role may do says which kinds a role plans.
#[tokio::test]
async fn the_page_of_rights_says_which_kinds_a_role_plans() {
    let Some(w) = world().await else { return };
    let boss = Uuid::new_v4();
    w.db.bootstrap_member(w.a.tenant, ActorId(boss), w.a.site, "manager", &[w.a.site])
        .await;
    let tok = w.token(&w.a, boss);
    let ask = async || {
        let path = "/v1/settings/access?role=coordinator&entity=Occurrence&action=create";
        let (st, j) = send(&w.s, "GET", path, &tok, None).await;
        assert_eq!(st, 200, "{j}");
        j["items"][0].clone()
    };
    let kinds = |x: &J| -> Vec<(J, J)> {
        let of = |w: &J, f: &str| {
            let c = w
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["field"] == json!(f));
            c.map_or(J::Null, |c| c["value"].clone())
        };
        let when = x["when"].as_array().unwrap();
        when.iter()
            .map(|w| (of(w, "kind"), of(w, "delivery_mode")))
            .collect()
    };
    let every = ask().await;
    assert_eq!(kinds(&every), [(J::Null, J::Null)], "every kind: {every}");
    let two = [
        "coordinator:meeting:remote",
        "coordinator:tutorial:in_person",
    ];
    w.list(&w.a, "occurrence.may_plan", &two).await;
    let some = ask().await;
    let want = [
        (json!("meeting"), json!("remote")),
        (json!("tutorial"), json!("in_person")),
    ];
    assert_eq!(kinds(&some), want, "THE PAGE HIDES THE LIST: {some}");
    w.list(&w.a, "occurrence.may_plan", &[]).await;
    assert_eq!(ask().await["decision"], json!("never"));
    w.done().await;
}

/// A group session decides for its parts: whoever may move or call off the group does so to the parts with it, and to
/// none of them alone.
#[tokio::test]
async fn a_group_session_takes_its_parts_with_it() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (lead, child) = w.people(a).await;
    let session = async |more: J| {
        let mut b = json!({ "site_id": a.site, "provider_id": lead, "beneficiary_id": child, "title": "Homework club",
            "starts_at": "2027-02-10T10:00:00Z", "ends_at": "2027-02-10T11:00:00Z", "delivery_mode": "in_person" });
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        w.ok(a, "POST", "/v1/occurrences", Some(b)).await["id"].clone()
    };
    let group = session(json!({ "kind": "joint" })).await;
    let part = session(json!({ "parent_id": group })).await;
    let read = async |s: &J| {
        let path = format!("/v1/records/occurrence/{}", s.as_str().unwrap());
        w.ok(a, "GET", &path, None).await
    };
    let joint = ["coordinator:joint:in_person"];
    w.list(a, "occurrence.may_move", &joint).await;
    w.list(a, "occurrence.may_cancel", &joint).await;
    assert_eq!(w.can(&a.staff, &group).await, (true, true));
    assert_eq!(w.can(&a.staff, &part).await, (false, false));
    let alone = async |day: &str| {
        for command in ["move", "cancel"] {
            let (st, j) = w.run(&a.staff, &part, command, day).await;
            assert_eq!(st, 403, "A PART GOES ALONE, {command}: {j}");
        }
    };
    alone("2027-02-11").await;
    let (st, j) = w.run(&a.staff, &group, "move", "2027-02-11").await;
    assert_eq!(st, 200, "THE GROUP LEAVES ITS PARTS, move: {j}");
    let at = |j: J| j["starts_at"].as_str().unwrap()[..16].to_string();
    assert_eq!(at(read(&part).await), "2027-02-11T14:00");
    // What the group was let do does not stay open.
    alone("2027-02-12").await;
    let (st, j) = w.run(&a.staff, &group, "cancel", "").await;
    assert_eq!(st, 200, "THE GROUP LEAVES ITS PARTS, cancel: {j}");
    assert_eq!(read(&part).await["status"], json!("cancelled"));
    // The lists of another kind still refuse the group itself.
    let group = session(json!({ "kind": "joint" })).await;
    session(json!({ "parent_id": group })).await;
    w.list(
        a,
        "occurrence.may_move",
        &["coordinator:tutorial:in_person"],
    )
    .await;
    let (st, j) = w.run(&a.staff, &group, "move", "2027-02-12").await;
    assert_eq!(st, 403, "{j}");
    w.done().await;
}

/// Who plans nothing any more still edits the details of a session there is, and adds time to one under way: neither is
/// planning or a move.
#[tokio::test]
async fn the_lists_take_nothing_but_the_acts_they_name() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (st, j, tutor) = w
        .plan(a, &a.staff, "2027-02-08", "tutorial", "in_person")
        .await;
    assert_eq!(st, 201, "{j}");
    let session = j["id"].as_str().unwrap().to_string();
    let staff =
        w.s.auth
            .verify_dev(Some(&format!("Bearer {}", a.staff)), None);
    let staff = staff.unwrap();
    assert!(w.s.kernel.may_create(&staff, "occurrences").await.unwrap());
    for key in ["may_plan", "may_move", "may_cancel"] {
        w.list(a, &format!("occurrence.{key}"), &[]).await;
    }
    assert!(
        !w.s.kernel.may_create(&staff, "occurrences").await.unwrap(),
        "PLANS WITH AN EMPTY LIST"
    );
    let path = format!("/v1/occurrences/{session}/edit");
    let b = json!({ "scope": "this", "max_participants": 5 });
    let (st, j) = send(&w.s, "POST", &path, &a.staff, Some(b)).await;
    assert_eq!(st, 200, "THE LIST TAKES THE DETAILS: {j}");
    w.db.exec(&format!(
        "UPDATE occurrences SET status = 'in_progress' WHERE id = '{session}'"
    ))
    .await;
    let clock = json!({ "set": "2027-02-08T10:55:00Z" });
    let tok = w.token(a, tutor);
    let (st, j) = send(&w.s, "POST", "/test/clock", &a.staff, Some(clock)).await;
    assert_eq!(st, 200, "{j}");
    let path = format!("/v1/commands/occurrences/{session}/add_time");
    let (st, j) = send(&w.s, "POST", &path, &tok, Some(json!({ "inputs": {} }))).await;
    assert_eq!(st, 200, "THE LIST TAKES ADDED TIME: {j}");
    w.done().await;
}

/// An agency whose own policies let another role plan has to list that role too, and can; the list alone opens nothing.
#[tokio::test]
async fn an_agency_with_its_own_policies_lists_the_role_they_name() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let boss = Uuid::new_v4();
    w.db.bootstrap_member(
        a.tenant,
        ActorId(boss),
        a.site,
        "remote_coordinator",
        &[a.site],
    )
    .await;
    let boss = w.token(a, boss);
    let entry = ["remote_coordinator:tutorial:in_person"];
    w.list(a, "occurrence.may_plan", &entry).await;
    let (st, j, _) = w
        .plan(a, &boss, "2027-02-08", "tutorial", "in_person")
        .await;
    assert_eq!(st, 403, "A LIST OPENS THE POLICIES: {j}");
    let own = format!(
        "{}\n@id(\"own-remote-plan\") permit (principal in Role::\"remote_coordinator\", action in [Action::\"create\", \
         Action::\"view\"], resource is Occurrence) when {{ resource.tenant == principal.tenant }};\n\
         @id(\"own-remote-place\") permit (principal in Role::\"remote_coordinator\", action == Action::\"create\", \
         resource is Participation) when {{ resource.tenant == principal.tenant }};",
        w.s.manifest.policies
    );
    let staff =
        w.s.auth
            .verify_dev(Some(&format!("Bearer {}", a.staff)), None);
    let staff = staff.unwrap();
    w.s.kernel.publish_policies(&staff, &own).await.unwrap();
    let (st, j, _) = w
        .plan(a, &boss, "2027-02-08", "tutorial", "in_person")
        .await;
    assert_eq!(st, 201, "THE LIST CANNOT NAME WHOM THE POLICIES LET: {j}");
    w.list(
        a,
        "occurrence.may_plan",
        &["coordinator:tutorial:in_person"],
    )
    .await;
    let (st, j, _) = w
        .plan(a, &boss, "2027-02-09", "tutorial", "in_person")
        .await;
    assert_eq!(st, 403, "AN UNLISTED ROLE PLANS: {j}");
    w.done().await;
}

/// What `role` may do, once its agency lists it: a session of each kind, by the row of [`KINDS`] and the day.
struct Tried {
    plan: u16,
    moved: u16,
    off: u16,
    can: (bool, bool),
}

impl W {
    /// Plans a session of each kind as `tok`, and moves and calls off one the staff planned; two weeks from `month`.
    async fn try_all(&self, tok: &str, month: &str) -> Vec<Tried> {
        let a = &self.a;
        let mut out = vec![];
        for (i, (kind, mode)) in KINDS.iter().enumerate() {
            let day = format!("{month}-{:02}", i + 1);
            let (st, held, _) = self.plan(a, &a.staff, &day, kind, mode).await;
            assert_eq!(st, 201, "{held}");
            let can = self.can(tok, &held["id"]).await;
            let (plan, _, _) = self.plan(a, tok, &day, kind, mode).await;
            let moved = self.run(tok, &held["id"], "move", &day).await.0;
            let off = self.run(tok, &held["id"], "cancel", &day).await.0;
            out.push(Tried {
                plan,
                moved,
                off,
                can,
            });
        }
        out
    }

    /// Names `role` for every kind of these modes on the three lists.
    async fn name(&self, role: &str, modes: &[&str]) {
        let on = KINDS.iter().filter(|(_, m)| modes.contains(m));
        let entries: Vec<String> = on.map(|(k, m)| format!("{role}:{k}:{m}")).collect();
        let entries: Vec<&str> = entries.iter().map(String::as_str).collect();
        for key in ["may_plan", "may_move", "may_cancel"] {
            self.list(&self.a, &format!("occurrence.{key}"), &entries)
                .await;
        }
        // The staff who set each session up keep planning.
        let mut plan: Vec<String> = KINDS
            .iter()
            .map(|(k, m)| format!("coordinator:{k}:{m}"))
            .collect();
        plan.extend(entries.iter().map(|e| e.to_string()));
        let plan: Vec<&str> = plan.iter().map(String::as_str).collect();
        self.list(&self.a, "occurrence.may_plan", &plan).await;
    }

    async fn member(&self, role: &str, scope: Uuid) -> String {
        let who = Uuid::new_v4();
        let at = self.a.site;
        self.db
            .bootstrap_member(self.a.tenant, ActorId(who), at, role, &[scope])
            .await;
        self.token(&self.a, who)
    }
}

/// A manager plans, moves and calls off what the agency lists them for, nothing before, and changes nothing else of a
/// session.
#[tokio::test]
async fn a_manager_plans_only_what_the_agency_lists() {
    let Some(w) = world().await else { return };
    let boss = w.member("manager", w.a.site).await;
    for (t, (kind, mode)) in w.try_all(&boss, "2027-02").await.iter().zip(KINDS) {
        let got = (t.plan, t.moved, t.off, t.can);
        assert_eq!(
            got,
            (403, 403, 403, (false, false)),
            "BEFORE ANY LIST, {kind} {mode}"
        );
    }
    w.name("manager", &["in_person", "remote"]).await;
    for (t, (kind, mode)) in w.try_all(&boss, "2027-03").await.iter().zip(KINDS) {
        let got = (t.plan, t.moved, t.off, t.can);
        assert_eq!(
            got,
            (201, 200, 200, (true, true)),
            "A MANAGER ON THE LISTS, {kind} {mode}"
        );
    }
    // A series, its new time from one session on, and its last day.
    let (tutor, child) = w.people(&w.a).await;
    let series = json!({ "site_id": w.a.site, "provider_id": tutor, "beneficiary_id": child, "period_id": w.a.period,
        "title": "Maths", "starts_at": "2027-04-05T10:00:00Z", "time_zone": "Europe/Paris", "duration_minutes": 60,
        "repeat": "weekly", "until_on": "2027-05-03" });
    let (st, j) = send(&w.s, "POST", "/v1/series", &boss, Some(series)).await;
    assert_eq!(st, 201, "{j}");
    let held = |i: usize| j["occurrences"][i]["id"].as_str().unwrap().to_string();
    let edit = |i: usize, b: J| {
        let path = format!("/v1/occurrences/{}/edit", held(i));
        let (s, boss) = (&w.s, &boss);
        async move { send(s, "POST", &path, boss, Some(b)).await }
    };
    for (i, scope) in [(0, "this"), (1, "all"), (2, "following")] {
        let (st, j) = edit(i, json!({ "scope": scope, "local_time": "15:00:00" })).await;
        assert_eq!(st, 200, "{scope}: {j}");
        let (st, j) = edit(i, json!({ "scope": scope, "title": "Algebra" })).await;
        assert_eq!(st, 403, "A MANAGER RENAMES A SESSION, {scope}: {j}");
    }
    // Neither its people, nor another command.
    let (other, _) = w.people(&w.a).await;
    let path = format!("/v1/occurrences/{}/participants", held(3));
    let b = json!({ "party_id": other, "role": "organiser" });
    let (st, j) = send(&w.s, "POST", &path, &boss, Some(b.clone())).await;
    assert_eq!(st, 403, "PEOPLE ADDED LATER: {j}");
    let (st, j) = send(&w.s, "POST", &path, &w.a.staff, Some(b)).await;
    assert_eq!(st, 201, "{j}");
    let (st, done, _) = w
        .plan(&w.a, &w.a.staff, "2027-05-20", "tutorial", "remote")
        .await;
    assert_eq!(st, 201, "{done}");
    let done = done["id"].as_str().unwrap();
    w.db.exec(&format!(
        "UPDATE occurrences SET status = 'done' WHERE id = '{done}'"
    ))
    .await;
    let path = format!("/v1/commands/occurrences/{done}/confirm_held");
    let b = json!({ "inputs": {} });
    let (st, j) = send(&w.s, "POST", &path, &boss, Some(b.clone())).await;
    assert_eq!(st, 403, "ANOTHER COMMAND: {j}");
    let (st, j) = send(&w.s, "POST", &path, &w.a.staff, Some(b)).await;
    assert_eq!(st, 200, "{j}");
    // A manager of another site, on the same lists.
    let other = Uuid::new_v4();
    w.db.add_org(w.a.tenant, &[(other, None)]).await;
    let far = w.member("manager", other).await;
    for t in w.try_all(&far, "2027-06").await {
        assert_eq!(
            (t.plan, t.moved, t.off, t.can),
            (403, 403, 403, (false, false)),
            "A MANAGER OF ANOTHER SITE"
        );
    }
    w.done().await;
}

/// A remote coordinator plans remote sessions and series where the agency lists them, and never one in person.
#[tokio::test]
async fn a_remote_coordinator_plans_remote_sessions_only() {
    let Some(w) = world().await else { return };
    let far = w.member("remote_coordinator", w.a.site).await;
    for (t, (kind, mode)) in w.try_all_remote(&far, "2027-02").await.iter().zip(REMOTE) {
        assert_eq!((t.0, t.1), (403, 200), "BEFORE ANY LIST, {kind} {mode}");
    }
    w.name("remote_coordinator", &["remote"]).await;
    for (t, (kind, mode)) in w.try_all_remote(&far, "2027-03").await.iter().zip(REMOTE) {
        assert_eq!(
            (t.0, t.1),
            (201, 200),
            "A REMOTE COORDINATOR ON THE LISTS, {kind} {mode}"
        );
    }
    let (st, j, _) = w
        .plan(&w.a, &far, "2027-04-01", "tutorial", "in_person")
        .await;
    assert_eq!(st, 403, "A SESSION IN PERSON: {j}");
    let (tutor, child) = w.people(&w.a).await;
    for (mode, want) in [("in_person", 403), ("remote", 201)] {
        let b = json!({ "site_id": w.a.site, "provider_id": tutor, "beneficiary_id": child, "period_id": w.a.period,
            "title": "Maths", "starts_at": "2027-04-05T10:00:00Z", "time_zone": "Europe/Paris",
            "duration_minutes": 60, "repeat": "weekly", "until_on": "2027-05-03", "delivery_mode": mode });
        let (st, j) = send(&w.s, "POST", "/v1/series", &far, Some(b)).await;
        assert_eq!(st, want, "A SERIES {mode}: {j}");
        if st == 201 {
            let one = j["occurrences"][0]["id"].as_str().unwrap();
            let (other, _) = w.people(&w.a).await;
            let path = format!("/v1/occurrences/{one}/participants");
            let b = json!({ "party_id": other, "role": "organiser" });
            let (st, j) = send(&w.s, "POST", &path, &far, Some(b)).await;
            assert_eq!(st, 403, "PEOPLE ADDED LATER: {j}");
        }
    }
    w.done().await;
}

const REMOTE: [(&str, &str); 4] = [
    ("tutorial", "remote"),
    ("meeting", "remote"),
    ("field_event", "remote"),
    ("joint", "remote"),
];

impl W {
    /// Plans a remote session of each kind as `tok`, and moves one the staff planned.
    async fn try_all_remote(&self, tok: &str, month: &str) -> Vec<(u16, u16)> {
        let mut out = vec![];
        for (i, (kind, mode)) in REMOTE.iter().enumerate() {
            let day = format!("{month}-{:02}", i + 1);
            let (st, held, _) = self.plan(&self.a, &self.a.staff, &day, kind, mode).await;
            assert_eq!(st, 201, "{held}");
            let (plan, _, _) = self.plan(&self.a, tok, &day, kind, mode).await;
            out.push((plan, self.run(tok, &held["id"], "move", &day).await.0));
        }
        out
    }
}

/// A remote coordinator finds the remote series, and no other.
#[tokio::test]
async fn a_remote_coordinator_reads_remote_series_only() {
    let Some(w) = world().await else { return };
    let far = w.member("remote_coordinator", w.a.site).await;
    let (tutor, child) = w.people(&w.a).await;
    for (mode, hour, want) in [("in_person", 10, 404), ("remote", 14, 200)] {
        let b = json!({ "site_id": w.a.site, "provider_id": tutor, "beneficiary_id": child, "period_id": w.a.period,
            "title": "Maths", "starts_at": format!("2027-04-05T{hour}:00:00Z"), "time_zone": "Europe/Paris",
            "duration_minutes": 60, "repeat": "weekly", "until_on": "2027-04-19", "delivery_mode": mode });
        let made = w.ok(&w.a, "POST", "/v1/series", Some(b)).await;
        let path = format!("/v1/series/{}", made["series"]["id"].as_str().unwrap());
        let (st, j) = send(&w.s, "GET", &path, &far, None).await;
        assert_eq!(st, want, "A SERIES IN PERSON IS READ, {mode}: {j}");
        let (st, _) = send(&w.s, "GET", &path, &w.b.staff, None).await;
        assert_eq!(st, 404, "another agency");
    }
    w.done().await;
}

impl W {
    /// Lists the staff for every kind, and `more`, on one of the three lists.
    async fn also(&self, key: &str, more: &[&str]) {
        let mut all: Vec<String> = KINDS
            .iter()
            .map(|(k, m)| format!("coordinator:{k}:{m}"))
            .collect();
        all.extend(more.iter().map(|e| e.to_string()));
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        self.list(&self.a, &format!("occurrence.{key}"), &all).await;
    }

    /// Six weekly sessions the staff planned from 5 April 2027 at `hour`: the series and the ids of its sessions.
    async fn weekly(&self, mode: &str, hour: u32) -> (String, Vec<String>) {
        let (tutor, child) = self.people(&self.a).await;
        let b = json!({ "site_id": self.a.site, "provider_id": tutor, "beneficiary_id": child,
            "period_id": self.a.period, "title": "Maths", "starts_at": format!("2027-04-05T{hour:02}:00:00Z"),
            "time_zone": "Europe/Paris", "duration_minutes": 60, "repeat": "weekly", "until_on": "2027-05-10",
            "delivery_mode": mode });
        let j = self.ok(&self.a, "POST", "/v1/series", Some(b)).await;
        let all = j["occurrences"].as_array().unwrap().iter();
        let ids = all.map(|o| o["id"].as_str().unwrap().to_string()).collect();
        (j["series"]["id"].as_str().unwrap().to_string(), ids)
    }

    async fn edit(&self, tok: &str, o: &str, b: J) -> (u16, J) {
        let path = format!("/v1/occurrences/{o}/edit");
        send(&self.s, "POST", &path, tok, Some(b)).await
    }

    /// The scopes a member is shown for the sessions of a series, each session's by its id.
    async fn scopes(&self, tok: &str, o: &str) -> J {
        let path = "/v1/occurrences?from=2027-04-01T00:00:00Z&to=2027-05-20T00:00:00Z&limit=100";
        let (st, j) = send(&self.s, "GET", path, tok, None).await;
        assert_eq!(st, 200, "{j}");
        let all = j["items"].as_array().unwrap();
        let row = all
            .iter()
            .find(|r| r["id"] == json!(o))
            .expect("the session is listed");
        row["can"]["occurrences.edit"].clone()
    }

    /// A group of the staff, or of `tok`, and one part of it.
    async fn group(&self, tok: &str, day: &str) -> (J, (u16, J)) {
        let (lead, child) = self.people(&self.a).await;
        let session = |more: (&str, J)| {
            let mut b = json!({ "site_id": self.a.site, "provider_id": lead, "beneficiary_id": child, "title": "Club",
                "starts_at": format!("{day}T10:00:00Z"), "ends_at": format!("{day}T11:00:00Z"),
                "delivery_mode": "in_person" });
            b[more.0] = more.1;
            Some(b)
        };
        let path = "/v1/occurrences";
        let (st, group) = send(
            &self.s,
            "POST",
            path,
            tok,
            session(("kind", json!("joint"))),
        )
        .await;
        assert_eq!(st, 201, "{group}");
        let part = session(("parent_id", group["id"].clone()));
        let part = send(&self.s, "POST", path, tok, part).await;
        (group["id"].clone(), part)
    }
}

/// A manager listed for groups alone moves and calls off a group with its parts, and none of the parts by itself; a part
/// is planned by whoever plans groups too.
#[tokio::test]
async fn a_listed_manager_takes_a_group_with_its_parts() {
    let Some(w) = world().await else { return };
    let boss = w.member("manager", w.a.site).await;
    for key in ["may_move", "may_cancel"] {
        w.also(key, &["manager:joint:in_person"]).await;
    }
    for (command, day) in [("move", "2027-02-10"), ("cancel", "2027-02-17")] {
        let (group, part) = w.group(&w.a.staff, day).await;
        assert_eq!(part.0, 201, "{}", part.1);
        let (st, j) = w.run(&boss, &part.1["id"], command, day).await;
        assert_eq!(st, 403, "A PART GOES ALONE, {command}: {j}");
        let (st, j) = w.run(&boss, &group, command, day).await;
        assert_eq!(st, 200, "A MANAGER LEAVES THE PARTS, {command}: {j}");
        let (st, j) = w.run(&boss, &part.1["id"], command, day).await;
        assert_ne!(st, 200, "A PART GOES ALONE, {command}: {j}");
    }
    let (joint, one) = ("manager:joint:in_person", "manager:tutorial:in_person");
    w.also("may_plan", &[joint, one]).await;
    let (_, part) = w.group(&boss, "2027-03-10").await;
    assert_eq!(part.0, 201, "A PART OF THEIR OWN GROUP: {}", part.1);
    // Who plans single sessions alone adds none to a group.
    let (group, _) = w.group(&w.a.staff, "2027-03-17").await;
    w.also("may_plan", &[one]).await;
    let (lead, child) = w.people(&w.a).await;
    let b = json!({ "site_id": w.a.site, "provider_id": lead, "beneficiary_id": child, "title": "Club",
        "starts_at": "2027-03-17T10:00:00Z", "ends_at": "2027-03-17T11:00:00Z", "delivery_mode": "in_person",
        "parent_id": group });
    let (st, j) = send(&w.s, "POST", "/v1/occurrences", &boss, Some(b)).await;
    assert_eq!(
        (st, &j["code"]),
        (404, &json!("field.ref_not_found")),
        "A PART IS ADDED TO A GROUP: {j}"
    );
    // Nothing sent, nothing done: no listed act.
    let path = format!("/v1/occurrences/{}/assignment", group.as_str().unwrap());
    let (st, j) = send(&w.s, "GET", &path, &w.a.staff, None).await;
    assert_eq!(st, 200, "{j}");
    let b = json!({ "version": j["version"], "parts": [] });
    let (st, j) = send(&w.s, "PUT", &path, &boss, Some(b)).await;
    assert_ne!(st, 200, "WHO WORKS WITH WHOM, BY A MANAGER: {j}");
    w.done().await;
}

/// A series as a whole is changed by a listed role that plans such sessions too; whatever the scope, it gets a new time
/// and no other title. The scopes shown are those that work.
#[tokio::test]
async fn a_series_changes_only_by_who_plans_it() {
    let Some(w) = world().await else { return };
    let boss = w.member("manager", w.a.site).await;
    let far = w.member("remote_coordinator", w.a.site).await;
    let time = |scope: &str| json!({ "scope": scope, "local_time": "17:00:00" });
    let title = |scope: &str| json!({ "scope": scope, "title": "Algebra" });
    for (tok, role, mode, hour) in [
        (&boss, "manager", "in_person", 9),
        (&far, "remote_coordinator", "remote", 11),
    ] {
        let kind = format!("{role}:tutorial:{mode}");
        let (series, all) = w.weekly(mode, hour).await;
        for key in ["may_move", "may_cancel"] {
            w.also(key, &[&kind]).await;
        }
        w.also("may_plan", &[]).await;
        // Moves single sessions, as a remote coordinator does by default.
        assert_eq!(
            w.scopes(tok, &all[1]).await,
            json!(["this"]),
            "SCOPES SHOWN, {role}"
        );
        for scope in ["following", "all"] {
            for b in [time(scope), title(scope)] {
                let (st, j) = w.edit(tok, &all[1], b).await;
                assert_eq!(
                    st, 403,
                    "A SERIES MOVED BY WHO DOES NOT PLAN, {role} {scope}: {j}"
                );
            }
        }
        // The last one moved on its own: the split that follows writes no session.
        let last = all.last().unwrap();
        let (st, j) = w.edit(tok, last, time("this")).await;
        assert_eq!(st, 200, "{role}: {j}");
        w.also("may_plan", &[&kind]).await;
        assert_eq!(
            w.scopes(tok, &all[1]).await,
            json!(["this", "following", "all"]),
            "SCOPES HIDDEN, {role}"
        );
        for (o, scope) in [
            (last, "following"),
            (&all[1], "following"),
            (&all[1], "all"),
        ] {
            let (st, j) = w.edit(tok, o, title(scope)).await;
            assert_eq!(st, 403, "A SERIES RENAMED, {role} {scope}: {j}");
        }
        if role == "manager" {
            let other = Uuid::new_v4();
            w.db.add_org(w.a.tenant, &[(other, None)]).await;
            // The series' own tutor, who reads it, manages another site; the new last day adds no session.
            let get = format!("/v1/series/{series}");
            let row = w.ok(&w.a, "GET", &get, None).await;
            let tutor = id(row
                .pointer("/series/provider_id")
                .unwrap_or(&row["provider_id"]));
            w.db.bootstrap_member(w.a.tenant, ActorId(tutor), w.a.site, "manager", &[other])
                .await;
            let away = w.token(&w.a, tutor);
            let path = format!("/v1/series/{series}/extend");
            let b = json!({ "until_on": "2027-05-12" });
            let (st, j) = send(&w.s, "POST", &path, &away, Some(b)).await;
            assert_eq!(st, 403, "A SERIES OF ANOTHER SITE: {j}");
            let b = json!({ "until_on": "2027-05-24" });
            let (st, j) = send(&w.s, "POST", &path, &boss, Some(b)).await;
            assert_eq!(st, 200, "{j}");
        }
        for (o, scope) in [(&all[0], "all"), (&all[2], "following")] {
            let mut b = time(scope);
            b["local_time"] = json!(if scope == "all" {
                "18:00:00"
            } else {
                "19:00:00"
            });
            let (st, j) = w.edit(tok, o, b).await;
            assert_eq!(st, 200, "{role} {scope}: {j}");
        }
    }
    w.done().await;
}

/// The page of what each role may do gives a listed role no plain edit and no plain naming of people, and a series only
/// for the kinds it plans.
#[tokio::test]
async fn the_page_of_rights_says_what_a_listed_role_has() {
    let Some(w) = world().await else { return };
    let boss = w.member("manager", w.a.site).await;
    let ask = async |role: &str, entity: &str, action: &str| {
        let path = format!("/v1/settings/access?role={role}&entity={entity}&action={action}");
        let (st, j) = send(&w.s, "GET", &path, &boss, None).await;
        assert_eq!(st, 200, "{j}");
        j["items"][0]["decision"].clone()
    };
    for (role, entity, action) in [
        ("manager", "Occurrence", "edit"),
        ("manager", "Series", "edit"),
        ("manager", "Participation", "create"),
        ("manager", "Series", "create"),
        ("remote_coordinator", "Series", "edit"),
        ("remote_coordinator", "Series", "create"),
    ] {
        let got = ask(role, entity, action).await;
        assert_eq!(
            got,
            json!("never"),
            "THE PAGE SAYS TOO MUCH: {role} {entity} {action}"
        );
    }
    assert_ne!(ask("coordinator", "Series", "create").await, json!("never"));
    w.also("may_plan", &["manager:tutorial:in_person"]).await;
    let got = ask("manager", "Series", "create").await;
    assert_eq!(got, json!("when"), "the list names them");
    w.done().await;
}

/// The profile of `site`, in this state.
/// People come to a site only once it is a partner, so the school of these tests is one, whatever its state.
async fn site_is(w: &W, tenant: TenantId, site: Uuid, status: &str) {
    let (t, i) = (tenant.0, Uuid::now_v7());
    w.db.exec(&format!(
        "DELETE FROM site_profiles WHERE org_unit_id = '{site}';
         INSERT INTO site_profiles (tenant_id, id, org_unit_id, status, prospection_status)
         VALUES ('{t}', '{i}', '{site}', '{status}', 'partner')"
    ))
    .await;
}

/// A school the agency suspended or closed takes no new session, by any path; what is there stays and is called off.
#[tokio::test]
async fn a_school_that_is_not_open_takes_no_new_session() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (st, held, _) = w
        .plan(a, &a.staff, "2027-02-08", "tutorial", "in_person")
        .await;
    assert_eq!(st, 201, "a site without a profile is open: {held}");
    let (tutor, child) = w.people(a).await;
    let mut body = json!({ "site_id": a.site, "provider_id": tutor, "beneficiary_id": child, "period_id": a.period,
        "title": "Maths", "starts_at": "2027-02-09T10:00:00Z", "time_zone": "Europe/Paris", "duration_minutes": 60,
        "repeat": "weekly", "until_on": "2027-03-02" });
    let series = w.ok(a, "POST", "/v1/series", Some(body.clone())).await;
    let extend = format!(
        "/v1/series/{}/extend",
        series["series"]["id"].as_str().unwrap()
    );
    let one = series["occurrences"][0]["id"].as_str().unwrap();
    let edit = format!("/v1/occurrences/{one}/edit");
    let shut = |(st, j): (u16, J), what: &str| {
        let told = (st, j["code"].as_str());
        assert_eq!(told, (409, Some("occurrence.site_closed")), "{what}: {j}");
    };
    body["starts_at"] = json!("2027-02-10T15:00:00Z");
    let longer = json!({ "until_on": "2027-03-16" });
    for state in ["suspended", "closed"] {
        site_is(&w, a.tenant, a.site, state).await;
        let (st, j, _) = w
            .plan(a, &a.staff, "2027-02-11", "tutorial", "remote")
            .await;
        shut((st, j), "A SESSION AT A SHUT SCHOOL");
        let post = |path, b| send(&w.s, "POST", path, &a.staff, Some(b));
        shut(
            post("/v1/series", body.clone()).await,
            "A SERIES AT A SHUT SCHOOL",
        );
        shut(post(&extend, longer.clone()).await, "A SERIES RUNS ON");
        for scope in ["this", "following", "all"] {
            let b = json!({ "scope": scope, "local_time": "15:00:00" });
            shut(post(&edit, b).await, "A SERIES MOVES");
        }
        // The same day at another hour.
        let moved = w.run(&a.staff, &held["id"], "move", "2027-02-08").await;
        shut(moved, "A SESSION MOVES AT A SHUT SCHOOL");
        // Earlier too, where it ends no later than it did.
        let path = format!(
            "/v1/commands/occurrences/{}/move",
            held["id"].as_str().unwrap()
        );
        let b = json!({ "inputs": { "starts_at": "2027-02-08T08:00:00Z", "ends_at": "2027-02-08T09:00:00Z",
            "reason": "schedule_change" } });
        shut(post(&path, b).await, "A SESSION MOVES EARLIER");
    }
    // Neither longer sessions, nor a later last day that plans none, nor a session that allows closed days.
    let post = |path, b| send(&w.s, "POST", path, &a.staff, Some(b));
    let end = async |id: &str, at: &str| {
        let path = format!("/v1/commands/occurrences/{id}/move");
        let b = json!({ "inputs": { "starts_at": "2027-02-08T10:00:00Z", "ends_at": at, "reason": "schedule_change" } });
        send(&w.s, "POST", &path, &a.staff, Some(b)).await
    };
    let there = held["id"].as_str().unwrap();
    let longer_move = end(there, "2027-02-08T12:00:00Z").await;
    shut(longer_move, "A SESSION MADE LONGER");
    for scope in ["this", "all"] {
        let b = json!({ "scope": scope, "duration_minutes": 120 });
        shut(post(&edit, b).await, "A SERIES MADE LONGER");
    }
    let b = json!({ "until_on": "2027-03-08" });
    shut(post(&extend, b).await, "A LATER LAST DAY");
    w.db.exec(&format!(
        "UPDATE occurrences SET closed_day_allowed = true WHERE id = '{there}'"
    ))
    .await;
    let moved = w.run(&a.staff, &held["id"], "move", "2027-02-10").await;
    shut(moved, "A SESSION THAT ALLOWS CLOSED DAYS");
    let (st, j) = end(there, "2027-02-08T10:45:00Z").await;
    assert_eq!(st, 200, "a shorter session: {j}");
    // What is there keeps its place: a new title, and its end.
    let b = json!({ "scope": "all", "title": "Algebra" });
    w.ok(a, "POST", &edit, Some(b)).await;
    let (st, j) = w.run(&a.staff, &held["id"], "cancel", "2027-02-08").await;
    assert_eq!(st, 200, "CALLED OFF: {j}");
    site_is(&w, a.tenant, a.site, "active").await;
    w.ok(a, "POST", &extend, Some(longer)).await;
    w.done().await;
}

/// Whoever may not plan at a school learns nothing of its state.
#[tokio::test]
async fn a_shut_school_is_told_only_to_who_plans_there() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let other = Uuid::new_v4();
    w.db.add_org(a.tenant, &[(other, None)]).await;
    let near = Uuid::new_v4();
    w.db.bootstrap_member(a.tenant, ActorId(near), a.site, "coordinator", &[a.site])
        .await;
    let near = w.token(a, near);
    let (tutor, child) = w.people(a).await;
    let ask = async |site: Uuid| {
        let one = json!({ "site_id": site, "provider_id": tutor, "beneficiary_id": child, "title": "Maths",
            "starts_at": "2027-02-08T10:00:00Z", "ends_at": "2027-02-08T11:00:00Z", "delivery_mode": "in_person" });
        let many = json!({ "site_id": site, "provider_id": tutor, "beneficiary_id": child, "period_id": a.period,
            "title": "Maths", "starts_at": "2027-02-09T10:00:00Z", "time_zone": "Europe/Paris",
            "duration_minutes": 60, "repeat": "weekly" });
        (
            send(&w.s, "POST", "/v1/occurrences", &near, Some(one)).await,
            send(&w.s, "POST", "/v1/series", &near, Some(many)).await,
        )
    };
    let before = ask(other).await;
    assert!((400..500).contains(&before.0.0) && (400..500).contains(&before.1.0));
    site_is(&w, a.tenant, other, "closed").await;
    assert_eq!(ask(other).await, before, "A SHUT SCHOOL IS TOLD");
    w.done().await;
}

/// Nor do the people of a series, who read it and may not plan it.
#[tokio::test]
async fn a_shut_school_is_not_told_to_a_reader() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (tutor, child) = w.people(a).await;
    let body = json!({ "site_id": a.site, "provider_id": tutor, "beneficiary_id": child, "period_id": a.period,
        "title": "Maths", "starts_at": "2027-02-09T10:00:00Z", "time_zone": "Europe/Paris", "duration_minutes": 60,
        "repeat": "weekly", "until_on": "2027-03-02" });
    let series = w.ok(a, "POST", "/v1/series", Some(body)).await;
    let extend = format!(
        "/v1/series/{}/extend",
        series["series"]["id"].as_str().unwrap()
    );
    let one = series["occurrences"][0]["id"].as_str().unwrap();
    let edit = format!("/v1/occurrences/{one}/edit");
    let tok = w.token(a, tutor);
    let reader = async || {
        let mut all = vec![];
        let more = json!({ "until_on": "2027-03-16" });
        all.push(send(&w.s, "POST", &extend, &tok, Some(more)).await);
        let b = json!({ "scope": "all", "local_time": "15:00:00" });
        all.push(send(&w.s, "POST", &edit, &tok, Some(b)).await);
        all
    };
    let before = reader().await;
    assert_eq!(before[0].0, 403, "the tutor reads the series: {before:?}");
    site_is(&w, a.tenant, a.site, "closed").await;
    assert_eq!(reader().await, before, "A SHUT SCHOOL IS TOLD TO A READER");
    w.done().await;
}

/// Where the agency asks for it, a kind of session is planned only at a school at one of the steps listed for it.
#[tokio::test]
async fn a_school_is_at_the_step_the_agency_asks() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (st, held, _) = w
        .plan(a, &a.staff, "2027-02-08", "tutorial", "in_person")
        .await;
    assert_eq!(st, 201, "{held}");
    let step = async |at: &str| {
        site_is(&w, a.tenant, a.site, "active").await;
        w.db.exec(&format!(
            "UPDATE site_profiles SET prospection_status = '{at}' WHERE org_unit_id = '{}'",
            a.site
        ))
        .await;
    };
    // The people are there before the school is: the agency adds none at a school it does not work with yet.
    let (tutor, child) = w.people(a).await;
    let plan = async |day: &str, kind: &str| {
        let mut b = json!({ "site_id": a.site, "provider_id": tutor, "beneficiary_id": child, "title": "Maths",
            "starts_at": format!("{day}T10:00:00Z"), "ends_at": format!("{day}T11:00:00Z"), "kind": kind });
        if kind == "meeting" {
            b["organisers"] = json!([tutor]);
        }
        send(&w.s, "POST", "/v1/occurrences", &a.staff, Some(b)).await
    };
    let refused = |(st, j): (u16, J), what: &str| {
        let told = (st, j["code"].as_str());
        assert_eq!(told, (409, Some("occurrence.site_step")), "{what}: {j}");
    };
    let series = json!({ "site_id": a.site, "provider_id": tutor, "beneficiary_id": child, "period_id": a.period,
        "title": "Maths", "starts_at": "2027-02-19T10:00:00Z", "time_zone": "Europe/Paris", "duration_minutes": 60,
        "repeat": "weekly", "until_on": "2027-03-12" });
    step("contacted").await;
    let (st, j) = plan("2027-02-10", "tutorial").await;
    assert_eq!(st, 201, "nothing asked: {j}");
    let asked = ["tutorial:partner", "tutorial:meeting_planned"];
    w.list(a, "occurrence.needs_site_step", &asked).await;
    refused(
        plan("2027-02-11", "tutorial").await,
        "A SESSION BEFORE THE PARTNERSHIP",
    );
    let post = send(&w.s, "POST", "/v1/series", &a.staff, Some(series.clone())).await;
    refused(post, "A SERIES BEFORE THE PARTNERSHIP");
    let moved = w.run(&a.staff, &held["id"], "move", "2027-02-12").await;
    refused(moved, "A SESSION MOVES BEFORE THE PARTNERSHIP");
    let (st, j) = plan("2027-02-15", "meeting").await;
    assert_eq!(st, 201, "A KIND NOBODY LISTED: {j}");
    for (at, day) in [("meeting_planned", "2027-02-16"), ("partner", "2027-02-17")] {
        step(at).await;
        let (st, j) = plan(day, "tutorial").await;
        assert_eq!(st, 201, "ONE OF THE STEPS, {at}: {j}");
    }
    w.ok(a, "POST", "/v1/series", Some(series)).await;
    w.done().await;
}

/// Where the agency asks for it, a session takes only the people whose record names its mode, or none.
#[tokio::test]
async fn people_take_part_in_the_mode_of_the_session() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let works = async |who: Uuid, modes: &[&str]| {
        let sql = format!(
            "UPDATE individuals SET modes = '{}' WHERE actor_id = '{who}'",
            json!(modes)
        );
        w.db.exec(&sql).await;
    };
    let (tutor, child) = w.people(a).await;
    let (_, other) = w.people(a).await;
    for (who, kind) in [(tutor, "tutor"), (child, "learner"), (other, "learner")] {
        let (t, i, site) = (a.tenant.0, Uuid::now_v7(), a.site);
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, actor_id)
             VALUES ('{t}', '{i}', '{site}', 'Ada', 'Low', '{kind}', 'active', '{who}')"
        ))
        .await;
    }
    let post = async |path: &str, day: &str, more: J| {
        let mut b = json!({ "site_id": a.site, "provider_id": tutor, "beneficiary_id": child, "title": "Maths",
            "starts_at": format!("{day}T10:00:00Z") });
        if path == "/v1/occurrences" {
            b["ends_at"] = json!(format!("{day}T11:00:00Z"));
        } else {
            b["period_id"] = json!(a.period);
            b["time_zone"] = json!("Europe/Paris");
            b["duration_minutes"] = json!(60);
            b["repeat"] = json!("weekly");
            b["until_on"] = json!("2027-06-08");
        }
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        send(&w.s, "POST", path, &a.staff, Some(b)).await
    };
    let (one, many) = ("/v1/occurrences", "/v1/series");
    let refused = |(st, j): (u16, J), field: &str, what: &str| {
        let told = (st, j["code"].as_str(), j["params"]["field"].as_str());
        let want = (409, Some("occurrence.person_mode"), Some(field));
        assert_eq!(told, want, "{what}: {j}");
    };
    let taken = |(st, j): (u16, J), what: &str| {
        assert_eq!(st, 201, "{what}: {j}");
        j
    };
    works(tutor, &["remote"]).await;
    taken(post(one, "2027-02-08", json!({})).await, "nothing asked");
    w.list(a, "occurrence.needs_person_mode", &["tutorial"])
        .await;
    let j = post(one, "2027-02-09", json!({})).await;
    refused(j, "provider_id", "A TUTOR OF THE OTHER MODE");
    let j = post(many, "2027-06-01", json!({})).await;
    refused(j, "provider_id", "A SERIES IN THE OTHER MODE");
    let j = post(one, "2027-02-10", json!({ "delivery_mode": "remote" })).await;
    taken(j, "THEIR OWN MODE, A PUPIL WHO NAMES NONE");
    let meeting = json!({ "kind": "meeting", "organisers": [tutor] });
    let j = post(one, "2027-02-11", meeting).await;
    taken(j, "A KIND THAT ASKS NO MODE");
    works(tutor, &["remote", "in_person"]).await;
    works(child, &["remote"]).await;
    let j = post(one, "2027-02-12", json!({})).await;
    refused(j, "beneficiary_id", "A PUPIL OF THE OTHER MODE");
    works(child, &[]).await;
    let held = taken(
        post(one, "2027-02-15", json!({})).await,
        "A RECORD THAT NAMES NO MODE",
    );
    works(other, &["remote"]).await;
    let add = format!(
        "/v1/occurrences/{}/participants",
        held["id"].as_str().unwrap()
    );
    let b = json!({ "party_id": other, "role": "beneficiary" });
    let j = send(&w.s, "POST", &add, &a.staff, Some(b.clone())).await;
    refused(j, "party_id", "SOMEONE ADDED OF THE OTHER MODE");
    works(other, &["in_person"]).await;
    let j = send(&w.s, "POST", &add, &a.staff, Some(b)).await;
    taken(j, "someone of its mode");
    w.done().await;
}

/// Everyone a session or a series names is asked, and a series that runs on asks again; what is planned stays, and
/// may move. Who may plan nothing there is told nothing of it.
#[tokio::test]
async fn everyone_named_takes_part_in_the_mode_of_the_session() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (tutor, child) = w.people(a).await;
    let (host, pupil) = w.people(a).await;
    let (t, site) = (a.tenant.0, a.site);
    let works = async |who: Uuid, modes: &[&str]| {
        w.db.exec(&format!(
            "DELETE FROM individuals WHERE actor_id = '{who}';
             INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, actor_id, modes)
             VALUES ('{t}', '{}', '{site}', 'Ada', 'Low', 'learner', 'active', '{who}', '{}')",
            Uuid::now_v7(),
            json!(modes)
        ))
        .await;
    };
    let refused = |(st, j): &(u16, J), field: &str, what: &str| {
        let told = (*st, j["code"].as_str(), j["params"]["field"].as_str());
        let want = (409, Some("occurrence.person_mode"), Some(field));
        assert_eq!(told, want, "{what}: {j}");
    };
    w.list(a, "occurrence.needs_person_mode", &["tutorial", "meeting"])
        .await;
    for who in [host, pupil] {
        works(who, &["remote"]).await;
    }
    let meeting = json!({ "site_id": site, "provider_id": tutor, "beneficiary_id": child, "title": "Meet",
        "starts_at": "2027-02-08T10:00:00Z", "ends_at": "2027-02-08T11:00:00Z", "kind": "meeting",
        "organisers": [tutor, host] });
    let r = send(&w.s, "POST", "/v1/occurrences", &a.staff, Some(meeting)).await;
    refused(&r, "organisers", "AN ORGANISER OF THE OTHER MODE");
    let weekly = |roster: J| {
        json!({ "site_id": site, "provider_id": tutor, "beneficiary_id": child, "period_id": a.period,
            "title": "Maths", "starts_at": "2027-02-09T10:00:00Z", "time_zone": "Europe/Paris",
            "duration_minutes": 60, "repeat": "weekly", "until_on": "2027-03-02", "roster": roster })
    };
    let with = weekly(json!([{ "party_id": pupil, "role": "beneficiary" }]));
    let r = send(&w.s, "POST", "/v1/series", &a.staff, Some(with)).await;
    refused(
        &r,
        "participants",
        "A SERIES TAKES SOMEONE OF THE OTHER MODE",
    );
    let made = w.ok(a, "POST", "/v1/series", Some(weekly(json!([])))).await;
    works(tutor, &["remote"]).await;
    let extend = format!(
        "/v1/series/{}/extend",
        made["series"]["id"].as_str().unwrap()
    );
    let more = json!({ "until_on": "2027-03-16" });
    let r = send(&w.s, "POST", &extend, &a.staff, Some(more.clone())).await;
    refused(&r, "provider_id", "A SERIES RUNS ON IN THE OTHER MODE");
    // A manager reads the series and everyone's record, and plans nothing.
    let manager = Uuid::new_v4();
    w.db.bootstrap_member(a.tenant, ActorId(manager), a.site, "manager", &[a.site])
        .await;
    let tok = w.token(a, manager);
    let (st, j) = send(&w.s, "POST", &extend, &tok, Some(more.clone())).await;
    assert_eq!(st, 403, "THE MODE IS TOLD TO A READER OF THE SERIES: {j}");
    let one = made["occurrences"][0]["id"].as_str().unwrap();
    let edit = format!("/v1/occurrences/{one}/edit");
    let b = json!({ "scope": "all", "local_time": "15:00:00" });
    let (st, j) = send(&w.s, "POST", &edit, &a.staff, Some(b)).await;
    assert_eq!(st, 200, "WHAT IS PLANNED DOES NOT MOVE: {j}");
    works(tutor, &["remote", "in_person"]).await;
    let (st, j) = send(&w.s, "POST", &extend, &a.staff, Some(more)).await;
    assert_eq!(st, 200, "a tutor of both modes: {j}");
    w.done().await;
}
