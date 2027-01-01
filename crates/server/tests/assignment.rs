//! Who works with whom in an in-person group session (k-assign-auto): the proposal by each rule, who is left without a
//! tutor, and what staff save. Real database, real HTTP router, controlled clock.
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

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    site: Uuid,
    other_site: Uuid,
    staff: String,
    /// A coordinator of `site` only.
    local: String,
}

/// A group session with one part per tutor: its id, and each part's (id, tutor, the pupil it was planned for).
struct Group {
    id: Uuid,
    parts: Vec<(Uuid, Uuid, Uuid)>,
}

async fn world() -> Option<W> {
    world_with(&[]).await
}

/// `world` with the platform's own values of these settings.
async fn world_with(platform: &[(&'static str, J)]) -> Option<W> {
    let m = manifest::tutoring();
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s: Shared = Arc::new(AppState {
        kernel: Arc::new(
            server::edge::widest_rates(m)
                .into_iter()
                .chain(platform.iter().cloned())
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
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site, other_site) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(
        tenant,
        &[(net, None), (site, Some(net)), (other_site, Some(net))],
    )
    .await;
    let (staff, local) = (Uuid::new_v4(), Uuid::new_v4());
    for role in ["coordinator", "test_admin"] {
        db.bootstrap_member(tenant, ActorId(staff), net, role, &[net])
            .await;
    }
    db.bootstrap_member(tenant, ActorId(local), site, "coordinator", &[site])
        .await;
    let token = |who| s.auth.issue(tenant, ActorId(who), 86400).unwrap();
    let w = W {
        staff: token(staff),
        local: token(local),
        db,
        s,
        tenant,
        site,
        other_site,
    };
    w.ok(
        "POST",
        "/test/clock",
        Some(json!({ "set": "2027-01-04T10:00:00Z" })),
    )
    .await;
    Some(w)
}

fn id(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

fn ids(j: &J) -> Vec<Uuid> {
    j.as_array().unwrap().iter().map(id).collect()
}

impl W {
    async fn send(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (u16, J) {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .header("content-type", "application/json")
            .body(body.map_or(Body::empty(), |j| Body::from(j.to_string())))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn ok(&self, method: &str, path: &str, body: Option<J>) -> J {
        let (st, j) = self.send(method, path, &self.staff, body).await;
        assert!((200..300).contains(&st), "{method} {path}: {st} {j}");
        j
    }

    async fn tutor(&self) -> Uuid {
        let at = Some(json!({ "site": self.site }));
        id(&self.ok("POST", "/test/scenarios/provider_ready", at).await["tutor"])
    }

    /// `n` pupils of the school, in the order the proposal takes them.
    async fn pupils(&self, n: usize) -> Vec<Uuid> {
        let mut out = vec![];
        for _ in 0..n {
            let at = Some(json!({ "site": self.site }));
            let j = self
                .ok("POST", "/test/scenarios/family_with_child", at)
                .await;
            out.push(id(&j["child"]));
        }
        out.sort();
        out
    }

    async fn set(&self, key: &str, value: J) {
        self.db
            .exec(&format!(
                "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', '{key}', '{value}')",
                self.tenant.0,
                Uuid::now_v7()
            ))
            .await;
    }

    /// Another value for a key `set` gave one.
    async fn set_again(&self, key: &str, value: J) {
        let tenant = self.tenant.0;
        let sql =
            format!("DELETE FROM config_values WHERE tenant_id = '{tenant}' AND key = '{key}'");
        self.db.exec(&sql).await;
        self.set(key, value).await;
    }

    async fn session(&self, more: J) -> Uuid {
        let mut b = json!({ "site_id": self.site, "title": "Homework club", "delivery_mode": "in_person",
            "starts_at": "2027-01-06T16:00:00Z", "ends_at": "2027-01-06T17:00:00Z" });
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        id(&self.ok("POST", "/v1/occurrences", Some(b)).await["id"])
    }

    /// A group session with a part for each of `tutors`, planned for the pupil beside them.
    async fn group(&self, tutors: &[(Uuid, Uuid)]) -> Group {
        let (lead, first) = tutors[0];
        let who = json!({ "provider_id": lead, "beneficiary_id": first, "kind": "joint" });
        let group = self.session(who).await;
        let mut parts = vec![];
        for (t, p) in tutors {
            let part = json!({ "provider_id": t, "beneficiary_id": p, "parent_id": group });
            parts.push((self.session(part).await, *t, *p));
        }
        parts.sort();
        Group { id: group, parts }
    }

    async fn add(&self, session: Uuid, who: Uuid) {
        let b = json!({ "party_id": who, "role": "beneficiary" });
        let path = format!("/v1/occurrences/{session}/participants");
        self.ok("POST", &path, Some(b)).await;
    }

    async fn pair(&self, tutor: Uuid, pupil: Uuid, status: &str) {
        self.db
            .exec(&format!(
                "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, delivery_mode, provider_id,
                   beneficiary_id, starts_on, commitment_ends_on, status)
                 VALUES ('{}', '{}', '{}', 'Pair', '{}', 'in_person', '{tutor}', '{pupil}', '2026-09-01',
                   '2027-06-30', '{status}')",
                self.tenant.0,
                Uuid::now_v7(),
                self.site,
                Uuid::now_v7()
            ))
            .await;
    }

    /// `n` past sessions of `tutor` with `pupil`, each in `status`.
    async fn past(&self, tutor: Uuid, pupil: Uuid, n: usize, status: &str) -> Vec<Uuid> {
        let mut out = vec![];
        for day in 1..=n {
            let o = Uuid::now_v7();
            self.db
                .exec(&format!(
                    "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title,
                       starts_at, ends_at, delivery_mode, kind)
                     VALUES ('{}', '{o}', '{}', '{tutor}', '{pupil}', '{status}', 'Maths', '2026-11-{day:02}T16:00:00Z',
                       '2026-11-{day:02}T17:00:00Z', 'in_person', 'tutorial')",
                    self.tenant.0, self.site
                ))
                .await;
            out.push(o);
        }
        out
    }

    async fn attended(&self, session: Uuid, tutor: Uuid, pupil: Uuid, how: &str) {
        self.db
            .exec(&format!(
                "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, provider_id, attendance)
                 VALUES ('{}', '{}', '{session}', '{}', '{pupil}', 'beneficiary', '{tutor}', '{how}')",
                self.tenant.0,
                Uuid::now_v7(),
                self.site
            ))
            .await;
    }

    /// A room of the school with `seats` seats.
    async fn room(&self, seats: i64) -> Uuid {
        let b =
            json!({ "site_id": self.site, "name": Uuid::new_v4().to_string(), "capacity": seats });
        id(&self.ok("POST", "/v1/records/classroom", Some(b)).await["id"])
    }

    /// Staff accepted the report of `session`: it changes no more.
    async fn accept_report(&self, session: Uuid, tutor: Uuid, pupil: Uuid) {
        self.db
            .exec(&format!(
                "INSERT INTO report_sections (tenant_id, id, report_id, occurrence_id, site_id, author_id,
                   beneficiary_id, role, status, due_at, validated_at, occurrence_kind, occurrence_mode)
                 VALUES ('{0}', '{1}', '{1}', '{session}', '{2}', '{tutor}', '{pupil}', 'provider', 'validated', now(),
                   now(), 'tutorial', 'in_person')",
                self.tenant.0,
                Uuid::now_v7(),
                self.site
            ))
            .await;
    }

    async fn propose(&self, g: &Group) -> J {
        self.ok("GET", &format!("/v1/occurrences/{}/assignment", g.id), None)
            .await
    }

    async fn save(&self, tok: &str, g: &Group, query: &str, version: &J, parts: J) -> (u16, J) {
        let path = format!("/v1/occurrences/{}/assignment{query}", g.id);
        let b = json!({ "version": version, "parts": parts });
        self.send("PUT", &path, tok, Some(b)).await
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

/// The pupils proposed for `tutor`, beyond the one their part was planned for, with why.
fn given(j: &J, tutor: Uuid) -> Vec<(Uuid, String)> {
    let part = part(j, tutor);
    let all = part["pupils"].as_array().unwrap();
    assert_eq!(all[0]["because"], json!("planned_for"));
    let why = |p: &J| {
        (
            id(&p["party_id"]),
            p["because"].as_str().unwrap().to_string(),
        )
    };
    all.iter().skip(1).map(why).collect()
}

fn part(j: &J, tutor: Uuid) -> &J {
    let mut parts = j["parts"].as_array().unwrap().iter();
    parts.find(|p| p["provider_id"] == json!(tutor)).unwrap()
}

/// Who is in the part of `tutor` today.
fn now(j: &J, tutor: Uuid) -> Vec<Uuid> {
    let mut out = ids(&part(j, tutor)["now"]);
    out.sort();
    out
}

fn sorted(mut v: Vec<Uuid>) -> Vec<Uuid> {
    v.sort();
    v
}

fn code(r: &(u16, J)) -> (u16, &str) {
    (r.0, r.1["code"].as_str().unwrap_or_default())
}

/// Each rule on its own ground: the pupil's own tutor, then the tutor they had enough sessions with (an absence, a
/// session not held and an ended pair do not count), then the tutor with the fewest pupils; and nobody past the
/// agency's number of pupils per tutor.
#[tokio::test]
async fn the_proposal_follows_the_agencys_rules() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tutor().await, w.tutor().await);
    let p = w.pupils(8).await;
    let g = w.group(&[(a, p[0]), (b, p[1])]).await;
    for who in &p[2..] {
        w.add(g.id, *who).await;
    }
    w.pair(b, p[2], "active").await;
    w.pair(b, p[3], "ended").await;
    // p2 had more sessions with a, but b is their own tutor.
    w.past(a, p[2], 5, "done").await;
    // p4 had three sessions with b: two of their own, and one they were added to.
    w.past(b, p[4], 2, "done").await;
    let shared = w.past(b, p[1], 1, "done").await[0];
    w.attended(shared, b, p[4], "present").await;
    // p5: three with b, one of them missed by the pupil. p6: three with b that did not take place.
    let missed = w.past(b, p[5], 3, "done").await[0];
    w.attended(missed, b, p[5], "absent_excused").await;
    w.past(b, p[6], 3, "cancelled").await;

    let j = w.propose(&g).await;
    let why = |who: Uuid, because: &str| (who, because.to_string());
    let for_b = given(&j, b);
    assert!(for_b.contains(&why(p[2], "usual_pair")), "ASSIGN PAIR: {j}");
    assert!(
        for_b.contains(&why(p[4], "frequent_pair")),
        "ASSIGN TOGETHER: {j}"
    );
    let for_a = given(&j, a);
    for (who, wall) in [
        (p[3], "ASSIGN ENDED PAIR"),
        (p[5], "ASSIGN ABSENT"),
        (p[6], "ASSIGN NOT HELD"),
        (p[7], "ASSIGN EVEN"),
    ] {
        let even = why(who, "even_load");
        assert!(
            for_a.contains(&even) || for_b.contains(&even),
            "{wall}: {j}"
        );
    }
    // b has three by then, a has one: of the four others, three go to a and both end with four.
    assert_eq!((for_a.len(), for_b.len()), (3, 3), "ASSIGN LOAD: {j}");
    assert_eq!(j["left"], json!([]));
    // Reading it changed nothing.
    assert_eq!((now(&j, a), now(&j, b)), (vec![p[0]], vec![p[1]]));
    assert_eq!(w.propose(&g).await, j, "a proposal wrote something");

    // The agency decides: at most two pupils a tutor, and no filling up.
    w.set("assignment.pupils_max", json!(2)).await;
    w.set("assignment.rules", json!(["frequent_pair", "usual_pair"]))
        .await;
    let j = w.propose(&g).await;
    assert_eq!(
        given(&j, a),
        [why(p[2], "frequent_pair")],
        "ASSIGN OWN ORDER: {j}"
    );
    assert_eq!(given(&j, b), [why(p[4], "frequent_pair")], "{j}");
    assert_eq!(
        ids(&j["left"]),
        [p[3], p[5], p[6], p[7]],
        "ASSIGN LEFT: {j}"
    );
    w.set("assignment.frequent_sessions", json!(4)).await;
    let j = w.propose(&g).await;
    assert_eq!(
        given(&j, b),
        [] as [(Uuid, String); 0],
        "ASSIGN ENOUGH: {j}"
    );
    w.done().await;
}

/// Who worked with whom: a session is its substitute's, and a group session led by a tutor makes nobody their pupil.
#[tokio::test]
async fn sessions_together_are_those_a_tutor_gave() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tutor().await, w.tutor().await);
    let p = w.pupils(4).await;
    let g = w.group(&[(a, p[0]), (b, p[1])]).await;
    w.add(g.id, p[2]).await;
    w.add(g.id, p[3]).await;
    w.set("assignment.rules", json!(["frequent_pair"])).await;
    // a was replaced by b each time.
    for o in w.past(a, p[2], 3, "done").await {
        let sql = format!("UPDATE occurrences SET substitute_id = '{b}' WHERE id = '{o}'");
        w.db.exec(&sql).await;
    }
    // a led three group sessions p3 came to.
    for o in w.past(a, p[0], 3, "done").await {
        w.db.exec(&format!(
            "UPDATE occurrences SET kind = 'joint' WHERE id = '{o}'"
        ))
        .await;
        w.attended(o, a, p[3], "present").await;
    }
    let j = w.propose(&g).await;
    let frequent = |who: Uuid| vec![(who, "frequent_pair".to_string())];
    assert_eq!(given(&j, b), frequent(p[2]), "ASSIGN SUBSTITUTE: {j}");
    assert_eq!(ids(&j["left"]), [p[3]], "ASSIGN GROUP SESSION: {j}");
    // The substitute of today's part is who gives it.
    let part = g.parts.iter().find(|x| x.1 == a).unwrap().0;
    let c = w.tutor().await;
    w.past(c, p[3], 3, "done").await;
    w.db.exec(&format!(
        "UPDATE occurrences SET substitute_id = '{c}' WHERE id = '{part}'"
    ))
    .await;
    let j = w.propose(&g).await;
    assert_eq!(given(&j, c), frequent(p[3]), "ASSIGN SUBSTITUTE TODAY: {j}");
    w.done().await;
}

/// A tutor falls ill and their part is cancelled: its pupils are not lost. They are proposed to another tutor, or named
/// as left.
#[tokio::test]
async fn the_pupils_of_a_cancelled_part_are_still_the_groups() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tutor().await, w.tutor().await);
    let p = w.pupils(3).await;
    let g = w.group(&[(a, p[0]), (b, p[1])]).await;
    let of = |t: Uuid| g.parts.iter().find(|x| x.1 == t).unwrap().0;
    w.add(of(b), p[2]).await;
    let path = format!("/v1/commands/occurrences/{}/cancel", of(b));
    let why = json!({ "inputs": { "reason": "provider_unavailable" } });
    w.ok("POST", &path, Some(why)).await;
    let j = w.propose(&g).await;
    let got: Vec<Uuid> = given(&j, a).into_iter().map(|x| x.0).collect();
    assert_eq!(got, [p[1], p[2]], "ASSIGN CANCELLED PART: {j}");
    w.set("assignment.pupils_max", json!(1)).await;
    let j = w.propose(&g).await;
    assert_eq!(ids(&j["left"]), [p[1], p[2]], "{j}");
    w.done().await;
}

/// Someone taken off a part or off the group is in nobody's proposal, and a past session they were taken off is not one
/// they had with its tutor.
#[tokio::test]
async fn whoever_was_taken_off_is_not_shared_out() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tutor().await, w.tutor().await);
    let p = w.pupils(5).await;
    let g = w.group(&[(a, p[0]), (b, p[1])]).await;
    let on_b = g.parts.iter().find(|x| x.1 == b).unwrap().0;
    w.add(on_b, p[2]).await;
    w.add(g.id, p[3]).await;
    w.add(g.id, p[4]).await;
    let past = w.past(b, p[1], 3, "done").await;
    for o in &past {
        w.attended(*o, b, p[4], "present").await;
    }
    w.set("assignment.rules", json!(["frequent_pair"])).await;
    let j = w.propose(&g).await;
    let frequent = vec![(p[4], "frequent_pair".to_string())];
    assert_eq!(given(&j, b), frequent, "{j}");
    assert_eq!(ids(&j["left"]), [p[2], p[3]], "{j}");

    for (session, who) in [(on_b, p[2]), (g.id, p[3])] {
        let path = format!("/v1/occurrences/{session}/participants/remove");
        w.ok("POST", &path, Some(json!({ "party_id": who }))).await;
    }
    w.db.exec(&format!(
        "UPDATE participations SET status = 'removed' WHERE occurrence_id = '{}' AND party_id = '{}'",
        past[0], p[4]
    ))
    .await;
    let j = w.propose(&g).await;
    assert!(now(&j, b) == [p[1]], "ASSIGN TAKEN OFF: {j}");
    assert_eq!(given(&j, b), vec![], "ASSIGN TAKEN OFF BEFORE: {j}");
    assert_eq!(ids(&j["left"]), [p[4]], "ASSIGN TAKEN OFF: {j}");
    w.done().await;
}

/// A part planned before its pupils were known names its own tutor in their place: nobody.
#[tokio::test]
async fn a_tutor_in_a_pupils_place_is_no_pupil() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tutor().await, w.tutor().await);
    let p = w.pupils(2).await;
    let g = w.group(&[(a, a), (b, p[0])]).await;
    let of = |t: Uuid| g.parts.iter().find(|x| x.1 == t).unwrap().0;
    w.add(of(b), p[1]).await;
    w.set("assignment.pupils_max", json!(1)).await;
    let j = w.propose(&g).await;
    assert_eq!(
        (now(&j, a), ids(&j["left"])),
        (vec![], vec![]),
        "ASSIGN PLACEHOLDER: {j}"
    );
    let even = json!([{ "party_id": p[1], "because": "even_load" }]);
    assert_eq!(part(&j, a)["pupils"], even, "ASSIGN PLACEHOLDER: {j}");
    w.done().await;
}

/// A tutor's meetings with no pupil count for nobody, held or planned as a part of the group session.
#[tokio::test]
async fn a_meeting_with_no_pupil_is_with_nobody() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tutor().await, w.tutor().await);
    let p = w.pupils(3).await;
    let g = w.group(&[(a, p[0]), (b, p[1])]).await;
    w.add(g.id, p[2]).await;
    w.past(b, p[2], 3, "done").await;
    w.set("assignment.rules", json!(["frequent_pair"])).await;
    let meeting = |more: J| {
        let mut m = json!({ "provider_id": a, "kind": "meeting", "meeting_type": "collective", "organisers": [a] });
        for (k, v) in more.as_object().unwrap() {
            m[k] = v.clone();
        }
        m
    };
    let path = format!("/v1/occurrences/{}/assignment", g.id);
    let c = w.tutor().await;
    let of = json!({ "provider_id": c, "organisers": [c], "parent_id": g.id });
    w.session(meeting(of)).await;
    let (st, j) = w.send("GET", &path, &w.staff, None).await;
    assert_eq!(st, 200, "ASSIGN A PART WITH NO PUPIL: {j}");
    assert_eq!(
        part(&j, c)["pupils"],
        json!([]),
        "ASSIGN A PART WITH NO PUPIL: {j}"
    );
    let day = json!({ "starts_at": "2027-01-04T10:00:00Z", "ends_at": "2027-01-04T11:00:00Z" });
    let held = w.session(meeting(day)).await;
    w.db.exec(&format!(
        "UPDATE occurrences SET status = 'done' WHERE id = '{held}'"
    ))
    .await;
    let (st, j) = w.send("GET", &path, &w.staff, None).await;
    assert_eq!(st, 200, "ASSIGN AFTER A MEETING: {j}");
    assert_eq!(
        given(&j, b),
        [(p[2], "frequent_pair".to_string())],
        "ASSIGN AFTER A MEETING: {j}"
    );
    // The split is saved beside it.
    let of_b = g.parts.iter().find(|x| x.1 == b).unwrap().0;
    let split = json!([{ "occurrence_id": of_b, "pupils": [p[2]] }]);
    let (st, j) = w.save(&w.staff, &g, "", &j["version"], split).await;
    assert_eq!(st, 200, "ASSIGN SAVE BESIDE A MEETING: {j}");
    assert_eq!(now(&j, b), sorted(vec![p[1], p[2]]), "{j}");
    w.done().await;
}

/// A group with more people than one read takes gets no proposal from half its roster.
#[tokio::test]
async fn a_group_too_large_to_read_is_not_split() {
    let Some(w) = world_with(&[("assignment.read_max", json!(3))]).await else {
        return;
    };
    let a = w.tutor().await;
    let p = w.pupils(5).await;
    let g = w.group(&[(a, p[0])]).await;
    for who in &p[1..4] {
        w.add(g.id, *who).await;
    }
    w.propose(&g).await;
    w.add(g.id, p[4]).await;
    let path = format!("/v1/occurrences/{}/assignment", g.id);
    let r = w.send("GET", &path, &w.staff, None).await;
    assert_eq!(
        code(&r),
        (409, "assignment.too_large"),
        "ASSIGN TOO LARGE: {}",
        r.1
    );
    w.done().await;
}

/// A part the caller does not see and the read did not reach is not taken for no part.
#[tokio::test]
async fn a_hidden_part_past_the_read_is_not_overlooked() {
    let Some(w) = world_with(&[("assignment.read_max", json!(2))]).await else {
        return;
    };
    let p = w.pupils(3).await;
    let mut tutors = vec![];
    for who in &p {
        tutors.push((w.tutor().await, *who));
    }
    let g = w.group(&tutors).await;
    let path = format!("/v1/occurrences/{}/assignment", g.id);
    for (part, _, _) in &g.parts {
        let site = |s: Uuid| format!("UPDATE occurrences SET site_id = '{s}' WHERE id = '{part}'");
        w.db.exec(&site(w.other_site)).await;
        let (st, j) = w.send("GET", &path, &w.local, None).await;
        assert!(
            matches!(st, 403 | 409),
            "ASSIGN HIDDEN PAST THE READ: {st} {j}"
        );
        w.db.exec(&site(w.site)).await;
    }
    w.done().await;
}

/// Who may ask, and of what: a session that is a group in person, and only whoever may change it and sees all of it.
#[tokio::test]
async fn a_proposal_is_for_whoever_may_change_the_whole_group() {
    let Some(w) = world().await else { return };
    let (a, b, c) = (w.tutor().await, w.tutor().await, w.tutor().await);
    let p = w.pupils(4).await;
    let g = w.group(&[(a, p[0]), (b, p[1])]).await;
    let of = |t: Uuid| g.parts.iter().find(|x| x.1 == t).unwrap().0;
    let alone = w
        .session(json!({ "provider_id": c, "beneficiary_id": p[2] }))
        .await;
    let path = format!("/v1/occurrences/{alone}/assignment");
    let r = w.send("GET", &path, &w.staff, None).await;
    assert_eq!(code(&r), (409, "assignment.not_a_group"));
    let remote = w
        .session(json!({ "provider_id": c, "beneficiary_id": p[3], "kind": "joint", "delivery_mode": "remote",
            "starts_at": "2027-01-07T16:00:00Z", "ends_at": "2027-01-07T17:00:00Z" }))
        .await;
    let path = format!("/v1/occurrences/{remote}/assignment");
    let r = w.send("GET", &path, &w.staff, None).await;
    assert_eq!(code(&r), (409, "assignment.in_person_only"));

    // Someone who sees the whole group and may change none of it does not ask.
    let path = format!("/v1/occurrences/{}/assignment", g.id);
    let reader = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(reader), w.site, "manager", &[w.site])
        .await;
    let reader = w.s.auth.issue(w.tenant, ActorId(reader), 86400).unwrap();
    for part in [g.id, of(a), of(b)] {
        let part = format!("/v1/occurrences/{part}");
        assert_eq!(w.send("GET", &part, &reader, None).await.0, 200, "sees it");
    }
    let (st, j) = w.send("GET", &path, &reader, None).await;
    assert_eq!(st, 403, "ASSIGN RIGHT: {j}");
    // The tutor who leads the group sees their own part only: not who is with the others.
    let lead = w.s.auth.issue(w.tenant, ActorId(a), 86400).unwrap();
    let (st, j) = w.send("GET", &path, &lead, None).await;
    assert_eq!(st, 403, "ASSIGN HIDDEN PART: {j}");
    // A coordinator who does not see every part cannot tell who is free.
    let (st, _) = w.send("GET", &path, &w.local, None).await;
    assert_eq!(st, 200, "every part is at their school");
    w.db.exec(&format!(
        "UPDATE occurrences SET site_id = '{}' WHERE id = '{}'",
        w.other_site,
        of(b)
    ))
    .await;
    let (st, j) = w.send("GET", &path, &w.local, None).await;
    assert_eq!(st, 403, "ASSIGN PART ELSEWHERE: {j}");
    w.done().await;
}

/// An accepted report closes its part: it keeps its pupils and is proposed no other. The group's own closes all of it.
#[tokio::test]
async fn a_closed_part_keeps_its_pupils_in_the_proposal() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tutor().await, w.tutor().await);
    let p = w.pupils(4).await;
    let g = w.group(&[(a, p[0]), (b, p[1])]).await;
    let on_b = g.parts.iter().find(|x| x.1 == b).unwrap().0;
    w.add(on_b, p[2]).await;
    w.add(g.id, p[3]).await;
    w.accept_report(on_b, b, p[1]).await;
    let j = w.propose(&g).await;
    assert_eq!(part(&j, b)["frozen"], json!(true));
    let kept = vec![(p[2], "closed_part".to_string())];
    assert_eq!(given(&j, b), kept, "ASSIGN CLOSED PROPOSAL: {j}");
    w.accept_report(g.id, a, p[0]).await;
    let path = format!("/v1/occurrences/{}/assignment", g.id);
    let r = w.send("GET", &path, &w.staff, None).await;
    assert_eq!(
        code(&r),
        (409, "occurrence.report_validated"),
        "ASSIGN GROUP CLOSED"
    );
    w.done().await;
}

/// Staff save another split: pupils move between parts, more than the proposal would give a tutor; a preview changes
/// nothing; whoever saves on an old version is refused; somebody put in no part stays with the group.
#[tokio::test]
async fn staff_save_the_split_they_want() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tutor().await, w.tutor().await);
    let p = w.pupils(5).await;
    let g = w.group(&[(a, p[0]), (b, p[1])]).await;
    let of = |t: Uuid| g.parts.iter().find(|x| x.1 == t).unwrap().0;
    w.set("assignment.pupils_max", json!(1)).await;
    w.add(g.id, p[2]).await;
    w.add(of(a), p[3]).await;
    w.add(of(b), p[4]).await;
    let v = w.propose(&g).await["version"].clone();
    let split = |on_a: &[Uuid], on_b: &[Uuid]| json!([{ "occurrence_id": of(a), "pupils": on_a }, { "occurrence_id": of(b), "pupils": on_b }]);
    let all_a = split(&[p[2], p[3], p[4]], &[]);
    let (st, j) = w
        .save(&w.staff, &g, "?dry_run=true", &v, all_a.clone())
        .await;
    assert_eq!((st, &j["dry_run"]), (200, &json!(true)), "{j}");
    let j = w.propose(&g).await;
    assert_eq!(
        (&j["version"], now(&j, a)),
        (&v, sorted(vec![p[0], p[3]])),
        "ASSIGN PREVIEW"
    );
    let (st, j) = w.save(&w.staff, &g, "", &v, all_a.clone()).await;
    assert_eq!(st, 200, "{j}");
    assert_eq!(
        now(&j, a),
        sorted(vec![p[0], p[2], p[3], p[4]]),
        "ASSIGN SAVE"
    );
    assert_eq!(now(&j, b), [p[1]], "ASSIGN MOVED OFF");
    // Someone else saved since: nothing is written.
    let late = w.save(&w.staff, &g, "", &v, split(&[], &[p[3]])).await;
    assert_eq!(code(&late), (409, "record.stale"), "ASSIGN STALE");
    let v = j["version"].clone();
    // Back where they were (the same rows are put back), and p3 in no part: still of the group.
    let (st, j) = w.save(&w.staff, &g, "", &v, split(&[], &[p[4]])).await;
    assert_eq!(st, 200, "{j}");
    assert_eq!(
        (now(&j, a), now(&j, b)),
        (vec![p[0]], sorted(vec![p[1], p[4]]))
    );
    let v = j["version"].clone();
    let (st, j) = w.save(&w.staff, &g, "", &v, split(&[p[3]], &[p[4]])).await;
    assert_eq!(st, 200, "ASSIGN KEPT: {j}");
    assert_eq!(now(&j, a), sorted(vec![p[0], p[3]]));
    // A part not named keeps its pupils.
    let v = j["version"].clone();
    let only_b = json!([{ "occurrence_id": of(b), "pupils": [p[2], p[4]] }]);
    let (st, j) = w.save(&w.staff, &g, "", &v, only_b).await;
    assert_eq!((st, now(&j, a)), (200, sorted(vec![p[0], p[3]])), "{j}");

    // Staff who deliver a part themselves are held to what the agency lets a tutor do on it.
    w.db.bootstrap_member(w.tenant, ActorId(b), w.site, "coordinator", &[w.site])
        .await;
    let both = w.s.auth.issue(w.tenant, ActorId(b), 86400).unwrap();
    let v = j["version"].clone();
    let (st, r) = w.save(&both, &g, "", &v, split(&[p[3]], &[p[4]])).await;
    assert_eq!(st, 403, "ASSIGN OWN PART: {r}");
    // A part whose report staff accepted changes no more; the others still do.
    w.accept_report(of(b), b, p[1]).await;
    let closed = w.save(&w.staff, &g, "", &v, split(&[p[3]], &[])).await;
    assert_eq!(
        code(&closed),
        (409, "occurrence.report_validated"),
        "ASSIGN CLOSED"
    );
    let (st, j) = w
        .save(&w.staff, &g, "", &v, split(&[], &[p[2], p[4]]))
        .await;
    assert_eq!(
        (st, now(&j, a)),
        (200, vec![p[0]]),
        "ASSIGN OTHERS OPEN: {j}"
    );
    w.done().await;
}

/// What cannot be saved: a pupil twice, someone of another session, a part of another group, a session that is no
/// group; and nobody saves but whoever may change the whole group.
#[tokio::test]
async fn a_split_is_refused_when_it_is_not_the_groups() {
    let Some(w) = world().await else { return };
    let (a, b, c) = (w.tutor().await, w.tutor().await, w.tutor().await);
    let p = w.pupils(5).await;
    let g = w.group(&[(a, p[0]), (b, p[1])]).await;
    let of = |t: Uuid| g.parts.iter().find(|x| x.1 == t).unwrap().0;
    w.add(g.id, p[2]).await;
    let v = w.propose(&g).await["version"].clone();
    let one = |part: Uuid, who: &[Uuid]| json!([{ "occurrence_id": part, "pupils": who }]);
    let alone = w
        .session(json!({ "provider_id": c, "beneficiary_id": p[3] }))
        .await;
    let both = json!([{ "occurrence_id": of(a), "pupils": [p[2]] }, { "occurrence_id": of(b), "pupils": [p[2]] }]);
    let again = json!([{ "occurrence_id": of(a), "pupils": [] }, { "occurrence_id": of(a), "pupils": [p[2]] }]);
    for (parts, why, wall) in [
        (both, "assignment.twice", "ASSIGN TWICE"),
        (one(of(a), &[p[1]]), "assignment.twice", "ASSIGN PLANNED"),
        (
            one(of(a), &[p[4]]),
            "assignment.not_in_group",
            "ASSIGN FOREIGN",
        ),
        (
            one(alone, &[p[2]]),
            "assignment.unknown_part",
            "ASSIGN OTHER PART",
        ),
        (again, "assignment.unknown_part", "ASSIGN PART TWICE"),
    ] {
        let r = w.save(&w.staff, &g, "", &v, parts).await;
        assert_eq!(code(&r), (422, why), "{wall}: {}", r.1);
    }
    let single = Group {
        id: alone,
        parts: vec![],
    };
    let r = w.save(&w.staff, &single, "", &json!(1), json!([])).await;
    assert_eq!(code(&r), (409, "assignment.not_a_group"));
    // Whoever may not ask may not save: someone who sees it all and may change none, and the lead, who sees one part.
    let reader = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(reader), w.site, "manager", &[w.site])
        .await;
    for who in [reader, a] {
        let tok = w.s.auth.issue(w.tenant, ActorId(who), 86400).unwrap();
        let (st, j) = w.save(&tok, &g, "", &v, json!([])).await;
        assert_eq!(st, 403, "ASSIGN SAVE RIGHT: {j}");
    }
    assert_eq!(
        w.propose(&g).await["version"],
        v,
        "a refused save wrote something"
    );
    w.done().await;
}

/// Staff can place the pupils of a cancelled part; saving something else does not put them back on the group by itself.
#[tokio::test]
async fn the_pupils_of_a_cancelled_part_can_be_placed() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tutor().await, w.tutor().await);
    let p = w.pupils(3).await;
    let g = w.group(&[(a, p[0]), (b, p[1])]).await;
    let of = |t: Uuid| g.parts.iter().find(|x| x.1 == t).unwrap().0;
    w.add(of(b), p[2]).await;
    let path = format!("/v1/commands/occurrences/{}/cancel", of(b));
    let why = json!({ "inputs": { "reason": "provider_unavailable" } });
    w.ok("POST", &path, Some(why)).await;
    let j = w.propose(&g).await;
    let (st, j) = w.save(&w.staff, &g, "", &j["version"], json!([])).await;
    assert_eq!(st, 200, "{j}");
    let on_group = format!(
        "/v1/records/participation?f.occurrence_id={}&limit=10",
        g.id
    );
    let rows = w.ok("GET", &on_group, None).await;
    assert_eq!(rows["items"], json!([]), "a save added them by itself");
    let both = json!([{ "occurrence_id": of(a), "pupils": [p[1], p[2]] }]);
    let (st, j) = w.save(&w.staff, &g, "", &j["version"], both).await;
    assert_eq!((st, now(&j, a)), (200, p.clone()), "{j}");
    w.done().await;
}

/// The refusals of the participants routes hold for a saved split: a room too small, for a part and for the group
/// itself, and somebody there in another role.
#[tokio::test]
async fn a_saved_split_is_held_to_the_rules_of_a_roster() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tutor().await, w.tutor().await);
    let p = w.pupils(5).await;
    let (hall, small) = (w.room(1).await, w.room(3).await);
    let who =
        json!({ "provider_id": a, "beneficiary_id": p[0], "kind": "joint", "classroom_id": hall });
    let group = w.session(who).await;
    let mut parts = vec![];
    for (t, q) in [(a, p[0]), (b, p[1])] {
        let part = json!({ "provider_id": t, "beneficiary_id": q, "parent_id": group, "classroom_id": small });
        parts.push((w.session(part).await, t, q));
    }
    let g = Group { id: group, parts };
    let (on_a, on_b) = (g.parts[0].0, g.parts[1].0);
    w.add(on_b, p[2]).await;
    w.add(g.id, p[3]).await;
    w.set("occurrence.room_seats_policy", json!("refuse")).await;
    let v = w.propose(&g).await["version"].clone();
    let one = |part: Uuid, who: &[Uuid]| json!([{ "occurrence_id": part, "pupils": who }]);
    for query in ["?dry_run=true", ""] {
        // Both parts share a room of three, and three are in it.
        let r = w.save(&w.staff, &g, query, &v, one(on_a, &[p[3]])).await;
        assert_eq!(
            code(&r),
            (409, "occurrence.room_too_small"),
            "ASSIGN SEATS: {}",
            r.1
        );
        // Out of their part, p2 would be back in the hall, which has one seat.
        let r = w.save(&w.staff, &g, query, &v, one(on_b, &[])).await;
        assert_eq!(
            code(&r),
            (409, "occurrence.room_too_small"),
            "ASSIGN GROUP SEATS: {}",
            r.1
        );
    }
    w.set_again("occurrence.room_seats_policy", json!("warn"))
        .await;

    let b4 = json!({ "party_id": p[3], "role": "organiser" });
    let path = format!("/v1/occurrences/{on_a}/participants");
    w.ok("POST", &path, Some(b4)).await;
    let r = w.save(&w.staff, &g, "", &v, one(on_a, &[p[3]])).await;
    assert_eq!(
        code(&r),
        (409, "record.duplicate"),
        "ASSIGN OTHER ROLE: {}",
        r.1
    );
    w.done().await;
}

/// Staff who lead a group session are held to what their agency lets its tutor do on it.
#[tokio::test]
async fn staff_who_lead_the_group_are_held_to_a_tutors_limits() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tutor().await, w.tutor().await);
    let p = w.pupils(2).await;
    let g = w.group(&[(a, a), (b, p[0])]).await;
    let of = |t: Uuid| g.parts.iter().find(|x| x.1 == t).unwrap().0;
    w.add(of(b), p[1]).await;
    let j = w.propose(&g).await;
    w.db.bootstrap_member(w.tenant, ActorId(a), w.site, "coordinator", &[w.site])
        .await;
    let lead = w.s.auth.issue(w.tenant, ActorId(a), 86400).unwrap();
    let out = json!([{ "occurrence_id": of(b), "pupils": [] }]);
    let (st, r) = w.save(&lead, &g, "", &j["version"], out.clone()).await;
    assert_eq!(st, 403, "ASSIGN OWN GROUP: {r}");
    let (st, r) = w.save(&w.staff, &g, "", &j["version"], out).await;
    assert_eq!(st, 200, "{r}");
    w.done().await;
}

/// Nor is a split saved for a group too large to read.
#[tokio::test]
async fn a_group_too_large_to_read_is_not_saved() {
    let Some(w) = world_with(&[("assignment.read_max", json!(3))]).await else {
        return;
    };
    let a = w.tutor().await;
    let p = w.pupils(5).await;
    let g = w.group(&[(a, p[0])]).await;
    for who in &p[1..4] {
        w.add(g.id, *who).await;
    }
    let v = w.propose(&g).await["version"].clone();
    w.add(g.id, p[4]).await;
    let r = w.save(&w.staff, &g, "", &v, json!([])).await;
    assert_eq!(
        code(&r),
        (409, "assignment.too_large"),
        "ASSIGN TOO LARGE: {}",
        r.1
    );
    w.done().await;
}

/// One who leads a part adds people to it and takes people off it by two rights of their agency, each its own.
#[tokio::test]
async fn a_lead_adds_and_takes_off_by_two_rights() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tutor().await, w.tutor().await);
    let p = w.pupils(4).await;
    let g = w.group(&[(b, p[1]), (a, p[0])]).await;
    let of = |t: Uuid| g.parts.iter().find(|x| x.1 == t).unwrap().0;
    w.add(of(a), p[2]).await;
    w.add(g.id, p[3]).await;
    w.db.bootstrap_member(w.tenant, ActorId(a), w.site, "coordinator", &[w.site])
        .await;
    let lead = w.s.auth.issue(w.tenant, ActorId(a), 86400).unwrap();
    let v = w.propose(&g).await["version"].clone();
    let add = json!([{ "occurrence_id": of(a), "pupils": [p[2], p[3]] }]);
    let off = json!([{ "occurrence_id": of(a), "pupils": [] }, { "occurrence_id": of(b), "pupils": [p[2]] }]);
    for (adds, removes) in [(true, false), (false, true)] {
        w.set_again("occurrence.provider_adds_people", json!(adds))
            .await;
        w.set_again("occurrence.provider_removes_people", json!(removes))
            .await;
        for (what, parts, may) in [("ADDS", &add, adds), ("TAKES OFF", &off, removes)] {
            let (st, r) = w.save(&lead, &g, "?dry_run=true", &v, parts.clone()).await;
            let want = if may { 200 } else { 403 };
            assert_eq!(st, want, "ASSIGN LEAD {what} (adds {adds}): {r}");
        }
    }
    w.done().await;
}

/// A save that would make the group too large to read is refused before anything is written, not answered as refused
/// once it is.
#[tokio::test]
async fn a_save_that_makes_the_group_too_large_writes_nothing() {
    let Some(w) = world_with(&[("assignment.read_max", json!(3))]).await else {
        return;
    };
    let a = w.tutor().await;
    let p = w.pupils(4).await;
    let g = w.group(&[(a, p[0])]).await;
    for who in &p[1..] {
        w.add(g.id, *who).await;
    }
    let j = w.propose(&g).await;
    let part = |who: &[Uuid]| json!([{ "occurrence_id": g.parts[0].0, "pupils": who }]);
    for query in ["?dry_run=true", ""] {
        let r = w
            .save(&w.staff, &g, query, &j["version"], part(&p[1..2]))
            .await;
        assert_eq!(
            code(&r),
            (409, "assignment.too_large"),
            "ASSIGN GROWS TOO LARGE: {}",
            r.1
        );
    }
    assert_eq!(w.propose(&g).await, j, "a refused save wrote something");
    w.done().await;
}

/// A part takes the pupils of its own mode, where the agency asks it: not those of the group who take part in another.
#[tokio::test]
async fn a_part_takes_pupils_of_its_mode() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tutor().await, w.tutor().await);
    let p = w.pupils(3).await;
    let g = w.group(&[(a, p[0]), (b, p[1])]).await;
    w.add(g.id, p[2]).await;
    let of = |t: Uuid| g.parts.iter().find(|x| x.1 == t).unwrap().0;
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, actor_id, modes)
         VALUES ('{}', '{}', '{}', 'Ada', 'Low', 'learner', 'active', '{}', '[\"remote\"]')",
        w.tenant.0,
        Uuid::now_v7(),
        w.site,
        p[2]
    ))
    .await;
    let v = w.propose(&g).await["version"].clone();
    let parts = json!([{ "occurrence_id": of(a), "pupils": [p[2]] }]);
    w.set("occurrence.needs_person_mode", json!(["tutorial"]))
        .await;
    let r = w.save(&w.staff, &g, "", &v, parts.clone()).await;
    let want = (409, "occurrence.person_mode");
    assert_eq!(code(&r), want, "ASSIGN IN THE OTHER MODE: {}", r.1);
    w.set_again("occurrence.needs_person_mode", json!([])).await;
    let r = w.save(&w.staff, &g, "", &v, parts).await;
    assert_eq!(r.0, 200, "nothing asked: {}", r.1);
    w.done().await;
}
