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
