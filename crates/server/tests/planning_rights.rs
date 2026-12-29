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
    w.db.bootstrap_member(a.tenant, ActorId(boss), a.site, "manager", &[a.site])
        .await;
    let boss = w.token(a, boss);
    let entry = ["manager:tutorial:in_person"];
    w.list(a, "occurrence.may_plan", &entry).await;
    let (st, j, _) = w
        .plan(a, &boss, "2027-02-08", "tutorial", "in_person")
        .await;
    assert_eq!(st, 403, "A LIST OPENS THE POLICIES: {j}");
    let own = format!(
        "{}\n@id(\"own-managers-plan\") permit (principal in Role::\"manager\", action in [Action::\"create\", \
         Action::\"view\"], resource is Occurrence) when {{ resource.tenant == principal.tenant }};\n\
         @id(\"own-managers-place\") permit (principal in Role::\"manager\", action == Action::\"create\", \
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
