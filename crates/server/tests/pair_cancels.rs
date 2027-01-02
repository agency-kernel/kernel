//! A tutor who cancels too often: who is told, once each time, with each agency's own numbers (docs/automations.md,
//! "N in a row, or N of the last M"). Real database, real HTTP router, controlled clock.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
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
    staff_id: Uuid,
    tutor: Uuid,
    child: Uuid,
    parent: Uuid,
}

async fn world() -> Option<W> {
    let m = manifest::tutoring();
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site, staff) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (site, Some(net))]).await;
    db.bootstrap_admin(tenant, ActorId(staff), net, &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(staff), net, "test_admin", &[net])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s = Arc::new(AppState {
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
    let mut w = W {
        db,
        s,
        tenant,
        site,
        staff_id: staff,
        tutor: Uuid::nil(),
        child: Uuid::nil(),
        parent: Uuid::nil(),
    };
    w.at("2027-01-04T10:00:00Z").await;
    let at = Some(json!({ "site": site }));
    let t = w
        .ok("POST", "/test/scenarios/provider_ready", at.clone())
        .await;
    let f = w.ok("POST", "/test/scenarios/family_with_child", at).await;
    w.tutor = id(&t["tutor"]);
    w.child = id(&f["child"]);
    w.parent = id(&f["parent"]);
    Some(w)
}

fn id(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

impl W {
    async fn ok(&self, method: &str, path: &str, body: Option<J>) -> J {
        self.ok_as(self.staff_id, method, path, body).await
    }

    async fn ok_as(&self, who: Uuid, method: &str, path: &str, body: Option<J>) -> J {
        let token = self.s.auth.issue(self.tenant, ActorId(who), 3600).unwrap();
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(body.map_or(Body::empty(), |j| Body::from(j.to_string())))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let j = serde_json::from_slice(&bytes).unwrap_or(J::Null);
        assert!(st.is_success(), "{method} {path}: {st} {j}");
        j
    }

    /// Sets the clock and runs what is due.
    async fn at(&self, now: &str) {
        self.ok("POST", "/test/clock", Some(json!({ "set": now })))
            .await;
        self.run().await;
    }

    async fn setting(&self, key: &str, v: J) {
        let ctx = kernel_api::RequestCtx::user(self.tenant, ActorId(self.staff_id));
        let k = &self.s.kernel;
        k.set_tenant_setting(&ctx, key, v).await.unwrap();
    }

    async fn run(&self) {
        let j = self.ok("POST", "/test/timers/run", Some(json!({}))).await;
        assert_eq!(j["jobs"]["dead"], json!(0), "{j}");
    }

    /// A session on 4 January 2027, 16:00 to 17:00 UTC, with `extra` over an in-person tutorial's fields.
    async fn session(&self, extra: J) -> Uuid {
        let mut b = json!({ "site_id": self.site, "provider_id": self.tutor, "beneficiary_id": self.child,
            "title": "Maths", "starts_at": "2027-01-04T16:00:00Z", "ends_at": "2027-01-04T17:00:00Z",
            "delivery_mode": "in_person" });
        for (k, v) in extra.as_object().unwrap() {
            b[k] = v.clone();
        }
        id(&self.ok("POST", "/v1/occurrences", Some(b)).await["id"])
    }
}

impl W {
    /// How many times each person was told `template`, by person.
    async fn told(&self, template: &str) -> BTreeMap<Uuid, usize> {
        self.told_key(&format!("message.pair.{template}")).await
    }

    async fn told_key(&self, key: &str) -> BTreeMap<Uuid, usize> {
        let j = self.ok("GET", "/test/messages", None).await;
        let mut n = BTreeMap::new();
        for m in j["items"].as_array().unwrap() {
            if m["template"] == json!(key) {
                *n.entry(id(&m["to"])).or_default() += 1;
            }
        }
        n
    }

    /// A remote session of `pair` on a day of February 2027.
    async fn day(&self, pair: Uuid, d: u32) -> Uuid {
        self.day_in("remote", pair, d).await
    }
    async fn day_in(&self, mode: &str, pair: Uuid, d: u32) -> Uuid {
        self.session(json!({ "delivery_mode": mode, "engagement_id": pair,
            "starts_at": format!("2027-02-{d:02}T16:00:00Z"), "ends_at": format!("2027-02-{d:02}T17:00:00Z") }))
            .await
    }

    /// An active remote pair of the tutor and the pupil.
    async fn pair(&self, mode: &str) -> (Uuid, Uuid) {
        let (p, referent) = (Uuid::new_v4(), Uuid::new_v4());
        self.db
            .bootstrap_member(self.tenant, ActorId(referent), self.site, "referent", &[])
            .await;
        for who in [self.tutor, referent] {
            self.db
                .exec(&format!(
                    "INSERT INTO contact_points (tenant_id, id, party_id, channel, value, verified, purposes, preferred, opted_out) \
                     SELECT '{t}', gen_random_uuid(), '{who}', 'email', '{who}@example.test', true, '[\"session_updates\"]', true, false \
                     WHERE NOT EXISTS (SELECT 1 FROM contact_points WHERE tenant_id = '{t}' AND party_id = '{who}' AND channel = 'email')",
                    t = self.tenant.0
                ))
                .await;
        }
        self.db
            .exec(&format!(
                "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, referent_id, status, starts_on, delivery_mode) \
                 VALUES ('{}', '{p}', '{}', 'Maths', gen_random_uuid(), '{}', '{}', '{referent}', 'active', '2026-12-01', '{mode}')",
                self.tenant.0, self.site, self.tutor, self.child
            ))
            .await;
        (p, referent)
    }
}

impl W {
    async fn cancelled_by(&self, who: Uuid, session: Uuid) {
        self.cancels(who, session).await;
        self.run().await;
    }

    /// The cancel alone: what it planned has not run yet.
    async fn cancels(&self, who: Uuid, session: Uuid) {
        let path = format!("/v1/records/occurrence/{session}/cancel");
        let b = json!({ "inputs": { "reason": "other", "detail": "Told by phone" } });
        self.ok_as(who, "POST", &path, Some(b)).await;
    }
}

fn once(who: &[Uuid]) -> BTreeMap<Uuid, usize> {
    who.iter().map(|w| (*w, 1)).collect()
}

/// Two in a row, those staff cancelled passed over: the tutor and whoever follows the pair, each in the app and by email,
/// once; nobody else unless the agency asks. Not for staff's own cancels, nor at the numbers of another agency.
#[tokio::test]
async fn a_tutor_who_cancels_in_a_row_is_told_and_so_is_the_referent() {
    let Some(a) = world().await else { return };
    let Some(b) = world().await else { return };
    b.setting("occurrence.provider_cancel_row", json!(3)).await;
    let ((p, follows), (q, _)) = (a.pair("remote").await, b.pair("remote").await);
    let (mut of_a, mut of_b) = (vec![], vec![]);
    for d in 1..=4 {
        of_a.push(a.day(p, d).await);
        of_b.push(b.day(q, d).await);
    }
    a.cancelled_by(a.staff_id, of_a[1]).await;
    a.cancelled_by(a.staff_id, of_a[2]).await;
    let none = BTreeMap::new();
    assert_eq!(
        a.told("cancels_in_a_row").await,
        none,
        "STAFF cancelled these"
    );
    a.cancelled_by(a.tutor, of_a[0]).await;
    assert_eq!(
        a.told("cancels_in_a_row").await,
        none,
        "one is not in a row"
    );
    a.cancelled_by(a.tutor, of_a[3]).await;
    let both = |who: Uuid| BTreeMap::from([(who, 2)]);
    assert_eq!(
        a.told("cancels_in_a_row").await,
        both(a.tutor),
        "the TUTOR, in the app and by email"
    );
    assert_eq!(
        a.told("cancels_often_followed").await,
        both(follows),
        "WHOEVER FOLLOWS the pair, in the app and by email"
    );
    assert_eq!(a.told("cancels_often").await, none, "one alert, not two");
    assert_eq!(
        a.told("cancels_often_staff").await,
        none,
        "coordinators only when the agency ASKS"
    );
    for s in &of_b[..2] {
        b.cancelled_by(b.tutor, *s).await;
    }
    assert_eq!(
        b.told("cancels_in_a_row").await,
        none,
        "its agency says THREE"
    );
}

/// Three of the last eight that have begun, with sessions held in between, tell the window's message alone; coordinators
/// have it too where the agency asks, and an agency may leave the referent out.
#[tokio::test]
async fn a_tutor_who_cancels_often_among_the_last_is_told_when_the_time_comes() {
    let Some(w) = world().await else { return };
    let asks = json!({ "message.pair.cancels_often_staff": { "in_app": "in_app" } });
    w.setting("messaging.channels", asks).await;
    let off = json!(["message.pair.cancels_often_followed"]);
    w.setting("messaging.off", off).await;
    let (p, _) = w.pair("remote").await;
    let mut all = vec![];
    for d in 1..=6 {
        all.push(w.day(p, d).await);
    }
    for i in [0, 2, 4] {
        w.cancelled_by(w.tutor, all[i]).await;
    }
    let none = BTreeMap::new();
    assert_eq!(
        w.told("cancels_often").await,
        none,
        "their time has not COME"
    );
    w.at("2027-02-05T16:30:00Z").await;
    assert_eq!(
        w.told("cancels_often").await,
        BTreeMap::from([(w.tutor, 2)]),
        "the third of the last ones, WHEN ITS TIME CAME"
    );
    assert_eq!(
        w.told("cancels_often_staff").await,
        once(&[w.staff_id]),
        "a copy the agency ASKED for"
    );
    let left_out = w.told("cancels_often_followed").await;
    assert_eq!(left_out, none, "the agency SWITCHED it OFF");
    assert_eq!(w.told("cancels_in_a_row").await, none, "one alert, not two");
}

/// Only a remote pair that goes on, and never the tutor as their own referent.
#[tokio::test]
async fn a_pair_on_site_or_followed_by_its_tutor_is_not_told_of() {
    let Some(w) = world().await else { return };
    let (p, _) = w.pair("in_person").await;
    let (q, _) = w.pair("remote").await;
    let own = format!("UPDATE engagements SET referent_id = provider_id WHERE id = '{q}'");
    w.db.exec(&own).await;
    for (mode, pair, d) in [
        ("in_person", p, 1),
        ("in_person", p, 2),
        ("remote", q, 8),
        ("remote", q, 9),
    ] {
        let s = w.day_in(mode, pair, d).await;
        w.cancelled_by(w.tutor, s).await;
    }
    assert_eq!(
        w.told("cancels_in_a_row").await,
        BTreeMap::from([(w.tutor, 2)]),
        "a pair ON SITE is told of too"
    );
    // The third of each: the pair at the school has the alert over days, the remote one has not.
    for (mode, pair, d) in [("remote", q, 10), ("in_person", p, 3)] {
        let older = "message.occurrence.cancelled_often";
        assert_eq!(
            w.told_key(older).await,
            BTreeMap::new(),
            "a REMOTE pair has BOTH alerts"
        );
        let s = w.day_in(mode, pair, d).await;
        w.cancelled_by(w.tutor, s).await;
    }
    let counted = |pair: Uuid| {
        format!("SELECT count(*) FROM jobs WHERE record_id = '{pair}' AND job_key LIKE 'c%'")
    };
    let jobs = (
        w.db.scalar(&counted(p)).await,
        w.db.scalar(&counted(q)).await,
    );
    assert!(jobs.1 > 0, "a remote pair is looked at");
    assert_eq!(jobs.0, 0, "a pair at a school PLANS JOBS for nothing");
    let older = w.told_key("message.occurrence.cancelled_often").await;
    assert_eq!(
        older,
        once(&[w.tutor]),
        "a pair AT A SCHOOL keeps its alert"
    );
    let own = w.told("cancels_often_followed").await;
    assert_eq!(own, BTreeMap::new(), "the tutor FOLLOWS their own pair");
}

/// The pair is what it is when the alert is due: one that went to a school since the cancel is not told of here.
#[tokio::test]
async fn a_pair_that_went_to_a_school_since_is_not_told_of() {
    let Some(w) = world().await else { return };
    for (goes, d) in [(false, 1), (true, 8)] {
        let (p, _) = w.pair("remote").await;
        let (first, second) = (w.day(p, d).await, w.day(p, d + 1).await);
        w.cancelled_by(w.tutor, first).await;
        w.cancels(w.tutor, second).await;
        if goes {
            let set = "UPDATE engagements SET delivery_mode = 'in_person' WHERE id =";
            w.db.exec(&format!("{set} '{p}'")).await;
        }
        w.run().await;
        let told = w.told("cancels_in_a_row").await;
        assert_eq!(
            told.get(&w.tutor),
            Some(&2),
            "a pair AT A SCHOOL BY NOW: {told:?}"
        );
    }
}

/// What the pair's tutor did, whatever became of the session since: one another tutor gave and cancelled is passed over,
/// and one put away counts, or ends the run, as it did before.
#[tokio::test]
async fn an_archived_session_and_another_tutors_change_nothing() {
    let Some(w) = world().await else { return };
    let (p, _) = w.pair("remote").await;
    let another = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(another), w.site, "tutor", &[])
        .await;
    let put_away = async |s: Uuid| {
        let path = format!("/v1/records/occurrence/{s}/archive");
        w.ok("POST", &path, Some(json!({ "inputs": {} }))).await;
        w.run().await;
    };
    let none = BTreeMap::new();
    for d in [1, 2] {
        let starts = format!("2027-02-{d:02}T09:00:00Z");
        let s = w
            .session(
                json!({ "delivery_mode": "remote", "engagement_id": p, "provider_id": another,
                "starts_at": starts, "ends_at": format!("2027-02-{d:02}T10:00:00Z") }),
            )
            .await;
        w.cancelled_by(another, s).await;
    }
    let told = w.told("cancels_in_a_row").await;
    assert_eq!(told, none, "ANOTHER TUTOR cancelled their own");

    let (one, two) = (w.day(p, 3).await, w.day(p, 4).await);
    w.cancelled_by(w.tutor, one).await;
    put_away(one).await;
    let told = w.told("cancels_in_a_row").await;
    assert_eq!(told, none, "one is not in a row");
    w.cancelled_by(w.tutor, two).await;
    let both = BTreeMap::from([(w.tutor, 2)]);
    let told = w.told("cancels_in_a_row").await;
    assert_eq!(told, both, "one ARCHIVED since counts");
    put_away(two).await;

    // The same run goes on over one staff cancelled, archived too: nothing new to tell.
    let staffs = w.day(p, 5).await;
    w.cancelled_by(w.staff_id, staffs).await;
    put_away(staffs).await;
    for d in [6, 7] {
        let s = w.day(p, d).await;
        w.cancelled_by(w.tutor, s).await;
    }
    let told = w.told("cancels_in_a_row").await;
    assert_eq!(
        told, both,
        "one that STAFF cancelled ends the run once put away"
    );

    let held = w.day(p, 8).await;
    let sql = format!("UPDATE occurrences SET status = 'archived' WHERE id = '{held}'");
    w.db.exec(&sql).await;
    let last = w.day(p, 9).await;
    w.cancelled_by(w.tutor, last).await;
    let told = w.told("cancels_in_a_row").await;
    assert_eq!(told, both, "one alone after another run");
    let last = w.day(p, 10).await;
    w.cancelled_by(w.tutor, last).await;
    let told = w.told("cancels_in_a_row").await;
    let twice = BTreeMap::from([(w.tutor, 4)]);
    assert_eq!(
        told, twice,
        "one that TOOK PLACE and was archived ends the run"
    );
}
