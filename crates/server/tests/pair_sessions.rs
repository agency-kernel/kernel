//! A tutor plans a one-off session of one of their own active remote pairs (k-tutor-oneoff-session): the people, the
//! school and the mode are the pair's. Real database, real HTTP router, controlled clock.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, Record, Records, TenantId, Uuid, Value, Write};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// An agency with one school and its coordinator.
struct Agency {
    tenant: TenantId,
    site: Uuid,
    staff: String,
}

struct W {
    db: TestDb,
    s: Shared,
    a: Agency,
}

/// A remote pair at the school, and its tutor's token.
struct Pair {
    id: Uuid,
    tutor: Uuid,
    child: Uuid,
    tok: String,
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
    Some(W { db, s, a })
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
    async fn staff(&self, method: &str, path: &str, body: Option<J>) -> J {
        let (st, j) = send(&self.s, method, path, &self.a.staff, body).await;
        assert!((200..300).contains(&st), "{method} {path}: {st} {j}");
        j
    }

    async fn child(&self) -> Uuid {
        let at = Some(json!({ "site": self.a.site }));
        id(&self
            .staff("POST", "/test/scenarios/family_with_child", at)
            .await["child"])
    }

    async fn pair(&self) -> Pair {
        let at = Some(json!({ "site": self.a.site }));
        let t = self
            .staff("POST", "/test/scenarios/provider_ready", at)
            .await;
        let (tutor, child, p) = (id(&t["tutor"]), self.child().await, Uuid::now_v7());
        self.db
            .exec(&format!(
                "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, delivery_mode, provider_id,
                   beneficiary_id, starts_on, status)
                 VALUES ('{}', '{p}', '{}', 'Remote pair', '{}', 'remote', '{tutor}', '{child}', '2027-01-01', 'active')",
                self.a.tenant.0,
                self.a.site,
                Uuid::now_v7()
            ))
            .await;
        Pair {
            id: p,
            tutor,
            child,
            tok: t["token"].as_str().unwrap().into(),
        }
    }

    async fn allow(&self) {
        self.db
            .exec(&format!(
                "INSERT INTO config_values (tenant_id, id, key, value)
                 VALUES ('{}', '{}', 'occurrence.provider_plans', 'true')",
                self.a.tenant.0,
                Uuid::now_v7()
            ))
            .await;
    }

    async fn set(&self, p: &Pair, what: &str) {
        self.db
            .exec(&format!(
                "UPDATE engagements SET {what} WHERE id = '{}'",
                p.id
            ))
            .await;
    }

    async fn plan(&self, p: &Pair, tok: &str, more: J, query: &str) -> (u16, J) {
        let mut b =
            json!({ "starts_at": "2027-01-06T16:00:00Z", "ends_at": "2027-01-06T17:00:00Z" });
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        let path = format!("/v1/pairs/{}/sessions{query}", p.id);
        send(&self.s, "POST", &path, tok, Some(b)).await
    }

    /// The pair's tutor plans it, in a request that names `person` as whom they act for (a preview).
    async fn plan_acting_for(&self, p: &Pair, person: Uuid) -> (u16, J) {
        let b = json!({ "starts_at": "2027-01-06T16:00:00Z", "ends_at": "2027-01-06T17:00:00Z" });
        let req = Request::builder()
            .method("POST")
            .uri(format!("/v1/pairs/{}/sessions?dry_run=true", p.id))
            .header("authorization", format!("Bearer {}", p.tok))
            .header("x-acting-for", person.to_string())
            .header("content-type", "application/json")
            .body(Body::from(b.to_string()))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn sessions(&self) -> i64 {
        self.db.scalar("SELECT count(*) FROM occurrences").await
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

/// The session is the pair's: its people, its school, its mode, its title unless one is given. A preview keeps
/// nothing. The general route stays closed to the tutor.
#[tokio::test]
async fn a_tutor_plans_a_session_of_their_own_remote_pair() {
    let Some(w) = world().await else { return };
    let p = w.pair().await;
    w.allow().await;
    let (st, j) = w.plan(&p, &p.tok, json!({}), "?dry_run=true").await;
    assert_eq!(
        (st, &j["dry_run"]),
        (200, &json!(true)),
        "HELD TO THE LISTS OF PEOPLE: {j}"
    );
    assert_eq!(w.sessions().await, 0, "a preview plans nothing");

    let (st, j) = w.plan(&p, &p.tok, json!({}), "").await;
    assert_eq!(st, 201, "{j}");
    let path = format!("/v1/records/occurrence/{}", id(&j["id"]));
    let (st, o) = send(&w.s, "GET", &path, &p.tok, None).await;
    assert_eq!(st, 200, "the tutor reads the session they planned: {o}");
    for (field, want) in [
        ("provider_id", json!(p.tutor)),
        ("beneficiary_id", json!(p.child)),
        ("site_id", json!(w.a.site)),
        ("engagement_id", json!(p.id)),
        ("delivery_mode", json!("remote")),
        ("kind", json!("tutorial")),
        ("status", json!("planned")),
        ("title", json!("Remote pair")),
    ] {
        assert_eq!(o[field], want, "{field} is the pair's");
    }
    let later = json!({ "title": "Algebra", "starts_at": "2027-01-07T16:00:00Z", "ends_at": "2027-01-07T17:00:00Z" });
    let (st, j) = w.plan(&p, &p.tok, later, "").await;
    assert_eq!((st, &j["title"]), (201, &json!("Algebra")), "{j}");

    // Nobody else can be named: neither here nor on the route staff use.
    let other = w.child().await;
    for (field, v) in [
        ("beneficiary_id", json!(other)),
        ("provider_id", json!(other)),
        ("site_id", json!(other)),
        ("delivery_mode", json!("in_person")),
        ("engagement_id", json!(other)),
    ] {
        let (st, _) = w.plan(&p, &p.tok, json!({ field: v }), "").await;
        assert_eq!(st, 422, "a body that names {field} is taken");
    }
    let b = json!({
        "site_id": w.a.site, "provider_id": p.tutor, "beneficiary_id": p.child, "title": "Direct",
        "starts_at": "2027-01-08T16:00:00Z", "ends_at": "2027-01-08T17:00:00Z", "delivery_mode": "remote",
    });
    let (st, j) = send(&w.s, "POST", "/v1/occurrences", &p.tok, Some(b)).await;
    assert_eq!(st, 403, "a tutor creates sessions as staff do: {j}");
    assert_eq!(w.sessions().await, 2);
    w.done().await;
}

/// Refused: a pair that is not the caller's, one that is paused or ended, one in person, one with no school, and any
/// where the agency leaves the planning to staff.
#[tokio::test]
async fn a_pair_that_is_not_theirs_live_and_remote_is_refused() {
    let Some(w) = world().await else { return };
    let (p, other) = (w.pair().await, w.pair().await);
    let (st, j) = w.plan(&p, &p.tok, json!({}), "").await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("engagement.staff_plan")),
        "a tutor plans where it was not switched on: {j}"
    );
    w.allow().await;

    let (st, j) = w.plan(&p, &other.tok, json!({}), "").await;
    assert_eq!(
        st, 404,
        "another tutor's pair is told from an unknown one: {j}"
    );
    let far = agency(&w.db, &w.s).await;
    let (st, j) = w.plan(&p, &far.staff, json!({}), "").await;
    assert_eq!(st, 404, "a pair of another agency is reached: {j}");
    let (st, j) = w.plan(&p, &w.a.staff, json!({}), "").await;
    assert_eq!(st, 403, "someone who only sees the pair plans it here: {j}");
    // Their own pair, while they act for a colleague: the session would be made in the colleague's name.
    let sql = format!(
        "INSERT INTO delegations (tenant_id, id, actor_id, subject_id, org_unit_id)
         VALUES ('{}', gen_random_uuid(), '{}', '{}', '{}')",
        w.a.tenant.0, p.tutor, other.tutor, w.a.site
    );
    w.db.exec(&sql).await;
    let (st, j) = w.plan_acting_for(&p, other.tutor).await;
    assert_eq!(st, 403, "PLANNED WHILE ACTING FOR SOMEONE ELSE: {j}");
    for (what, back, code) in [
        (
            "status = 'paused'",
            "status = 'active'",
            "engagement.not_active",
        ),
        (
            "status = 'ended'",
            "status = 'active'",
            "engagement.not_active",
        ),
        (
            "delivery_mode = 'in_person'",
            "delivery_mode = 'remote'",
            "engagement.not_remote",
        ),
    ] {
        w.set(&p, what).await;
        let (st, j) = w.plan(&p, &p.tok, json!({}), "").await;
        assert_eq!(
            (st, &j["code"]),
            (409, &json!(code)),
            "a pair with {what}: {j}"
        );
        w.set(&p, back).await;
    }
    w.set(&p, "site_id = NULL").await;
    let (st, j) = w.plan(&p, &p.tok, json!({}), "").await;
    assert_eq!(
        (st, &j["code"]),
        (422, &json!("engagement.site_required")),
        "{j}"
    );
    assert_eq!(w.sessions().await, 0, "a refused session is kept");
    w.done().await;
}

/// The checks of a new session hold: a time to come, a day the school is open, the tutor's commitment. A clash names
/// the sessions the tutor sees and only counts the pupil's others.
#[tokio::test]
async fn a_planned_session_meets_every_check_and_a_clash_names_only_what_the_tutor_sees() {
    let Some(w) = world().await else { return };
    let (p, other) = (w.pair().await, w.pair().await);
    w.allow().await;
    let past = json!({ "starts_at": "2026-12-01T09:00:00Z", "ends_at": "2026-12-01T10:00:00Z" });
    let (st, j) = w.plan(&p, &p.tok, past, "").await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("occurrence.planned_in_past")),
        "{j}"
    );

    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, actor_id,
           engagement_starts_on, engagement_months)
         VALUES ('{}', '{}', '{}', 'Ada', 'Low', 'tutor', 'active', '{}', '2026-09-01', 3)",
        w.a.tenant.0,
        Uuid::now_v7(),
        w.a.site,
        p.tutor
    ))
    .await;
    let commit = |to: &str| {
        format!(
            "UPDATE individuals SET engagement_custom_end_on = '{to}' WHERE actor_id = '{}'",
            p.tutor
        )
    };
    w.db.exec(&commit("2027-01-05")).await;
    let (st, j) = w.plan(&p, &p.tok, json!({}), "").await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("occurrence.outside_commitment")),
        "a tutor plans past their commitment: {j}"
    );
    w.db.exec(&commit("2027-06-30")).await;
    w.set(&p, "commitment_ends_on = '2027-01-05'").await;
    let (st, j) = w.plan(&p, &p.tok, json!({}), "").await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("occurrence.outside_commitment")),
        "A TUTOR PLANS PAST THE PAIR'S LAST DAY: {j}"
    );
    w.set(&p, "commitment_ends_on = NULL").await;

    // The pupil's session with another tutor, then one of this tutor's own.
    for (tutor, child, sees) in [(other.tutor, p.child, false), (p.tutor, other.child, true)] {
        let j = w
            .staff("POST", "/v1/occurrences", Some(json!({
                "site_id": w.a.site, "provider_id": tutor, "beneficiary_id": child, "title": "Taken",
                "starts_at": "2027-01-06T16:30:00Z", "ends_at": "2027-01-06T17:30:00Z",
                "delivery_mode": "in_person",
            })))
            .await;
        let taken = id(&j["id"]);
        let (st, j) = w.plan(&p, &p.tok, json!({}), "").await;
        assert_eq!(st, 409, "a taken slot is planned: {j}");
        let named: Vec<&J> = j["params"]["conflicts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| &c["id"])
            .collect();
        let want = if sees { vec![json!(taken)] } else { vec![] };
        assert_eq!(
            named,
            want.iter().collect::<Vec<_>>(),
            "the clashes the tutor is told of: {j}"
        );
        assert_eq!(
            j["params"]["hidden"],
            json!(if sees { 0 } else { 1 }),
            "{j}"
        );
        let cancel = format!("/v1/commands/occurrences/{taken}/cancel");
        w.staff(
            "POST",
            &cancel,
            Some(json!({ "inputs": { "reason": "site_closed" } })),
        )
        .await;
    }
    let (st, j) = w.plan(&p, &p.tok, json!({}), "").await;
    assert_eq!(st, 201, "{j}");
    w.done().await;
}

/// What the principal `pair_planner` may write, whatever the module asks: a remote tutorial, naming an active remote
/// pair or none.
#[tokio::test]
async fn the_planner_writes_remote_tutorials_of_active_remote_pairs_only() {
    let Some(w) = world().await else { return };
    let p = w.pair().await;
    let planner =
        kernel::automations::principal_ctx(w.a.tenant, mod_occurrences::own_pairs::PRINCIPAL);
    let write = async |mode: &str, kind: &str| {
        let at = |t: &str| Value::Time(t.parse().unwrap());
        let fields = Record::from([
            ("id".to_string(), Value::Uuid(Uuid::now_v7())),
            ("site_id".into(), Value::Uuid(w.a.site)),
            ("provider_id".into(), Value::Uuid(p.tutor)),
            ("beneficiary_id".into(), Value::Uuid(p.child)),
            ("engagement_id".into(), Value::Uuid(p.id)),
            ("title".into(), Value::Text("Maths".into())),
            ("delivery_mode".into(), Value::Text(mode.into())),
            ("kind".into(), Value::Text(kind.into())),
            ("starts_at".into(), at("2027-01-06T16:00:00Z")),
            ("ends_at".into(), at("2027-01-06T17:00:00Z")),
        ]);
        let new = Write::Create {
            entity: "occurrences".into(),
            fields,
        };
        let done = w.s.kernel.dry_run(&planner, vec![new]).await;
        done.map(|_| ()).map_err(|e| e.reason().code.to_string())
    };
    assert_eq!(
        write("remote", "tutorial").await,
        Ok(()),
        "what the module writes"
    );
    let no = || Err("access.forbidden".to_string());
    assert_eq!(
        write("in_person", "tutorial").await,
        no(),
        "THE PLANNER CREATES A SESSION AT THE SCHOOL"
    );
    assert_eq!(
        write("remote", "meeting").await,
        no(),
        "THE PLANNER CREATES A MEETING"
    );
    for (what, back) in [
        ("status = 'paused'", "status = 'active'"),
        ("status = 'ended'", "status = 'active'"),
        ("delivery_mode = 'in_person'", "delivery_mode = 'remote'"),
    ] {
        w.set(&p, what).await;
        assert_eq!(
            write("remote", "tutorial").await,
            Err("field.ref_not_found".into()),
            "THE PLANNER NAMES A PAIR WITH {what}"
        );
        w.set(&p, back).await;
    }
    w.done().await;
}

/// The setting is the pair's school's: one school lets its tutors plan, another leaves it to staff.
#[tokio::test]
async fn each_school_says_whether_its_tutors_plan() {
    let Some(w) = world().await else { return };
    let (here, there) = (w.pair().await, w.pair().await);
    let school = Uuid::new_v4();
    w.db.add_org_named(w.a.tenant, &[(school, None, "Other")])
        .await;
    w.set(&there, &format!("site_id = '{school}'")).await;
    let sql = format!(
        "INSERT INTO org_unit_config_values (tenant_id, id, org_unit_id, key, value)
         VALUES ('{}', '{}', '{}', 'occurrence.provider_plans', 'true')",
        w.a.tenant.0,
        Uuid::now_v7(),
        w.a.site
    );
    w.db.exec(&sql).await;
    let (st, j) = w.plan(&here, &here.tok, json!({}), "?dry_run=true").await;
    assert_eq!(st, 200, "THE SCHOOL'S OWN ANSWER IS NOT READ: {j}");
    let (st, j) = w.plan(&there, &there.tok, json!({}), "?dry_run=true").await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("engagement.staff_plan")),
        "{j}"
    );
    w.done().await;
}
