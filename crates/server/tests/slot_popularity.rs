//! Popularity of a programme's weekly slots (k-programmes, `GET /v1/programmes/{id}/slot-popularity`) over HTTP on a
//! real database: what is counted, that each reader's rates count only the people they see, and who reads them.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// Site `a` or `b` of the network, and the role. `admin` is a manager too: a pupil is linked to their record by staff
/// who read the pupil's membership, and only managers create records. `remote` coordinates remote sessions for the whole agency; `other`
/// manages another agency.
const PEOPLE: [(&str, &str, &str); 14] = [
    ("manager", "net", "manager"),
    ("admin", "net", "coordinator"),
    ("coord", "a", "coordinator"),
    ("remote", "net", "remote_coordinator"),
    ("parent", "a", "parent"),
    ("ann", "a", "tutor"),
    ("ben", "a", "tutor"),
    ("cat", "b", "tutor"),
    ("dan", "a", "tutor"),
    ("eve", "a", "tutor"),
    ("pia", "a", "learner"),
    ("quin", "a", "learner"),
    ("rose", "b", "learner"),
    ("other", "", "manager"),
];

struct W {
    s: Shared,
    _db: TestDb,
    id: BTreeMap<&'static str, Uuid>,
    tok: BTreeMap<&'static str, String>,
    unit: BTreeMap<&'static str, Uuid>,
}

/// `platform`: platform values of a test's own (a lower limit, say).
async fn world(platform: &[(&'static str, J)]) -> Option<W> {
    let man = manifest::tutoring();
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let unit: BTreeMap<&'static str, Uuid> = ["net", "a", "b"].map(|u| (u, Uuid::new_v4())).into();
    db.add_org_named(
        tenant,
        &[
            (unit["net"], None, "Network"),
            (unit["a"], Some(unit["net"]), "Site A"),
            (unit["b"], Some(unit["net"]), "Site B"),
        ],
    )
    .await;
    let other = TenantId(Uuid::new_v4());
    db.add_tenant(other, true).await;
    let other_site = Uuid::new_v4();
    db.add_org(other, &[(other_site, None)]).await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s = Arc::new(AppState {
        kernel: Arc::new(
            server::edge::widest_rates(man)
                .into_iter()
                .chain(platform.iter().cloned())
                .fold(db.kernel(clock.clone()), |k, (key, v)| {
                    k.with_platform_setting(key, v).unwrap()
                }),
        ),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        test_clock,
        edge: Default::default(),
    });
    let (mut id, mut tok) = (BTreeMap::new(), BTreeMap::new());
    for (who, at, role) in PEOPLE {
        let i = Uuid::new_v4();
        let (t, u) = match unit.get(at) {
            Some(u) => (tenant, *u),
            None => (other, other_site),
        };
        let scope = if role == "manager" || role.ends_with("coordinator") {
            vec![u]
        } else {
            vec![]
        };
        db.bootstrap_member(t, ActorId(i), u, role, &scope).await;
        if who == "admin" {
            db.bootstrap_member(t, ActorId(i), u, "manager", &[u]).await;
        }
        id.insert(who, i);
        tok.insert(who, s.auth.issue(t, ActorId(i), 3600).unwrap());
    }
    Some(W {
        s,
        _db: db,
        id,
        tok,
        unit,
    })
}

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]));
        let req = match body {
            Some(j) => b
                .header("content-type", "application/json")
                .body(Body::from(j.to_string()))
                .unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        let r = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = r.status();
        let bytes = r.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn made(&self, path: &str, who: &str, body: J) -> String {
        let (st, j) = self.call("POST", path, who, Some(body.clone())).await;
        assert!(st.is_success(), "{path} {st} {j}, for {body}");
        j["id"].as_str().unwrap_or_default().to_string()
    }

    /// The directory record of a member, with the delivery modes they take part in.
    async fn person(&self, who: &str, kind: &str, site: &str, modes: &[&str]) {
        self.made("/v1/records/individual", "admin", json!({
            "site_id": self.unit[site], "first_name": who, "last_name": "Reed", "kind": kind, "actor_id": self.id[who],
            "modes": modes,
        }))
        .await;
    }

    /// A weekly window, of a programme or of a person.
    async fn window(&self, site: &str, (day, from, to): (&str, i64, i64), more: J) -> String {
        let mut b = json!({
            "site_id": self.unit[site], "weekday": day, "start_minute": from, "end_minute": to,
            "valid_from": "2020-01-01",
        });
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        self.made("/v1/records/availability", "manager", b).await
    }

    async fn free(&self, who: &str, site: &str, slots: &[(&str, i64, i64)]) {
        for s in slots {
            self.window(site, *s, json!({ "party_id": self.id[who] }))
                .await;
        }
    }

    /// A session at `site` on day `n`.
    async fn session(&self, site: &str, tutor: &str, pupil: &str, n: u32, programme: &J) -> String {
        let at = |h: u32| format!("2098-03-{n:02}T{h:02}:00:00Z");
        self.made("/v1/occurrences", "admin", json!({
            "site_id": self.unit[site], "provider_id": self.id[tutor], "beneficiary_id": self.id[pupil],
            "title": "Maths", "starts_at": at(16), "ends_at": at(17), "delivery_mode": "remote",
            "programme_id": programme,
        }))
        .await
    }

    async fn rates(&self, who: &str, programme: &str) -> (StatusCode, J) {
        let path = format!("/v1/programmes/{programme}/slot-popularity");
        self.call("GET", &path, who, None).await
    }

    /// Each slot's day with its two rates, Monday first.
    async fn read(&self, who: &str, programme: &str) -> Vec<(String, J, J)> {
        let (st, j) = self.rates(who, programme).await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        assert_eq!(j["truncated"], json!(false), "{who}: {j}");
        let mut v: Vec<_> = j["slots"].as_array().unwrap().clone();
        let days = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
        v.sort_by_key(|s| days.iter().position(|d| s["weekday"] == *d));
        v.iter()
            .map(|s| {
                let day = s["weekday"].as_str().unwrap().to_string();
                (
                    day,
                    s["rates"]["provider"].clone(),
                    s["rates"]["beneficiary"].clone(),
                )
            })
            .collect()
    }

    async fn settings(&self, values: J) {
        let (_, doc) = self.call("GET", "/v1/settings", "admin", None).await;
        let body = json!({ "version": doc["version"], "values": values });
        let (st, j) = self
            .call("PATCH", "/v1/settings", "admin", Some(body))
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }

    /// A programme that runs on four days, 9:00 to 10:00, and the people of its sessions:
    ///
    /// | | mon | tue | wed | thu |
    /// |---|---|---|---|---|
    /// | tutors | ann, ben, cat | ann, cat | cat | |
    /// | pupils | | | pia, rose | pia, quin, rose |
    ///
    /// `cat` and `rose` are at site B; `ben`'s session is cancelled and `quin` joins a session as one more pupil.
    /// Not counted: `dan` (in person only) and `eve` (no session of the programme), free on Wednesday; `ann` on
    /// Thursday, for a longer window.
    async fn programme(&self) -> String {
        for (who, kind, site) in [
            ("ann", "tutor", "a"),
            ("ben", "tutor", "a"),
            ("cat", "tutor", "b"),
            ("eve", "tutor", "a"),
            ("pia", "learner", "a"),
            ("quin", "learner", "a"),
            ("rose", "learner", "b"),
        ] {
            self.person(who, kind, site, &["remote"]).await;
        }
        self.person("dan", "tutor", "a", &["in_person"]).await;
        let p = self
            .made(
                "/v1/records/programme",
                "manager",
                json!({ "label": "Evening club" }),
            )
            .await;
        let named = json!({ "programme_id": p });
        for s in [MON, TUE, WED, THU] {
            self.window("a", s, named.clone()).await;
        }
        // The same slot twice is one slot; one that has ended is none.
        self.window("a", MON, named.clone()).await;
        let ended = json!({ "programme_id": p, "valid_until": "2020-06-30" });
        self.window("a", ("fri", 540, 600), ended).await;
        self.free("ann", "a", &[MON, TUE, ("thu", 540, 660)]).await;
        self.free("ben", "a", &[MON]).await;
        // Declared at site A by people of site B: what hides them there is their own record.
        self.free("cat", "a", &[MON, TUE, WED]).await;
        self.free("dan", "a", &[WED]).await;
        self.free("eve", "a", &[WED]).await;
        self.free("pia", "a", &[WED, THU]).await;
        self.free("quin", "a", &[THU]).await;
        self.free("rose", "b", &[WED, THU]).await;
        let of = json!(p);
        let shared = self.session("a", "ann", "pia", 1, &of).await;
        let path = format!("/v1/occurrences/{shared}/participants");
        let more = json!({ "party_id": self.id["quin"], "role": "beneficiary" });
        self.made(&path, "admin", more).await;
        let off = self.session("a", "ben", "pia", 2, &of).await;
        let path = format!("/v1/commands/occurrences/{off}/cancel");
        let why = json!({ "inputs": { "reason": "site_closed" } });
        let (st, j) = self.call("POST", &path, "admin", Some(why)).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        self.session("a", "cat", "pia", 3, &of).await;
        self.session("a", "dan", "pia", 4, &of).await;
        self.session("b", "cat", "rose", 5, &of).await;
        self.session("a", "eve", "pia", 6, &J::Null).await;
        p
    }
}

const MON: (&str, i64, i64) = ("mon", 540, 600);
const TUE: (&str, i64, i64) = ("tue", 540, 600);
const WED: (&str, i64, i64) = ("wed", 540, 600);
const THU: (&str, i64, i64) = ("thu", 540, 600);

fn week(tutors: [i64; 4], pupils: [i64; 4]) -> Vec<(String, J, J)> {
    ["mon", "tue", "wed", "thu"]
        .iter()
        .enumerate()
        .map(|(i, d)| (d.to_string(), json!(tutors[i]), json!(pupils[i])))
        .collect()
}

/// The rates rank who is free at exactly a window among the remote people of the programme's sessions, tutors and
/// pupils apart; and a reader's rates count only the people that reader sees.
#[tokio::test]
async fn rates_count_only_the_people_the_reader_sees() {
    let Some(w) = world(&[]).await else {
        return;
    };
    let p = w.programme().await;
    // Tutors 3, 2, 1, 0; pupils 0, 0, 2, 3.
    assert_eq!(
        w.read("manager", &p).await,
        week([4, 3, 2, 1], [2, 2, 3, 4]),
        "the whole agency's rates"
    );
    // Without the tutor and the pupil of site B: tutors 2, 1, 0, 0; pupils 0, 0, 1, 2.
    assert_eq!(
        w.read("coord", &p).await,
        week([4, 3, 2, 2], [2, 2, 3, 4]),
        "a coordinator's rates count someone of another site"
    );
    // In person too: `dan` on Wednesday, as many as on Tuesday.
    w.settings(json!({ "programme.popularity_modes": [] }))
        .await;
    assert_eq!(
        w.read("manager", &p).await,
        week([4, 3, 3, 1], [2, 2, 3, 4]),
        "every mode"
    );
    // A programme nobody is counted in has slots and no rate.
    let empty = w
        .made(
            "/v1/records/programme",
            "manager",
            json!({ "label": "New club" }),
        )
        .await;
    w.window("a", MON, json!({ "programme_id": empty })).await;
    assert_eq!(
        w.read("manager", &empty).await,
        [("mon".to_string(), J::Null, J::Null)],
        "nobody takes part yet"
    );
}

/// Staff only, among the roles the agency lists; a programme the reader does not see is an unknown one.
#[tokio::test]
async fn only_the_listed_roles_read_the_rates() {
    let Some(w) = world(&[]).await else {
        return;
    };
    let p = w.programme().await;
    let refused = async |who: &str| {
        let (st, j) = w.rates(who, &p).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (
                StatusCode::FORBIDDEN,
                Some("programme.popularity_not_allowed")
            ),
            "{who} reads the rates: {j}"
        );
    };
    for who in ["ann", "pia", "parent", "remote"] {
        refused(who).await;
    }
    // One role listed: it reads them, the others no longer do. The remote coordinator sees no roster, so `quin`,
    // one more pupil of a session, is not in their rates.
    w.settings(json!({ "programme.popularity_roles": ["remote_coordinator"] }))
        .await;
    assert_eq!(
        w.read("remote", &p).await,
        week([4, 3, 2, 1], [2, 2, 4, 4]),
        "the remote coordinator"
    );
    refused("manager").await;
    // Off.
    w.settings(json!({ "programme.popularity_roles": [] }))
        .await;
    refused("remote").await;
    w.settings(json!({ "programme.popularity_roles": ["manager", "coordinator"] }))
        .await;
    // Another agency, and a programme limited to a role the reader does not hold: not found.
    let (st, j) = w.rates("other", &p).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "another agency's programme: {j}");
    let path = format!("/v1/records/programme/{p}");
    let (_, rec) = w.call("GET", &path, "manager", None).await;
    let only = json!({ "version": rec["version"], "roles": ["tutor"] });
    let (st, j) = w.call("PATCH", &path, "manager", Some(only)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.rates("coord", &p).await;
    assert_eq!(
        st,
        StatusCode::NOT_FOUND,
        "a programme they do not see: {j}"
    );
}

/// A list past its cap says so: people may be missing.
#[tokio::test]
async fn a_cut_read_says_it_is_cut() {
    let Some(w) = world(&[("programme.popularity_read_max", json!(1))]).await else {
        return;
    };
    let p = w.programme().await;
    let (st, j) = w.rates("manager", &p).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["truncated"], json!(true), "a cut read: {j}");
}
