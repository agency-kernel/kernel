//! Drop-in sessions (f-permanences): offered only to whom one of their animators follows, for their audience, while
//! they are under way or to come; nobody else is told they exist. Real database, real HTTP router, controlled clock.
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
    staff_id: Uuid,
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
    let staff_id = staff;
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
        staff_id,
    }
}

async fn send(s: &Shared, method: &str, path: &str, tok: &str, body: Option<J>) -> (u16, J) {
    let req = Request::builder()
        .method(method)
        .uri(path)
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

    async fn clock(&self, a: &Agency, at: &str) {
        self.ok(a, "POST", "/test/clock", Some(json!({ "set": at })))
            .await;
        self.ok(a, "POST", "/test/timers/run", None).await;
    }

    fn token(&self, a: &Agency, who: Uuid) -> String {
        self.s
            .auth
            .issue(a.tenant, ActorId(who), 86400 * 60)
            .unwrap()
    }

    /// A guardian of new children of the school: them, their token and the children.
    async fn parent_of(&self, a: &Agency, n: usize) -> (Uuid, String, Vec<Uuid>) {
        let mut children = vec![];
        for _ in 0..n {
            children.push(self.member(a, "learner").await.0);
        }
        let (who, tok) = self.guardian(a, &children).await;
        (who, tok, children)
    }

    async fn guardian(&self, a: &Agency, children: &[Uuid]) -> (Uuid, String) {
        let who = Uuid::new_v4();
        self.db
            .add_guardian(a.tenant, ActorId(who), a.site, children)
            .await;
        (who, self.token(a, who))
    }

    /// Someone new at the agency's school in `role`, and their token.
    async fn member(&self, a: &Agency, role: &str) -> (Uuid, String) {
        let who = Uuid::new_v4();
        self.db
            .bootstrap_member(a.tenant, ActorId(who), a.site, role, &[])
            .await;
        (who, self.token(a, who))
    }

    /// The record of `who` of `kind`, followed by the staff person whose record is `by`.
    async fn person(&self, a: &Agency, who: Uuid, kind: &str, by: Option<Uuid>) -> Uuid {
        let id = Uuid::now_v7();
        let by = by.map_or("NULL".to_string(), |b| format!("'{b}'"));
        self.db
            .exec(&format!(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, actor_id, managed_by) \
                 VALUES ('{}', '{id}', '{}', 'Ada', 'Low', '{kind}', 'active', '{who}', {by})",
                a.tenant.0, a.site
            ))
            .await;
        id
    }

    /// A drop-in for `audience` at `start` for an hour, animated by `animator`; `more` on top.
    async fn plan(
        &self,
        a: &Agency,
        audience: &str,
        start: &str,
        animator: Uuid,
        more: J,
    ) -> (u16, J) {
        let end = start
            .parse::<kernel_api::DateTime<kernel_api::Utc>>()
            .unwrap()
            + std::time::Duration::from_secs(3600);
        let mut b = json!({ "site_id": a.site, "provider_id": animator, "title": "Drop in", "starts_at": start,
            "ends_at": end.to_rfc3339(), "delivery_mode": "remote", "kind": "drop_in", "audience": audience,
            "max_participants": 3, "organisers": [animator] });
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        send(&self.s, "POST", "/v1/occurrences", &a.staff, Some(b)).await
    }

    async fn drop_in(&self, a: &Agency, audience: &str, start: &str, animator: Uuid) -> Uuid {
        let (st, j) = self.plan(a, audience, start, animator, json!({})).await;
        assert_eq!(st, 201, "{j}");
        id(&j["id"])
    }

    /// What `tok` is offered (acting for `child` when given): the ids under way, and the next one's.
    async fn offered(&self, tok: &str, child: Option<Uuid>) -> (Vec<Uuid>, Option<Uuid>) {
        let (st, j) = self.get(tok, child, "/v1/drop-ins").await;
        assert_eq!(st, 200, "{j}");
        let current = j["current"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| id(&s["id"]))
            .collect();
        (current, j["next"].get("id").map(id))
    }

    /// The answer's status to `tok` asking for the drop-in `d` (acting for `child` when given).
    async fn seen(&self, tok: &str, child: Option<Uuid>, d: Uuid) -> u16 {
        self.get(tok, child, &format!("/v1/drop-ins/{d}")).await.0
    }

    async fn get(&self, tok: &str, child: Option<Uuid>, path: &str) -> (u16, J) {
        let mut req = Request::builder()
            .uri(path)
            .header("authorization", format!("Bearer {tok}"));
        if let Some(c) = child {
            req = req.header("x-acting-for", c.to_string());
        }
        let resp = app(self.s.clone())
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let st = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }
}

#[tokio::test]
async fn a_drop_in_is_offered_only_to_whom_its_animator_follows_until_it_closes() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (coach, _) = w.member(a, "remote_coordinator").await;
    let (other, _) = w.member(a, "remote_coordinator").await;
    let coach_rec = w.person(a, coach, "staff", None).await;
    let other_rec = w.person(a, other, "staff", None).await;
    let (tutor, tok) = w.member(a, "tutor").await;
    w.person(a, tutor, "tutor", Some(coach_rec)).await;
    let (elsewhere, stranger) = w.member(a, "tutor").await;
    w.person(a, elsewhere, "tutor", Some(other_rec)).await;
    let d = w.drop_in(a, "tutors", "2027-01-02T14:00:00Z", coach).await;
    // Another agency's tutor, followed there by someone, is told nothing of it.
    let (theirs, _) = w.member(&w.b, "remote_coordinator").await;
    let theirs = w.person(&w.b, theirs, "staff", None).await;
    let (foreign, outsider) = w.member(&w.b, "tutor").await;
    w.person(&w.b, foreign, "tutor", Some(theirs)).await;

    assert_eq!(
        w.offered(&tok, None).await,
        (vec![], Some(d)),
        "TO COME, FOR WHOM ITS ANIMATOR FOLLOWS"
    );
    assert_eq!(
        w.offered(&stranger, None).await,
        (vec![], None),
        "OFFERED TO WHOM ANOTHER PERSON FOLLOWS"
    );
    let path = format!("/v1/drop-ins/{d}");
    let (st, j) = w.get(&tok, None, &path).await;
    assert_eq!(
        (st, j["places"].clone(), j["audience"].clone()),
        (200, json!(3), json!("tutors")),
        "{j}"
    );
    let (st, j) = w.get(&stranger, None, &path).await;
    assert_eq!(st, 404, "ONE NOT OFFERED IS TOLD OF: {j}");
    assert_eq!(
        w.offered(&outsider, None).await,
        (vec![], None),
        "OFFERED TO ANOTHER AGENCY"
    );
    let (st, j) = w.get(&outsider, None, &path).await;
    assert_eq!(st, 404, "ANOTHER AGENCY IS TOLD OF ONE: {j}");

    w.clock(a, "2027-01-02T14:30:00Z").await;
    assert_eq!(w.offered(&tok, None).await, (vec![d], None), "UNDER WAY");
    // Past its planned end it is still under way, until the clock closes it two hours later.
    w.clock(a, "2027-01-02T16:30:00Z").await;
    assert_eq!(
        w.offered(&tok, None).await,
        (vec![d], None),
        "CLOSED AT ITS PLANNED END"
    );
    w.clock(a, "2027-01-02T17:00:00Z").await;
    assert_eq!(
        w.offered(&tok, None).await,
        (vec![], None),
        "OFFERED AFTER THE CLOCK CLOSED IT"
    );
    let (st, _) = w.get(&tok, None, &path).await;
    assert_eq!(st, 404);
}

#[tokio::test]
async fn a_family_is_offered_the_drop_ins_for_families_that_their_childs_follower_animates() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (coach, _) = w.member(a, "remote_coordinator").await;
    let coach_rec = w.person(a, coach, "staff", None).await;
    let (parent, tok, kids) = w.parent_of(a, 1).await;
    w.person(a, parent, "guardian", None).await;
    w.person(a, kids[0], "learner", Some(coach_rec)).await;
    let tutors = w.drop_in(a, "tutors", "2027-01-02T14:00:00Z", coach).await;
    let families = w
        .drop_in(a, "guardians", "2027-01-02T16:00:00Z", coach)
        .await;

    let (current, next) = w.offered(&tok, None).await;
    assert_ne!(
        next,
        Some(tutors),
        "A DROP-IN FOR ANOTHER AUDIENCE IS OFFERED"
    );
    assert_eq!(
        (current, next),
        (vec![], Some(families)),
        "THEIR CHILD'S FOLLOWER'S DROP-IN IS NOT OFFERED"
    );
    assert_eq!(
        w.offered(&tok, Some(kids[0])).await,
        (vec![], Some(families)),
        "NOT FOR THE CHILD THEY ACT FOR"
    );
    let (st, _) = w.get(&tok, None, &format!("/v1/drop-ins/{tutors}")).await;
    assert_eq!(st, 404, "A DROP-IN FOR TUTORS IS TOLD TO A FAMILY");
}

#[tokio::test]
async fn a_drop_in_is_by_video_for_an_audience_with_a_number_of_visits_and_an_animator() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (coach, _) = w.member(a, "remote_coordinator").await;
    let at = "2027-01-02T14:00:00Z";
    for (more, code) in [
        (
            json!({ "delivery_mode": "in_person" }),
            "occurrence.drop_in_incomplete",
        ),
        (json!({ "audience": null }), "occurrence.drop_in_incomplete"),
        (
            json!({ "max_participants": null }),
            "occurrence.drop_in_incomplete",
        ),
        (json!({ "organisers": [] }), "occurrence.organiser_required"),
    ] {
        let (st, j) = w.plan(a, "tutors", at, coach, more.clone()).await;
        assert!(
            st >= 400 && j.to_string().contains(code),
            "NOT REFUSED WITH {code}: {more}: {st} {j}"
        );
    }
}

/// What is never offered, by the rules the module doc names (review rev8 #488): to a pupil signed in alone the
/// drop-ins for families, to someone who names a child that is not theirs anything, and to anyone a cancelled or closed
/// drop-in, one its follower left or only watches, or a session of another kind; and the list is cut after its filters.
#[tokio::test]
async fn a_drop_in_is_offered_by_its_rules_only() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let (coach, _) = w.member(a, "remote_coordinator").await;
    let coach_rec = w.person(a, coach, "staff", None).await;
    let (other, _) = w.member(a, "remote_coordinator").await;
    let (tutor, tok) = w.member(a, "tutor").await;
    w.person(a, tutor, "tutor", Some(coach_rec)).await;
    let (pupil, pupil_tok) = w.member(a, "learner").await;
    w.person(a, pupil, "learner", Some(coach_rec)).await;
    let (parent, parent_tok) = w.guardian(a, &[pupil]).await;
    w.person(a, parent, "guardian", None).await;
    let families = w
        .drop_in(a, "guardians", "2027-01-03T14:00:00Z", coach)
        .await;
    assert_eq!(
        w.seen(&parent_tok, Some(pupil), families).await,
        200,
        "a family acting for its child"
    );
    assert_eq!(
        w.offered(&pupil_tok, None).await,
        (vec![], None),
        "A PUPIL SIGNED IN ALONE IS TOLD OF THE DROP-INS FOR FAMILIES"
    );
    // Someone who names a child that is not theirs is refused before anything is read.
    let (_, stranger) = w.member(a, "tutor").await;
    let (st, j) = w.get(&stranger, Some(pupil), "/v1/drop-ins").await;
    assert!(
        st == 403 || st == 404,
        "SOMEONE ACTS FOR ANOTHER FAMILY'S CHILD: {st} {j}"
    );

    // One for tutors per rule, each on a day of its own; then the rule is broken on it in the database.
    let at = |day: u32| format!("2027-01-{day:02}T14:00:00Z");
    let cancelled = w.drop_in(a, "tutors", &at(4), coach).await;
    w.db.exec(&format!(
        "UPDATE occurrences SET status = 'cancelled' WHERE id = '{cancelled}'"
    ))
    .await;
    let closed = w.drop_in(a, "tutors", &at(5), coach).await;
    w.db.exec(&format!(
        "UPDATE occurrences SET closed_at = now() WHERE id = '{closed}'"
    ))
    .await;
    let left = w.drop_in(a, "tutors", &at(6), coach).await;
    w.db.exec(&format!(
        "UPDATE participations SET status = 'removed' WHERE occurrence_id = '{left}' AND party_id = '{coach}'"
    ))
    .await;
    let watched = w.drop_in(a, "tutors", &at(7), coach).await;
    w.db.exec(&format!(
        "UPDATE participations SET role = 'observer' WHERE occurrence_id = '{watched}' AND party_id = '{coach}'"
    ))
    .await;
    let meeting = w.drop_in(a, "tutors", &at(8), coach).await;
    w.db.exec(&format!(
        "UPDATE occurrences SET kind = 'meeting' WHERE id = '{meeting}'"
    ))
    .await;
    for (d, why) in [
        (cancelled, "A CANCELLED DROP-IN IS OFFERED"),
        (closed, "A CLOSED DROP-IN IS OFFERED"),
        (left, "A DROP-IN ITS FOLLOWER LEFT IS OFFERED"),
        (watched, "A DROP-IN ITS FOLLOWER ONLY WATCHES IS OFFERED"),
        (meeting, "A SESSION OF ANOTHER KIND IS OFFERED"),
    ] {
        assert_eq!(w.seen(&tok, None, d).await, 404, "{why}");
    }
    assert_eq!(
        w.offered(&tok, None).await,
        (vec![], None),
        "one of them is listed"
    );

    // The list is cut after its filters: others' drop-ins first do not hide the tutor's own.
    w.s.kernel
        .set_tenant_setting(
            &kernel_api::RequestCtx::user(a.tenant, ActorId(a.staff_id)),
            "queue.listed_max",
            json!(2),
        )
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    w.drop_in(a, "tutors", &at(9), other).await;
    w.drop_in(a, "tutors", "2027-01-09T16:00:00Z", other).await;
    let own = w.drop_in(a, "tutors", &at(10), coach).await;
    assert_eq!(
        w.offered(&tok, None).await,
        (vec![], Some(own)),
        "A FOLLOWER'S DROP-IN IS CUT BY OTHERS'"
    );
}
