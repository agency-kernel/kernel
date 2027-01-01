//! Assessments of the people who serve a commitment (`packs/tutoring/blueprints/volunteer_assessment.yaml`,
//! `mod_reports::moments`, k-assessments-auto) over HTTP on a real database with a controlled clock: opened once at each
//! moment the agency lists, when it says, for who serves and nobody else; written by the person, or by a coordinator
//! where the agency allows it; decided by staff above whoever submitted it, never by the person themselves.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{
    ActorId, Clock, DateTime, Record, RecordId, Records, RequestCtx, TenantId, Utc, Uuid, Value,
};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

use mod_reports::moments::{Look, Moment};
use server::worker::Rounds;

/// `vol` and `vol2` serve at site A, `coord_self` too while they coordinate it; `coord_b` coordinates site B; `admin`
/// changes settings; `other` manages another agency.
const PEOPLE: [&str; 10] = [
    "admin",
    "manager",
    "coord_a",
    "coord_self",
    "coord_b",
    "vol",
    "vol2",
    "parent",
    "child",
    "other",
];

const PATH: &str = "/v1/records/volunteer_assessment";

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    other: (TenantId, Uuid),
    site_a: Uuid,
    site_b: Uuid,
    tok: BTreeMap<&'static str, String>,
    id: BTreeMap<&'static str, Uuid>,
}

/// Four people a read, so a run takes several.
async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site_a, site_b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(
        tenant,
        &[(net, None), (site_a, Some(net)), (site_b, Some(net))],
    )
    .await;
    let mut id: BTreeMap<&'static str, Uuid> =
        PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    // Who sets the agency's values: a manager (`admin.roles`) and coordinator of the network. The network's
    // coordinator ("admin") is no manager: the tests read them as a coordinator of the whole agency.
    id.insert("boss", Uuid::new_v4());
    db.bootstrap_admin(tenant, ActorId(id["boss"]), net, &[net])
        .await;
    let members: [(&str, Uuid, &str, Vec<Uuid>); 10] = [
        ("admin", net, "coordinator", vec![net]),
        ("manager", net, "manager", vec![]),
        ("coord_a", site_a, "coordinator", vec![site_a]),
        ("coord_self", site_a, "coordinator", vec![site_a]),
        ("coord_self", site_a, "tutor", vec![]),
        ("coord_b", site_b, "coordinator", vec![site_b]),
        ("vol", site_a, "tutor", vec![]),
        ("vol2", site_a, "tutor", vec![]),
        ("parent", site_a, "parent", vec![]),
        ("child", site_a, "learner", vec![]),
    ];
    for (who, unit, role, scope) in &members {
        db.bootstrap_member(tenant, ActorId(id[who]), *unit, role, scope)
            .await;
    }
    let other = (TenantId(Uuid::new_v4()), Uuid::new_v4());
    db.add_tenant(other.0, true).await;
    db.add_org(other.0, &[(other.1, None)]).await;
    let all = [other.1];
    db.bootstrap_admin(other.0, ActorId(id["other"]), other.1, &all)
        .await;
    for role in ["manager", "tutor"] {
        db.bootstrap_member(other.0, ActorId(id["other"]), other.1, role, &[])
            .await;
    }
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let kernel = server::edge::widest_rates(man)
        .into_iter()
        .fold(db.kernel_on(clock.clone(), man), |k, (key, v)| {
            k.with_platform_setting(key, v).unwrap()
        })
        .with_platform_setting("report.period_batch_max", json!(4))
        .unwrap();
    let s = Arc::new(AppState {
        kernel: Arc::new(kernel),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        test_clock,
        edge: Default::default(),
    });
    let mut tok = BTreeMap::new();
    for who in PEOPLE {
        let t = if who == "other" { other.0 } else { tenant };
        tok.insert(who, s.auth.issue(t, ActorId(id[who]), 3600).unwrap());
    }
    Some(W {
        s,
        db,
        tenant,
        other,
        site_a,
        site_b,
        tok,
        id,
    })
}

/// The days of a commitment.
const HALF_YEAR: (&str, &str) = ("2026-09-01", "2027-03-01");

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {}", self.tok[who]));
        let req = b
            .body(body.map_or(Body::empty(), |j| Body::from(j.to_string())))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    /// Someone of `tenant` who serves at `site` over `days`, with `account` as their user; the id of their record.
    async fn serves_in(
        &self,
        (tenant, site): (TenantId, Uuid),
        account: Option<Uuid>,
        (from, to): (&str, &str),
    ) -> Uuid {
        let id = Uuid::now_v7();
        let user = account.map_or("NULL".into(), |a| format!("'{a}'"));
        self.db
            .exec(&format!(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, actor_id,
                   volunteer_roles, engagement_starts_on, engagement_custom_end_on)
                 VALUES ('{}', '{id}', '{site}', 'Sam', 'Lee', 'tutor', 'active', {user}, '[\"civic_service\"]',
                   '{from}', '{to}')",
                tenant.0
            ))
            .await;
        id
    }

    async fn serves(&self, who: &str, days: (&str, &str)) -> Uuid {
        self.serves_in((self.tenant, self.site_a), Some(self.id[who]), days)
            .await
    }

    async fn set(&self, person: Uuid, what: &str) {
        let sql = format!("UPDATE individuals SET {what} WHERE id = '{person}'");
        self.db.exec(&sql).await;
    }

    async fn setting(&self, key: &str, v: J) {
        self.setting_of((self.tenant, "boss"), key, v).await;
    }

    async fn setting_of(&self, (tenant, who): (TenantId, &str), key: &str, v: J) {
        let ctx = RequestCtx::user(tenant, ActorId(self.id[who]));
        let k = &self.s.kernel;
        k.set_tenant_setting(&ctx, key, v).await.unwrap();
    }

    async fn all_moments(&self) {
        let all = json!(["start", "middle", "end"]);
        self.setting("volunteer_assessment.moments", all).await;
    }

    /// Every moment by the commitment's days, the first and the last one two weeks in.
    async fn by_commitment(&self) {
        self.all_moments().await;
        for m in ["start", "middle", "end"] {
            let key = format!("volunteer_assessment.{m}_timing");
            self.setting(&key, json!("commitment")).await;
        }
        let after = "volunteer_assessment.start_after_days";
        self.setting(after, json!(14)).await;
    }

    async fn school_year(&self, from: &str, to: &str, status: &str) {
        let sql = format!(
            "INSERT INTO periods (tenant_id, id, org_unit_id, kind, name, starts_on, ends_on, time_zone, status)
             VALUES ('{}', '{}', '{}', 'school_year', '{from}', '{from}', '{to}', 'Europe/Paris', '{status}')",
            self.tenant.0,
            Uuid::now_v7(),
            self.site_a
        );
        self.db.exec(&sql).await;
    }

    /// Runs the opening at noon UTC of `day`: who got which.
    async fn on(&self, day: &str) -> Vec<(Uuid, Moment)> {
        self.at(&format!("{day}T12:00:00Z")).await
    }

    async fn at(&self, instant: &str) -> Vec<(Uuid, Moment)> {
        self.clock(instant);
        self.look(self.tenant, Look::All).await
    }

    async fn look(&self, tenant: TenantId, look: Look) -> Vec<(Uuid, Moment)> {
        let mut r = self.s.open_moments(tenant, look).await.unwrap();
        assert_eq!(r.failed, vec![]);
        r.opened.sort_by_key(|(p, _)| *p);
        r.opened
    }

    fn clock(&self, instant: &str) {
        let t: DateTime<Utc> = instant.parse().unwrap();
        self.s.test_clock.set(self.tenant, t);
        self.s.test_clock.set(self.other.0, t);
    }

    /// The assessments of `who`, as `reader` lists them: the moment and the state of each.
    async fn list(&self, reader: &str, who: &str) -> Vec<J> {
        let path = format!("{PATH}?limit=50&sort=opened_at");
        let (st, j) = self.call("GET", &path, reader, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let mut rows = j["items"].as_array().unwrap().clone();
        rows.retain(|r| r["person_id"] == json!(self.id[who]));
        rows
    }

    async fn cmd(&self, who: &str, id: &str, command: &str) -> (StatusCode, J) {
        let path = format!("{PATH}/{id}/{command}");
        self.call("POST", &path, who, Some(json!({ "inputs": {} })))
            .await
    }

    async fn fill(&self, who: &str, id: &str, fields: J) -> (StatusCode, J) {
        self.write(who, id, "fill_in", fields).await
    }

    async fn write(&self, who: &str, id: &str, with: &str, mut fields: J) -> (StatusCode, J) {
        let sql = format!("SELECT version FROM volunteer_assessments WHERE id = '{id}'");
        fields["version"] = json!(self.db.scalar(&sql).await);
        let path = format!("{PATH}/{id}/{with}");
        self.call("POST", &path, who, Some(fields)).await
    }

    /// `who` marks one line and submits.
    async fn submit(&self, who: &str, id: &str) {
        let (st, j) = self
            .fill(who, id, json!({ "plans_work": "acquired" }))
            .await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        let (st, j) = self.cmd(who, id, "hand_in").await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        assert_eq!(j["status"], "submitted", "{j}");
    }

    /// An assessment staff open by hand for `who` at site A.
    async fn by_hand(&self, who: &str, kind: &str) -> String {
        let (st, j) = self
            .call("POST", PATH, "manager", Some(self.body_for(who, kind)))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        j["id"].as_str().unwrap().into()
    }

    /// One staff write, in the name of `writer`; about `vol` if `about`.
    fn staff_body(&self, writer: &str, kind: &str, about: bool) -> J {
        let mut b = json!({ "kind": kind, "school_year": 2026, "written_by": self.id[writer] });
        if about {
            b["person_id"] = json!(self.id["vol"]);
            b["site_id"] = json!(self.site_a);
        }
        b
    }

    async fn started(&self, who: &str, body: J) -> String {
        let (st, j) = self.call("POST", PATH, who, Some(body)).await;
        assert_eq!(st, StatusCode::CREATED, "{who} STARTS ONE: {j}");
        j["id"].as_str().unwrap().to_string()
    }

    /// Hands a text over: the status and the reason.
    async fn give(&self, by: &str, id: &str, to: Uuid) -> (u16, String) {
        let path = format!("/v1/commands/volunteer_assessments/{id}/hand_over");
        let body = json!({ "inputs": { "written_by": to } });
        let (st, j) = self.call("POST", &path, by, Some(body)).await;
        let code = j["code"].as_str().unwrap_or_default();
        (st.as_u16(), code.to_string())
    }

    /// `who` holds no role in the agency any more.
    async fn leaves(&self, who: &str) {
        let sql = format!(
            "DELETE FROM memberships WHERE actor_id = '{}'",
            self.id[who]
        );
        self.db.exec(&sql).await;
    }

    async fn wrote(&self, who: &str, id: &str, fields: J) {
        let (st, j) = self.write(who, id, "write_up", fields).await;
        assert_eq!(st, StatusCode::OK, "{who} WRITES IT: {j}");
    }

    async fn ran(&self, who: &str, id: &str, command: &str, want: u16) -> J {
        let (st, j) = self.cmd(who, id, command).await;
        assert_eq!(st.as_u16(), want, "{who} RAN {command}: {j}");
        j
    }

    fn body_for(&self, who: &str, kind: &str) -> J {
        json!({ "person_id": self.id[who], "site_id": self.site_a, "kind": kind, "school_year": 2026,
            "commitment_starts_on": HALF_YEAR.0, "commitment_ends_on": HALF_YEAR.1 })
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

/// Off until the agency lists a moment. By the commitment, each one opens on its days, once, whatever becomes of it: deleted, or the
/// person at another site since. The days follow the commitment as it is now; the next commitment starts over.
#[tokio::test]
async fn each_moment_of_a_commitment_opens_once() {
    let Some(w) = world().await else { return };
    let vol = w.id["vol"];
    let person = w.serves("vol", HALF_YEAR).await;
    assert_eq!(
        w.on("2026-09-20").await,
        vec![],
        "off by default, one opens"
    );
    w.by_commitment().await;
    assert_eq!(w.on("2026-09-14").await, vec![], "before the days set");
    let start = vec![(vol, Moment::Start)];
    assert_eq!(w.on("2026-09-15").await, start);
    let row = w.list("vol", "vol").await.remove(0);
    assert_eq!(row["kind"], "start", "{row}");
    assert_eq!(row["school_year"], 2026, "{row}");
    assert_eq!(row["status"], "to_enter", "{row}");
    assert_eq!(row["site_id"], json!(w.site_a), "{row}");
    assert_eq!(row["commitment_starts_on"], "2026-09-01", "{row}");
    assert_eq!(row["commitment_ends_on"], "2027-03-01", "{row}");
    assert_eq!(w.on("2026-09-15").await, vec![], "OPENED TWICE");

    let (st, j) = w
        .cmd("manager", row["id"].as_str().unwrap(), "discard")
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        w.on("2026-09-16").await,
        vec![],
        "A DELETED ONE OPENED AGAIN"
    );
    // Its first day corrected, it is the same commitment.
    w.set(person, "engagement_starts_on = '2026-09-02'").await;
    assert_eq!(
        w.on("2026-09-17").await,
        vec![],
        "A NEW FIRST DAY OPENED IT AGAIN"
    );

    let middle = vec![(vol, Moment::Middle)];
    assert_eq!(w.on("2026-12-02").await, middle);
    let b = ActorId(vol);
    w.db.bootstrap_member(w.tenant, b, w.site_b, "tutor", &[])
        .await;
    w.set(person, &format!("site_id = '{}'", w.site_b)).await;
    assert_eq!(
        w.on("2026-12-03").await,
        vec![],
        "ANOTHER SITE OPENED IT AGAIN"
    );

    // Three months longer: the last one waits for the new last days.
    w.set(person, "engagement_custom_end_on = '2027-06-01'")
        .await;
    assert_eq!(
        w.on("2027-02-20").await,
        vec![],
        "OPENED ON THE FORMER DAYS"
    );
    assert_eq!(w.on("2027-05-18").await, vec![(vol, Moment::End)]);
    // And longer again once it is open: it is not opened twice.
    w.set(person, "engagement_custom_end_on = '2027-06-20'")
        .await;
    assert_eq!(
        w.on("2027-06-10").await,
        vec![],
        "THE LAST ONE OPENED TWICE"
    );

    w.set(
        person,
        "engagement_starts_on = '2027-06-20', engagement_custom_end_on = '2027-12-20'",
    )
    .await;
    let again = w.on("2027-07-05").await;
    assert_eq!(again, start, "the next commitment has its own");
    w.done().await;
}

/// A commitment cut short leaves its old days on what it opened: the next one has its own all the same.
#[tokio::test]
async fn a_commitment_cut_short_does_not_hide_the_next() {
    let Some(w) = world().await else { return };
    w.by_commitment().await;
    let start = vec![(w.id["vol"], Moment::Start)];
    let person = w.serves("vol", ("2026-09-01", "2028-03-01")).await;
    assert_eq!(w.on("2026-09-20").await, start);
    w.set(
        person,
        "engagement_starts_on = '2027-09-06', engagement_custom_end_on = '2028-06-01'",
    )
    .await;
    assert_eq!(w.on("2027-09-20").await, start, "HIDDEN BY THE FORMER ONE");
    w.done().await;
}

/// Nothing opens, and nothing fails, where the agency has turned the module off.
#[tokio::test]
async fn an_agency_without_the_module_opens_none() {
    let Some(w) = world().await else { return };
    w.all_moments().await;
    w.serves("vol", HALF_YEAR).await;
    w.setting("modules.enabled", json!(["scheduling", "roster"]))
        .await;
    assert_eq!(w.on("2026-09-20").await, vec![]);
    w.done().await;
}

/// Only for who serves now, with an account and a role the agency lists, at a site where they do; at the moment the
/// agency lists, and never one that is past.
#[tokio::test]
async fn nobody_else_gets_one() {
    let Some(w) = world().await else { return };
    let yes = w.serves("vol", HALF_YEAR).await;
    let new_user = async |site: Option<Uuid>| {
        let u = Uuid::now_v7();
        if let Some(site) = site {
            w.db.bootstrap_member(w.tenant, ActorId(u), site, "tutor", &[])
                .await;
        }
        u
    };
    let mut no = vec![];
    for (why, what) in [
        ("another role", "volunteer_roles = '[\"teacher\"]'"),
        ("no role", "volunteer_roles = NULL"),
        ("suspended", "status = 'suspended'"),
        ("gone", "exited_on = '2026-09-19'"),
        ("no commitment", "engagement_starts_on = NULL"),
        (
            "one that begins later",
            "engagement_starts_on = '2026-09-25'",
        ),
        (
            "one that is over",
            "engagement_custom_end_on = '2026-09-19'",
        ),
    ] {
        let u = new_user(Some(w.site_a)).await;
        let p = w.serves_in((w.tenant, w.site_a), Some(u), HALF_YEAR).await;
        w.set(p, what).await;
        no.push((why, u));
    }
    let u = new_user(Some(w.site_b)).await;
    w.serves_in((w.tenant, w.site_a), Some(u), HALF_YEAR).await;
    no.push(("not at this site", u));
    let nobody = w.serves_in((w.tenant, w.site_a), None, HALF_YEAR).await;

    w.by_commitment().await;
    let list = |v: J| w.setting("volunteer_assessment.moments", v);
    list(json!(["middle", "end"])).await;
    assert_eq!(w.on("2026-09-20").await, vec![], "A MOMENT NOT LISTED");
    list(json!(["start"])).await;
    let opened = w.on("2026-09-20").await;
    for (why, u) in &no {
        assert!(!opened.iter().any(|(p, _)| p == u), "OPENED FOR: {why}");
    }
    assert_eq!(opened, vec![(w.id["vol"], Moment::Start)]);
    // On their last day they are still there.
    let gone = no.iter().find(|(why, _)| *why == "gone").unwrap().1;
    let last = "UPDATE individuals SET exited_on = '2026-09-20' WHERE actor_id =";
    w.db.exec(&format!("{last} '{gone}'")).await;
    let opened = w.on("2026-09-20").await;
    assert_eq!(opened, vec![(gone, Moment::Start)], "ON THEIR LAST DAY");
    // Someone gets an account while the moment is on; by midway it is past, and is not opened afterwards beside it.
    let u = new_user(Some(w.site_a)).await;
    w.set(nobody, &format!("actor_id = '{u}'")).await;
    assert_eq!(w.on("2026-09-21").await, vec![(u, Moment::Start)]);
    let late = new_user(Some(w.site_a)).await;
    w.serves_in((w.tenant, w.site_a), Some(late), HALF_YEAR)
        .await;
    list(json!(["start", "middle"])).await;
    let midway = w.on("2026-12-20").await;
    assert!(
        midway.contains(&(late, Moment::Middle)) && !midway.contains(&(late, Moment::Start)),
        "ONE THAT IS PAST"
    );

    // The roles are the agency's choice.
    w.setting("volunteer_assessment.roles", json!(["teacher"]))
        .await;
    w.setting("volunteer_assessment.moments", json!(["middle"]))
        .await;
    assert_eq!(w.on("2026-12-20").await, vec![(no[0].1, Moment::Middle)]);
    let _ = yes;
    w.done().await;
}

/// Today is the agency's own day, and the days are its own settings.
#[tokio::test]
async fn the_day_and_the_delays_are_the_agencys() {
    let Some(w) = world().await else { return };
    w.serves("vol", HALF_YEAR).await;
    w.by_commitment().await;
    w.setting("volunteer_assessment.start_after_days", json!(3))
        .await;
    w.setting("tenant.time_zone", json!("Pacific/Auckland"))
        .await;
    assert_eq!(
        w.at("2026-09-03T11:00:00Z").await,
        vec![],
        "not yet the 4th"
    );
    let start = vec![(w.id["vol"], Moment::Start)];
    assert_eq!(w.at("2026-09-03T13:00:00Z").await, start, "the 4th there");
    w.setting("volunteer_assessment.end_before_days", json!(60))
        .await;
    let end = vec![(w.id["vol"], Moment::End)];
    assert_eq!(w.on("2027-01-05").await, end);
    w.done().await;
}

/// Two agencies, each in its own way. As shipped: the first one as soon as the commitment has begun, the others on their
/// day of the year, for who serves on that very day.
#[tokio::test]
async fn each_agency_times_its_own() {
    let Some(w) = world().await else { return };
    let (vol, other) = (w.id["vol"], w.id["other"]);
    let there = (w.other.0, "other");
    let year = ("2026-09-07", "2027-06-30");
    w.serves("vol", year).await;
    w.serves_in(w.other, Some(other), year).await;
    let all = json!(["start", "middle", "end"]);
    w.all_moments().await;
    w.setting_of(there, "volunteer_assessment.moments", all)
        .await;
    for (key, v) in [
        ("start_timing", json!("fixed_day")),
        ("start_on", json!("09-21")),
        ("middle_timing", json!("commitment")),
        ("end_on", json!("06-15")),
    ] {
        let key = format!("volunteer_assessment.{key}");
        w.setting_of(there, &key, v).await;
    }
    w.serves("vol2", ("2027-02-16", "2027-05-31")).await;
    let vol2 = w.id["vol2"];
    use Moment::{End, Middle, Start};
    for (day, here, over_there) in [
        ("2026-09-06", vec![], vec![]),
        ("2026-09-07", vec![(vol, Start)], vec![]),
        ("2026-09-20", vec![], vec![]),
        ("2026-09-21", vec![], vec![(other, Start)]),
        ("2027-02-01", vec![], vec![]),
        // Halfway through theirs.
        ("2027-02-02", vec![], vec![(other, Middle)]),
        ("2027-02-14", vec![], vec![]),
        ("2027-02-15", vec![(vol, Middle)], vec![]),
        ("2027-02-16", vec![(vol2, Start)], vec![]),
        ("2027-05-31", vec![], vec![]),
        ("2027-06-01", vec![(vol, End)], vec![]),
        ("2027-06-15", vec![], vec![(other, End)]),
    ] {
        assert_eq!(w.on(day).await, here, "HERE ON {day}");
        let theirs = w.look(w.other.0, Look::All).await;
        assert_eq!(theirs, over_there, "THERE ON {day}");
    }
    let ctx = RequestCtx::user(w.tenant, ActorId(w.id["boss"]));
    for bad in ["02-29", "2-15", "13-01", "15 February"] {
        let set = (w.s.kernel).set_tenant_setting(&ctx, "volunteer_assessment.end_on", json!(bad));
        assert!(set.await.is_err(), "NO DAY OF THE YEAR: {bad}");
    }
    w.done().await;
}

/// One of a kind for a school year, and none between two; one put away counts for nothing. By the commitment, one for
/// all of it, however many years it spans.
#[tokio::test]
async fn one_of_a_kind_for_a_school_year() {
    let Some(w) = world().await else { return };
    w.all_moments().await;
    let vol = w.id["vol"];
    let person = w.serves("vol", ("2026-08-24", "2028-06-30")).await;
    w.school_year("2026-08-01", "2026-08-30", "archived").await;
    w.school_year("2026-08-31", "2027-07-03", "planned").await;
    w.school_year("2027-08-30", "2028-07-01", "planned").await;
    assert_eq!(w.on("2026-08-25").await, vec![], "BETWEEN TWO YEARS");
    assert_eq!(w.on("2026-08-31").await, vec![(vol, Moment::Start)]);
    // Another school is still in the year before: the latest one counts.
    w.school_year("2025-09-01", "2027-06-30", "planned").await;
    let middle = vec![(vol, Moment::Middle)];
    assert_eq!(w.on("2027-02-15").await, middle);
    let row = w.list("vol", "vol").await.pop().unwrap();
    assert_eq!(row["school_year"], 2026, "THE OTHER SCHOOL'S YEAR: {row}");
    // Another commitment in the same school year, at another site, has no second one.
    w.db.bootstrap_member(w.tenant, ActorId(vol), w.site_b, "tutor", &[])
        .await;
    w.set(person, &format!("site_id = '{}'", w.site_b)).await;
    w.set(person, "engagement_starts_on = '2027-02-10'").await;
    assert_eq!(w.on("2027-02-15").await, vec![], "TWO IN A SCHOOL YEAR");
    assert_eq!(
        w.on("2027-02-20").await,
        vec![],
        "A SECOND START IN A SCHOOL YEAR"
    );
    w.set(person, "engagement_starts_on = '2026-08-24'").await;
    assert_eq!(w.on("2027-09-06").await, vec![], "A SECOND FIRST ONE");
    // Its first day corrected to after the opening, it ends as before.
    w.set(person, "engagement_starts_on = '2026-09-03'").await;
    assert_eq!(w.on("2027-09-06").await, vec![], "CORRECTED, A SECOND ONE");
    assert_eq!(
        w.on("2028-02-15").await,
        middle,
        "the next year has its own"
    );
    let row = w.list("vol", "vol").await.pop().unwrap();
    assert_eq!(row["school_year"], 2027, "{row}");
    w.done().await;
}

/// A commitment entered once it has begun gets its first assessment at once: a look at who was just changed opens that
/// one, never another, and nobody else's.
#[tokio::test]
async fn a_commitment_just_entered_gets_its_first_at_once() {
    let Some(w) = world().await else { return };
    w.all_moments().await;
    let (person, other) = (
        w.serves("vol", HALF_YEAR).await,
        w.serves("vol2", HALF_YEAR).await,
    );
    w.set(person, "updated_at = '2027-02-15T11:55:00Z'").await;
    w.set(other, "updated_at = '2027-02-15T11:45:00Z'").await;
    w.clock("2027-02-15T12:00:00Z");
    let opened = w.look(w.tenant, Look::Changed(10)).await;
    assert!(
        !opened.iter().any(|(_, m)| *m != Moment::Start),
        "A CHANGE OPENED ANOTHER ONE"
    );
    assert_eq!(
        opened,
        vec![(w.id["vol"], Moment::Start)],
        "WHO DID NOT CHANGE"
    );
    // Midway by the commitment, the first one is past, for this look as for the other.
    w.by_commitment().await;
    w.set(other, "updated_at = '2027-01-05T11:59:00Z'").await;
    w.clock("2027-01-05T12:00:00Z");
    let opened = w.look(w.tenant, Look::Changed(10)).await;
    assert_eq!(opened, vec![], "A PAST ONE AT A CHANGE");
    w.done().await;
}

/// Every volunteer of the agency, page after page, and no other agency's; one that fails stops none and is said. The
/// worker does not look again at every round.
#[tokio::test]
async fn the_worker_opens_them_all_and_says_what_failed() {
    let Some(w) = world().await else { return };
    w.all_moments().await;
    w.clock("2026-09-20T12:00:00Z");
    // The database refuses the first one the run comes to.
    w.serves("vol2", HALF_YEAR).await;
    let refuses = format!(
        "CREATE FUNCTION test_refuses() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
           IF NEW.person_id = '{}' THEN RAISE EXCEPTION 'refused by the test'; END IF; RETURN NEW; END $$;
         CREATE TRIGGER test_refuses BEFORE INSERT ON volunteer_assessments
           FOR EACH ROW EXECUTE FUNCTION test_refuses()",
        w.id["vol2"]
    );
    w.db.exec(&refuses).await;
    let mut all = vec![];
    for _ in 0..5 {
        let u = Uuid::now_v7();
        w.db.bootstrap_member(w.tenant, ActorId(u), w.site_a, "tutor", &[])
            .await;
        w.serves_in((w.tenant, w.site_a), Some(u), HALF_YEAR).await;
        all.push(u);
    }
    w.serves("vol", HALF_YEAR).await;
    w.serves_in(w.other, Some(w.id["other"]), HALF_YEAR).await;

    let jobs = server::worker::Jobs::new(&w.s).unwrap();
    let said = jobs.round().await;
    let count = async |t: TenantId| {
        let sql = "SELECT count(*) FROM volunteer_assessments WHERE tenant_id =";
        w.db.scalar(&format!("{sql} '{}'", t.0)).await
    };
    assert!(!said.is_empty(), "THE WORKER OPENED NONE");
    assert!(
        count(w.tenant).await > 1,
        "ONE THAT FAILED STOPPED THE OTHERS"
    );
    assert_eq!(
        count(w.tenant).await,
        6,
        "SOME WERE LEFT OUT: five, and vol's"
    );
    let vol2 = w.id["vol2"].to_string();
    assert!(
        said.len() == 1 && said[0].contains(&vol2),
        "THE WORKER SAYS OTHERWISE: {said:?}"
    );
    assert_eq!(count(w.other.0).await, 0, "ANOTHER AGENCY'S");
    let u = Uuid::now_v7();
    w.db.bootstrap_member(w.tenant, ActorId(u), w.site_a, "tutor", &[])
        .await;
    w.serves_in((w.tenant, w.site_a), Some(u), HALF_YEAR).await;
    let again = jobs.round().await;
    assert_eq!(count(w.tenant).await, 6, "the worker looks at every round");
    assert_eq!(again, Vec::<String>::new());
    drop(jobs);
    w.done().await;
}

/// What another run opened between this one's look and its write is no failure, and is not opened twice.
#[tokio::test]
async fn two_runs_at_once_open_one() {
    let Some(w) = world().await else { return };
    w.all_moments().await;
    w.serves("vol", HALF_YEAR).await;
    w.clock("2026-09-20T12:00:00Z");
    // The other run has written it and not finished: this one does not see it, and its own write waits.
    let sql = format!(
        "INSERT INTO volunteer_assessments (tenant_id, id, person_id, site_id, kind, school_year, commitment_starts_on,
           commitment_ends_on, status)
         VALUES ('{}', '{}', '{}', '{}', 'start', 2026, '2026-09-01', '2027-03-01', 'to_enter')",
        w.tenant.0,
        Uuid::now_v7(),
        w.id["vol"],
        w.site_a
    );
    let other = w.db.hold(&sql).await;
    let waits = "SELECT count(*) FROM pg_stat_activity
                 WHERE datname = current_database() AND wait_event_type = 'Lock'";
    let release = async {
        for _ in 0..3000 {
            if w.db.scalar(waits).await > 0 {
                return other.release().await;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("the run never waited for the other one");
    };
    let (run, ()) = tokio::join!(w.s.open_moments(w.tenant, Look::All), release);
    let run = run.unwrap();
    assert_eq!(run.failed, vec![], "A SECOND RUN FAILS");
    assert_eq!(run.opened, vec![], "OPENED TWICE");
    assert_eq!(w.list("vol", "vol").await.len(), 1);
    w.done().await;
}

/// The person fills in and submits theirs, and nobody for them unless the agency lists coordinators: then the one of
/// their site. One line is marked at least; what else must be answered is the agency's choice at each moment. Everyone
/// else finds nothing.
#[tokio::test]
async fn the_person_fills_it_in_and_a_coordinator_where_allowed() {
    let Some(w) = world().await else { return };
    let start = w.by_hand("vol", "start").await;
    for who in ["vol2", "coord_b", "parent", "child", "other"] {
        let (st, j) = w.call("GET", &format!("{PATH}/{start}"), who, None).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who} READ IT: {j}");
        assert_eq!(w.list(who, "vol").await, Vec::<J>::new(), "{who} LISTED IT");
        let (st, j) = w.fill(who, &start, json!({ "remarks": "x" })).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who} WROTE IT: {j}");
        let (st, j) = w.cmd(who, &start, "hand_in").await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who} SUBMITTED IT: {j}");
    }
    // Not staff, nor in any other way than the command, though it is marked and could be submitted.
    let mark = async |v: J| {
        let (st, j) = w.fill("vol", &start, json!({ "plans_work": v })).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    };
    mark(json!("acquired")).await;
    let sql = format!("SELECT version FROM volunteer_assessments WHERE id = '{start}'");
    for who in ["coord_a", "manager"] {
        let (st, j) = w.fill(who, &start, json!({ "remarks": "x" })).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "{who} WROTE FOR THEM: {j}");
        let (st, j) = w.cmd(who, &start, "hand_in").await;
        assert_eq!(st, StatusCode::FORBIDDEN, "{who} SUBMITTED FOR THEM: {j}");
        let body = json!({ "remarks": "x", "version": w.db.scalar(&sql).await });
        let path = format!("{PATH}/{start}");
        let (st, j) = w.call("PATCH", &path, who, Some(body)).await;
        assert!(st.is_client_error(), "{who} EDITED IT: {j}");
    }
    mark(J::Null).await;
    for (moment, key, field, v) in [
        ("start", "required_at_start", "leads_group", "acquired"),
        ("middle", "required_midway", "plans_work", "in_progress"),
        ("end", "required_at_end", "remarks", "Ready for more"),
    ] {
        let id = match moment {
            "start" => start.clone(),
            _ => w.by_hand("vol", moment).await,
        };
        let (_, j) = w.cmd("vol", &id, "hand_in").await;
        assert_eq!(j["code"], "volunteer_assessment.no_mark", "NO MARK: {j}");
        let key = format!("volunteer_assessment.{key}");
        w.setting(&key, json!([field])).await;
        let (st, j) = w.cmd("vol", &id, "hand_in").await;
        assert_eq!(st, StatusCode::CONFLICT, "{moment} EMPTY: {j}");
        assert!(j.to_string().contains(field), "{moment} asks for: {j}");
        let (st, j) = w.fill("vol", &id, json!({ field: v })).await;
        assert_eq!(st, StatusCode::OK, "{moment}: {j}");
        w.submit("vol", &id).await;
        let (st, j) = w.fill("vol", &id, json!({ field: null })).await;
        assert_eq!(st, StatusCode::CONFLICT, "WRITTEN ONCE SUBMITTED: {j}");
        w.setting(&key, json!([])).await;
    }
    // What it is about never changes, and the person opens none.
    let (st, j) = w.fill("vol", &start, json!({ "kind": "end" })).await;
    assert!(st.is_client_error(), "THE KIND CHANGED: {j}");
    let body = w.body_for("vol2", "start");
    for who in ["vol2", "vol", "coord_b", "parent", "child"] {
        let (st, j) = w.call("POST", PATH, who, Some(body.clone())).await;
        // The other site's coordinator does not even find this one.
        let want = if who == "coord_b" { 404 } else { 403 };
        assert_eq!(st.as_u16(), want, "{who} OPENED ONE: {j}");
    }
    let (st, j) = w.call("POST", PATH, "coord_a", Some(body.clone())).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let theirs = j["id"].as_str().unwrap().to_string();
    let mut twice = body;
    twice["commitment_starts_on"] = json!("2026-10-01");
    let (st, j) = w.call("POST", PATH, "coord_a", Some(twice)).await;
    assert_eq!(st, StatusCode::CONFLICT, "THE SAME ONE TWICE: {j}");
    let mut bad = w.body_for("vol2", "end");
    bad["commitment_ends_on"] = json!("2026-09-01");
    let (st, j) = w.call("POST", PATH, "coord_a", Some(bad)).await;
    assert_eq!(j["code"], "volunteer_assessment.days", "{st} {j}");
    let (st, j) = w
        .call("POST", PATH, "coord_a", Some(w.body_for("child", "end")))
        .await;
    assert_eq!(
        j["code"], "volunteer_assessment.person_not_eligible",
        "FOR A PUPIL: {st} {j}"
    );

    // Where the agency lists coordinators, theirs writes for them; one above decides.
    let key = "volunteer_assessment.filled_by";
    w.setting(key, json!(["tutor", "coordinator"])).await;
    w.setting("volunteer_assessment.required_at_start", json!([]))
        .await;
    let (st, _) = w.fill("coord_b", &theirs, json!({ "remarks": "x" })).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "ANOTHER SITE'S WROTE IT");
    w.submit("coord_a", &theirs).await;
    // Submitted by someone else, it is still about them.
    let (_, j) = w.cmd("vol2", &theirs, "approve").await;
    assert_eq!(
        j["code"], "volunteer_assessment.own",
        "VALIDATED THEIR OWN: {j}"
    );
    for who in ["coord_a", "coord_self"] {
        for c in ["approve", "send_back", "discard"] {
            let (st, j) = w.cmd(who, &theirs, c).await;
            assert!(st.is_client_error(), "{who} RAN {c} ON A PEER'S: {j}");
        }
    }
    assert_eq!(w.list("coord_a", "vol2").await.len(), 1, "still read");
    // Deleted by a manager, it is a manager's to take back.
    for (who, c, want) in [
        ("manager", "discard", 200),
        ("coord_a", "reinstate", 403),
        ("manager", "reinstate", 200),
    ] {
        let (st, j) = w.cmd(who, &theirs, c).await;
        assert_eq!(st.as_u16(), want, "UNDONE BELOW: {who} {c}: {j}");
    }
    w.submit("coord_a", &theirs).await;
    let (st, j) = w.cmd("manager", &theirs, "approve").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // A manager who coordinates the site too does not validate what they submitted.
    w.db.bootstrap_member(
        w.tenant,
        ActorId(w.id["manager"]),
        w.site_a,
        "coordinator",
        &[w.site_a],
    )
    .await;
    let id = w.by_hand("vol2", "end").await;
    w.setting("volunteer_assessment.required_at_end", json!([]))
        .await;
    w.submit("manager", &id).await;
    let (_, j) = w.cmd("manager", &id, "approve").await;
    assert_eq!(
        j["code"], "volunteer_assessment.own",
        "VALIDATED WHAT THEY SUBMITTED: {j}"
    );
    w.done().await;
}

/// Staff in scope validate, return, delete and take back; nobody does on their own, whatever other role they hold. The
/// person no longer finds a deleted one.
#[tokio::test]
async fn staff_decide_and_nobody_their_own() {
    let Some(w) = world().await else { return };
    let id = w.by_hand("vol", "start").await;
    let own = w.by_hand("coord_self", "start").await;
    let go = async |who: &str, id: &str, c: &str, want: &str| {
        let (st, j) = w.cmd(who, id, c).await;
        assert_eq!(st, StatusCode::OK, "{who} {c}: {j}");
        assert_eq!(j["status"], want, "{c}: {j}");
    };
    // The one refusal of each decision on one's own, and none for a colleague.
    for (submitted, c, after) in [
        (true, "send_back", "to_enter"),
        (true, "discard", "deleted"),
        (false, "reinstate", "to_enter"),
        (true, "approve", "validated"),
    ] {
        if submitted {
            w.submit("vol", &id).await;
            w.submit("coord_self", &own).await;
        }
        let (st, j) = w.cmd("coord_b", &id, c).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "ANOTHER SITE'S {c}: {j}");
        if c == "reinstate" {
            // Hidden from the person, a deleted one is not theirs to take back, whatever other role they hold.
            let (st, j) = w.cmd("coord_self", &own, c).await;
            assert_eq!(st, StatusCode::NOT_FOUND, "TOOK THEIRS BACK: {j}");
        } else {
            let (st, j) = w.cmd("vol", &id, c).await;
            assert_eq!(st, StatusCode::CONFLICT, "THE PERSON RAN {c}: {j}");
            let (_, j) = w.cmd("coord_self", &own, c).await;
            assert_eq!(j["code"], "volunteer_assessment.own", "RAN {c} ON THEIRS");
        }
        go("coord_a", &id, c, after).await;
        go("manager", &own, c, after).await;
        let seen = w.list("vol", "vol").await.len();
        assert_eq!(seen, usize::from(after != "deleted"), "after {c}");
    }
    let (st, j) = w.cmd("manager", &id, "discard").await;
    assert_eq!(st, StatusCode::CONFLICT, "A VALIDATED ONE DELETED: {j}");
    w.done().await;
}

/// Each command runs from its own states alone, whoever runs it, and keeps when it was submitted and validated.
#[tokio::test]
async fn each_step_has_its_place() {
    let Some(w) = world().await else { return };
    let id = w.by_hand("vol", "start").await;
    let dates = async |submitted: bool, validated: bool, at: &str| {
        let row = w.list("manager", "vol").await.remove(0);
        let said = |f: &str| !row[f].is_null();
        assert_eq!(
            [
                said("submitted_at"),
                said("submitted_by"),
                said("validated_at")
            ],
            [submitted, submitted, validated],
            "THE DATES WHEN {at}"
        );
    };
    let no = async |who: &str, commands: &[&str], at: &str| {
        for c in commands {
            let (st, j) = match *c {
                "fill_in" => w.fill(who, &id, json!({ "remarks": "x" })).await,
                c => w.cmd(who, &id, c).await,
            };
            assert_eq!(st, StatusCode::CONFLICT, "{c} WHEN {at}: {j}");
        }
    };
    let run = async |c: &str| {
        let (st, j) = w.cmd("manager", &id, c).await;
        assert_eq!(st, StatusCode::OK, "{c}: {j}");
    };
    no(
        "manager",
        &["approve", "send_back", "reinstate"],
        "to enter",
    )
    .await;
    w.submit("vol", &id).await;
    dates(true, false, "submitted").await;
    no("manager", &["reinstate"], "submitted").await;
    no("vol", &["hand_in", "fill_in"], "submitted").await;
    run("send_back").await;
    dates(false, false, "sent back").await;
    w.submit("vol", &id).await;
    run("discard").await;
    no("manager", &["approve", "send_back", "discard"], "deleted").await;
    let writers = json!(["tutor", "coordinator"]);
    w.setting("volunteer_assessment.filled_by", writers).await;
    no("coord_a", &["hand_in", "fill_in"], "deleted").await;
    run("reinstate").await;
    dates(false, false, "taken back").await;
    w.submit("vol", &id).await;
    run("approve").await;
    dates(true, true, "validated").await;
    let staff = ["approve", "send_back", "discard", "reinstate"];
    no("manager", &staff, "validated").await;
    no("vol", &["hand_in", "fill_in"], "validated").await;
    w.done().await;
}

/// The principal that opens them changes none; the system timer reads none.
#[tokio::test]
async fn the_run_only_opens() {
    let Some(w) = world().await else { return };
    let id: Uuid = w.by_hand("vol", "start").await.parse().unwrap();
    let k = &w.s.kernel;
    let me = kernel::automations::principal_ctx(w.tenant, mod_reports::moments::PRINCIPAL);
    let table = "volunteer_assessments";
    k.get(&me, table, RecordId(id)).await.unwrap();
    let change = Record::from([("remarks".to_string(), Value::Text("x".into()))]);
    let r = k.update(&me, table, RecordId(id), change).await;
    assert!(r.is_err(), "THE RUN CHANGED ONE");
    let timer = RequestCtx::system(w.tenant, kernel_api::Cause::Timer);
    let r = k.get(&timer, table, RecordId(id)).await;
    assert!(r.is_err(), "THE TIMER READ ONE");
    w.done().await;
}

/// The kinds staff write. Each is started in its writer's name, asks its own fields, and is validated above them.
#[tokio::test]
async fn staff_write_the_four_other_kinds() {
    let Some(w) = world().await else { return };
    for (kind, about, empty, answers) in [
        ("general", true, "remarks", json!({ "remarks": "Reliable" })),
        (
            "named",
            true,
            "overall",
            json!({ "birth_date": "2001-05-04", "overall": "Ready to lead" }),
        ),
        (
            "school_board",
            false,
            "remarks",
            json!({ "remarks": "Four sites" }),
        ),
        ("other", false, "remarks", json!({ "remarks": "A visit" })),
    ] {
        let id = w
            .started("coord_a", w.staff_body("coord_a", kind, about))
            .await;
        let (st, j) = w.cmd("coord_a", &id, "turn_in").await;
        assert_eq!(st, StatusCode::CONFLICT, "{kind} SUBMITTED EMPTY: {j}");
        assert_eq!(j["code"], "command.field_required", "{kind}: {j}");
        assert!(j.to_string().contains(empty), "{kind} ASKS OTHERWISE: {j}");
        if kind == "named" {
            let half = json!({ "overall": "Ready to lead" });
            w.wrote("coord_a", &id, half).await;
            let (_, j) = w.cmd("coord_a", &id, "turn_in").await;
            let asked =
                j["code"] == "command.field_required" && j.to_string().contains("birth_date");
            assert!(asked, "NO DATE OF BIRTH ASKED: {j}");
        }
        w.wrote("coord_a", &id, answers).await;
        // The writer and those who coordinate beside them decide nothing; a manager does.
        w.ran("coord_a", &id, "turn_in", 200).await;
        w.ran("coord_a", &id, "approve", 409).await;
        w.ran("coord_a", &id, "discard", 409).await;
        let other = if about { 403 } else { 404 };
        w.ran("coord_self", &id, "approve", other).await;
        w.ran("coord_b", &id, "approve", 404).await;
        w.ran("manager", &id, "approve", 200).await;
    }
    // One a manager wrote is validated by another manager.
    let id = w
        .started("manager", w.staff_body("manager", "other", false))
        .await;
    w.wrote("manager", &id, json!({ "remarks": "x" })).await;
    w.ran("manager", &id, "turn_in", 200).await;
    let j = w.ran("manager", &id, "approve", 409).await;
    assert_eq!(
        j["code"], "volunteer_assessment.own",
        "A MANAGER ALONE: {j}"
    );
    let second = ActorId(w.id["coord_b"]);
    w.db.bootstrap_member(w.tenant, second, w.site_b, "manager", &[])
        .await;
    for c in ["send_back", "discard"] {
        let (_, j) = w.cmd("manager", &id, c).await;
        let own = "volunteer_assessment.own";
        assert_eq!(j["code"], own, "DECIDED ON THEIR OWN: {c} {j}");
    }
    // Written until it is submitted, by a manager too: never once submitted, validated or deleted.
    let frozen = async |at: &str| {
        let text = json!({ "remarks": "y" });
        let (st, j) = w.write("manager", &id, "write_up", text).await;
        assert_eq!(st, StatusCode::CONFLICT, "WRITTEN WHEN {at}: {j}");
        let (st, j) = w.cmd("manager", &id, "turn_in").await;
        assert_eq!(st, StatusCode::CONFLICT, "SUBMITTED WHEN {at}: {j}");
    };
    frozen("submitted").await;
    w.ran("coord_b", &id, "discard", 200).await;
    frozen("deleted").await;
    let (st, j) = w.cmd("manager", &id, "reinstate").await;
    assert_eq!(st, StatusCode::CONFLICT, "A MANAGER TOOK THEIRS BACK: {j}");
    w.ran("coord_b", &id, "reinstate", 200).await;
    w.ran("manager", &id, "turn_in", 200).await;
    w.ran("coord_b", &id, "approve", 200).await;
    frozen("validated").await;
    w.done().await;
}

/// What a kind needs, and who may start it: a coordinator in their own name, at their sites; a manager for any of them.
#[tokio::test]
async fn each_kind_says_what_it_needs_and_who_starts_it() {
    let Some(w) = world().await else { return };
    let refused = async |who: &str, body: J, want: &str, why: &str| {
        let (st, j) = w.call("POST", PATH, who, Some(body)).await;
        let said = match j["code"].as_str() {
            _ if st == StatusCode::CREATED => "created",
            Some(c) => c,
            None => "",
        };
        assert_eq!(said, want, "{why}: {st} {j}");
    };
    let with = |mut body: J, key: &str, v: J| {
        body[key] = v;
        body
    };
    let general = w.staff_body("coord_a", "general", true);
    let board = w.staff_body("coord_a", "school_board", false);
    let (person, writer) = (
        "volunteer_assessment.person_required",
        "volunteer_assessment.writer",
    );
    let nobody = with(general.clone(), "person_id", J::Null);
    refused("coord_a", nobody, person, "ABOUT NOBODY").await;
    let nowhere = with(board.clone(), "person_id", json!(w.id["vol"]));
    refused("coord_a", nowhere, person, "SOMEBODY WITHOUT A SITE").await;
    let days = with(board.clone(), "commitment_starts_on", json!("2026-09-01"));
    let no_days = "volunteer_assessment.days";
    refused("coord_a", days, no_days, "DAYS OF NO COMMITMENT").await;
    let last = with(board.clone(), "commitment_ends_on", json!("2027-03-01"));
    refused("coord_a", last, no_days, "A LAST DAY OF NO COMMITMENT").await;
    let none = with(w.body_for("vol", "start"), "commitment_ends_on", J::Null);
    refused("coord_a", none, no_days, "A MOMENT WITHOUT DAYS").await;
    let moment = with(
        w.body_for("vol", "start"),
        "written_by",
        json!(w.id["coord_a"]),
    );
    refused("coord_a", moment, writer, "A MOMENT WITH A WRITER").await;
    let anon = with(board.clone(), "written_by", J::Null);
    refused("manager", anon, writer, "WITHOUT A WRITER").await;
    let tutor = with(board.clone(), "written_by", json!(w.id["vol"]));
    refused("manager", tutor, writer, "WRITTEN BY A VOLUNTEER").await;
    let pupil = with(general.clone(), "person_id", json!(w.id["child"]));
    let not = "volunteer_assessment.person_not_eligible";
    refused("coord_a", pupil, not, "ABOUT A PUPIL").await;
    let own = with(
        w.staff_body("coord_self", "general", true),
        "person_id",
        json!(w.id["coord_self"]),
    );
    let own_code = "volunteer_assessment.own";
    refused("manager", own, own_code, "ABOUT ITS WRITER").await;

    // In someone else's name, or by someone who is no staff.
    let theirs = w.staff_body("coord_self", "general", true);
    let no = "access.forbidden";
    refused("coord_a", theirs.clone(), no, "IN A COLLEAGUE'S NAME").await;
    refused("vol2", board.clone(), no, "BY A VOLUNTEER").await;
    refused("parent", board.clone(), no, "BY A PARENT").await;
    refused(
        "manager",
        theirs,
        "created",
        "a manager names a coordinator",
    )
    .await;
    refused("coord_a", general.clone(), "record.duplicate", "TWICE").await;
    // Nobody named: as many as they write.
    for _ in 0..2 {
        refused("coord_a", board.clone(), "created", "for the school board").await;
    }

    // Kinds the agency does not use, and roles it does not let write one.
    let kinds = json!(["general", "named", "other"]);
    w.setting("volunteer_assessment.kinds", kinds).await;
    let off = "volunteer_assessment.kind_off";
    refused("coord_a", board.clone(), off, "A KIND NOT USED").await;
    let all = json!(["general", "named", "school_board", "other"]);
    w.setting("volunteer_assessment.kinds", all).await;
    for (kind, about) in [
        ("general", true),
        ("named", true),
        ("school_board", false),
        ("other", false),
    ] {
        let key = format!("volunteer_assessment.{kind}_by");
        w.setting(&key, json!(["manager"])).await;
        let mut body = w.staff_body("coord_a", kind, about);
        if about {
            body["person_id"] = json!(w.id["coord_self"]);
        }
        let why = format!("{kind} BY A ROLE NOT LISTED");
        refused("coord_a", body.clone(), writer, &why).await;
        w.setting(&key, json!(["coordinator"])).await;
        let manager = with(body.clone(), "written_by", json!(w.id["manager"]));
        let why = format!("{kind} BY A MANAGER NOT LISTED");
        refused("manager", manager, writer, &why).await;
        refused("coord_a", body, "created", kind).await;
    }
    // A role taken off the list later leaves what was started to its writer.
    let started = w
        .started("coord_a", w.staff_body("coord_a", "other", false))
        .await;
    let key = "volunteer_assessment.other_by";
    w.setting(key, json!(["manager"])).await;
    w.wrote("coord_a", &started, json!({ "remarks": "x" }))
        .await;
    w.ran("coord_a", &started, "turn_in", 200).await;
    // Several people at once are one each.
    let named = |who: &str| {
        let mut b = w.staff_body("coord_a", "named", true);
        b["person_id"] = json!(w.id[who]);
        b
    };
    for who in ["vol", "vol2"] {
        refused("coord_a", named(who), "created", "one for each person").await;
    }
    w.done().await;
}

/// Its writer alone writes and submits it, and only until it is submitted; the volunteer's command does not reach it, nor
/// the staff's one theirs.
#[tokio::test]
async fn only_its_writer_writes_one() {
    let Some(w) = world().await else { return };
    let all = json!(["tutor", "coordinator"]);
    w.setting("volunteer_assessment.filled_by", all).await;
    let id = w
        .started("coord_a", w.staff_body("coord_a", "general", true))
        .await;
    let text = json!({ "remarks": "x" });
    let write = async |who: &str, id: &str, command: &str, want: u16, why: &str| {
        let (st, j) = w.write(who, id, command, text.clone()).await;
        assert_eq!(st.as_u16(), want, "{why}: {who} {command} {j}");
    };
    write("coord_self", &id, "write_up", 409, "A COLLEAGUE WROTE IT").await;
    write("manager", &id, "write_up", 409, "A MANAGER WROTE IT").await;
    write("vol", &id, "write_up", 404, "THE PERSON WROTE IT").await;
    write(
        "coord_a",
        &id,
        "fill_in",
        409,
        "WRITTEN AS THE PERSON'S OWN",
    )
    .await;
    write("coord_a", &id, "write_up", 200, "its writer").await;
    let (st, j) = w.cmd("manager", &id, "turn_in").await;
    assert_eq!(st.as_u16(), 409, "A MANAGER SUBMITTED IT: {j}");
    let (_, j) = w.cmd("coord_a", &id, "hand_in").await;
    let not = "volunteer_assessment.not_writer";
    assert_eq!(j["code"], not, "SUBMITTED AS THE PERSON'S OWN: {j}");
    // A colleague deletes no draft either.
    let (st, j) = w.cmd("coord_self", &id, "discard").await;
    assert_eq!(st.as_u16(), 403, "A COLLEAGUE DELETED A DRAFT: {j}");
    w.ran("coord_a", &id, "turn_in", 200).await;
    write("coord_a", &id, "write_up", 409, "WRITTEN ONCE SUBMITTED").await;
    w.ran("manager", &id, "send_back", 200).await;
    write("coord_a", &id, "write_up", 200, "sent back").await;
    // Deleted by a manager, its writer does not take it back.
    w.ran("manager", &id, "discard", 200).await;
    let (st, j) = w.cmd("coord_a", &id, "reinstate").await;
    assert_eq!(st.as_u16(), 409, "ITS WRITER TOOK IT BACK: {j}");
    w.ran("manager", &id, "reinstate", 200).await;
    let (st, j) = w.cmd("coord_a", &id, "discard").await;
    assert_eq!(st.as_u16(), 409, "ITS WRITER DELETED IT: {j}");
    // The date of birth is a named one's, and past.
    let named = w
        .started("coord_a", w.staff_body("coord_a", "named", true))
        .await;
    for (id, born, why) in [
        (&id, "2001-05-04", "A DATE OF BIRTH ON A GENERAL ONE"),
        (&named, "2999-01-01", "BORN LATER"),
    ] {
        let fields = json!({ "birth_date": born });
        let (_, j) = w.write("coord_a", id, "write_up", fields).await;
        assert_eq!(j["code"], "volunteer_assessment.birth_date", "{why}: {j}");
    }
    // A moment is the person's own: no staff command writes it.
    let own = w.by_hand("vol", "start").await;
    write("coord_a", &own, "write_up", 409, "STAFF WROTE A MOMENT").await;
    let (st, j) = w.cmd("coord_a", &own, "turn_in").await;
    assert!(st.is_client_error(), "STAFF SUBMITTED A MOMENT: {j}");
    w.done().await;
}

/// The writer has left: a manager hands their unfinished text, with what it says, to another who may write that kind for
/// that person, as when one is started. Nobody else does, its writer included, and one submitted keeps its writer.
#[tokio::test]
async fn a_manager_hands_an_unfinished_text_over() {
    let Some(w) = world().await else { return };
    let give = async |by: &str, id: &str, to: &str| w.give(by, id, w.id[to]).await;
    let no = |st: u16, code: &str| (st, code.to_string());
    let read = async |id: &str| {
        let (st, j) = w
            .call("GET", &format!("{PATH}/{id}"), "manager", None)
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        j
    };
    let id = w
        .started("coord_a", w.staff_body("coord_a", "named", true))
        .await;
    let half = json!({ "birth_date": "2001-05-04", "remarks": "half" });
    w.wrote("coord_a", &id, half).await;
    // Its writer, a colleague at the site, who it is about, another site, another agency.
    let own = no(409, "volunteer_assessment.own");
    assert_eq!(
        give("coord_a", &id, "coord_self").await,
        own,
        "ITS WRITER GAVE IT"
    );
    let colleague = give("coord_self", &id, "coord_self").await;
    assert_eq!(colleague.0, 403, "A COLLEAGUE TOOK IT: {}", colleague.1);
    for who in ["vol", "coord_b", "parent", "other"] {
        assert_eq!(give(who, &id, "coord_self").await.0, 404, "{who} GAVE IT");
    }
    // The new writer: a role that writes that kind, and not who it is about.
    let writer = no(422, "volunteer_assessment.writer");
    assert_eq!(
        give("manager", &id, "vol2").await,
        writer,
        "GIVEN TO A TUTOR"
    );
    for (who, id_of) in [
        ("NOBODY", Uuid::now_v7()),
        ("ANOTHER AGENCY", w.id["other"]),
    ] {
        assert_eq!(
            w.give("manager", &id, id_of).await,
            writer,
            "GIVEN TO {who}"
        );
    }
    let same = no(409, "volunteer_assessment.same_writer");
    assert_eq!(
        give("manager", &id, "coord_a").await,
        same,
        "GIVEN TO THE SAME WRITER"
    );
    let path = format!("/v1/commands/volunteer_assessments/{id}/hand_over");
    let (st, j) = w
        .call("POST", &path, "manager", Some(json!({ "inputs": {} })))
        .await;
    assert_eq!(
        (st.as_u16(), &j["code"]),
        (422, &json!("command.input_required")),
        "GIVEN TO NO ONE: {j}"
    );
    w.setting("volunteer_assessment.named_by", json!(["manager"]))
        .await;
    let refused = give("manager", &id, "coord_self").await;
    assert_eq!(
        refused, writer,
        "GIVEN TO A ROLE THAT DOES NOT WRITE THAT KIND"
    );
    w.setting(
        "volunteer_assessment.named_by",
        json!(["coordinator", "manager"]),
    )
    .await;
    w.db.bootstrap_member(
        w.tenant,
        ActorId(w.id["vol"]),
        w.site_a,
        "coordinator",
        &[w.site_a],
    )
    .await;
    let (st, code) = give("manager", &id, "vol").await;
    assert_eq!(
        (st, code.as_str()),
        (409, "volunteer_assessment.own"),
        "GIVEN TO WHO IT IS ABOUT"
    );
    assert_eq!(read(&id).await["written_by"], json!(w.id["coord_a"]));
    // Given: what it says stays, the new writer goes on, the one before no longer writes it.
    assert_eq!(give("manager", &id, "coord_self").await.0, 200);
    let j = read(&id).await;
    assert_eq!(
        (&j["written_by"], &j["remarks"]),
        (&json!(w.id["coord_self"]), &json!("half")),
        "{j}"
    );
    let (st, j) = w
        .write("coord_a", &id, "write_up", json!({ "remarks": "x" }))
        .await;
    assert_eq!(
        st,
        StatusCode::CONFLICT,
        "THE ONE BEFORE STILL WRITES IT: {j}"
    );
    w.wrote("coord_self", &id, json!({ "overall": "Good" }))
        .await;
    // The audit log keeps who wrote before and to whom it went; the history shows the step, and names nobody (GA17).
    let trail = w.db.trail(w.tenant, id.parse().unwrap()).await;
    let steps: Vec<(&str, Uuid)> = trail.iter().map(|e| (e.0.as_str(), e.1)).collect();
    let (first, second, by) = (w.id["coord_a"], w.id["coord_self"], w.id["manager"]);
    let want = [
        ("create", first),
        ("write_up", first),
        ("hand_over", by),
        ("write_up", second),
    ];
    assert_eq!(steps, want, "WHO WROTE BEFORE IS LOST");
    let to = format!(
        "SELECT count(*) FROM trail WHERE record_id = '{id}' AND action = 'hand_over' AND inputs->>'written_by' = '{second}'"
    );
    assert_eq!(w.db.scalar(&to).await, 1, "TO WHOM IS LOST");
    let (_, h) = w
        .call(
            "GET",
            &format!("/v1/history/volunteer_assessment/{id}"),
            "manager",
            None,
        )
        .await;
    assert_eq!(h["items"][1]["action"], "hand_over", "{h}");
    assert!(!h.to_string().contains(&second.to_string()), "{h}");
    // Submitted, validated or deleted, it never changes writer.
    for (who, step) in [("coord_self", "turn_in"), ("manager", "approve")] {
        w.ran(who, &id, step, 200).await;
        assert_eq!(
            give("manager", &id, "coord_a").await.0,
            409,
            "GIVEN AFTER {step}"
        );
    }
    let board = w
        .started("coord_a", w.staff_body("coord_a", "school_board", false))
        .await;
    w.ran("manager", &board, "discard", 200).await;
    assert_eq!(
        give("manager", &board, "manager").await.0,
        409,
        "A DELETED ONE GIVEN"
    );
    // Taken back, a manager may take it on.
    w.ran("manager", &board, "reinstate", 200).await;
    assert_eq!(give("manager", &board, "manager").await.0, 200);
    // A moment is the volunteer's: it has no writer to change.
    let moment = w.by_hand("vol2", "start").await;
    let not_writer = no(409, "volunteer_assessment.not_writer");
    assert_eq!(
        give("manager", &moment, "coord_a").await,
        not_writer,
        "A MOMENT GIVEN"
    );
    w.done().await;
}

/// Nobody who wrote a text decides on it once another holds the pen, however often it changes hands: else a manager
/// validates their own words. The record keeps them all, one named who wrote nothing included.
#[tokio::test]
async fn who_wrote_before_decides_nothing() {
    let Some(w) = world().await else { return };
    // A second manager, who coordinates another site too.
    w.db.bootstrap_member(w.tenant, ActorId(w.id["coord_b"]), w.site_b, "manager", &[])
        .await;
    let id = w
        .started("manager", w.staff_body("manager", "general", true))
        .await;
    w.wrote("manager", &id, json!({ "remarks": "MANAGER WORDS" }))
        .await;
    let given = async |to: &str| {
        let r = w.give("coord_b", &id, w.id[to]).await;
        assert_eq!(r.0, 200, "given to {to}: {}", r.1);
    };
    let refused = async |who: &str, command: &str, why: &str| {
        let (st, j) = w.cmd(who, &id, command).await;
        let want = (StatusCode::CONFLICT, &json!("volunteer_assessment.own"));
        assert_eq!((st, &j["code"]), want, "{why} {command}: {j}");
    };
    given("coord_a").await;
    w.ran("coord_a", &id, "turn_in", 200).await;
    for command in ["approve", "send_back", "discard"] {
        refused("manager", command, "WHO WROTE BEFORE RAN").await;
    }
    w.ran("coord_b", &id, "send_back", 200).await;
    // Twice handed over, the first one is still known.
    given("coord_self").await;
    w.ran("coord_self", &id, "turn_in", 200).await;
    refused("manager", "approve", "THE FIRST OF TWO RAN").await;
    let (_, j) = w
        .call("GET", &format!("{PATH}/{id}"), "coord_b", None)
        .await;
    let wrote = json!([w.id["manager"], w.id["coord_a"]]);
    assert_eq!(j["former_writers"], wrote, "{j}");
    w.ran("coord_b", &id, "discard", 200).await;
    refused("manager", "reinstate", "WHO WROTE BEFORE RAN").await;
    w.ran("coord_b", &id, "reinstate", 200).await;
    // Back to one of them, then on: named once.
    given("manager").await;
    given("coord_self").await;
    w.ran("coord_self", &id, "turn_in", 200).await;
    let j = w.ran("coord_b", &id, "approve", 200).await;
    let mut all: Vec<&str> = (j["former_writers"].as_array().unwrap().iter())
        .map(|x| x.as_str().unwrap())
        .collect();
    all.sort_unstable();
    all.dedup();
    assert_eq!(
        all.len(),
        j["former_writers"].as_array().unwrap().len(),
        "NAMED TWICE: {j}"
    );
    // Named, they left without a word: kept too. A kind turned off since, or a volunteer who left, stops nothing.
    let id = w
        .started("manager", w.staff_body("coord_a", "named", true))
        .await;
    w.leaves("coord_a").await;
    w.leaves("vol").await;
    w.setting("volunteer_assessment.kinds", json!(["general"]))
        .await;
    let writer = (422, "volunteer_assessment.writer".to_string());
    assert_eq!(w.give("manager", &id, w.id["manager"]).await.0, 200);
    assert_eq!(
        w.give("coord_b", &id, w.id["coord_a"]).await,
        writer,
        "GIVEN TO ONE WHO LEFT"
    );
    let (_, j) = w
        .call("GET", &format!("{PATH}/{id}"), "manager", None)
        .await;
    assert_eq!(j["former_writers"], json!([w.id["coord_a"]]), "{j}");
    w.done().await;
}

/// A text of no site names its writer and no unit: who coordinates the whole agency still reaches that person (invites
/// them), and who coordinates one site, who may not read that text, does not.
#[tokio::test]
async fn a_text_of_no_site_leaves_its_writer_within_reach() {
    let Some(w) = world().await else { return };
    let invite = async |by: &str| {
        let body = json!({ "actor_id": w.id["coord_a"], "org_unit_id": w.site_a, "email": "coord@example.test" });
        let (st, j) = w
            .call("POST", "/v1/records/invitation", by, Some(body))
            .await;
        (
            st.as_u16(),
            j["code"].as_str().unwrap_or_default().to_string(),
        )
    };
    assert_eq!(invite("coord_self").await, (201, String::new()));
    let body =
        json!({ "kind": "school_board", "school_year": 2026, "written_by": w.id["coord_a"] });
    let id = w.started("coord_a", body).await;
    let out = (403, "identity.invitee_out_of_scope".to_string());
    assert_eq!(
        invite("coord_self").await,
        out,
        "ONE SITE REACHES WHO WROTE FOR NO SITE"
    );
    assert_eq!(
        invite("admin").await,
        (201, String::new()),
        "THE WHOLE AGENCY LOST ITS WRITER"
    );
    // Nor once it is deleted.
    w.ran("manager", &id, "discard", 200).await;
    assert_eq!(invite("admin").await, (201, String::new()));
    w.done().await;
}

/// Who reads one: its writer, managers, and who coordinates its site; the person it is about once it is validated, even
/// if they coordinate the site. The date of birth is for its writer and managers.
#[tokio::test]
async fn who_reads_what_staff_write() {
    let Some(w) = world().await else { return };
    let mut body = w.staff_body("coord_a", "named", true);
    body["person_id"] = json!(w.id["coord_self"]);
    let id = w.started("coord_a", body).await;
    let answers = json!({ "birth_date": "2001-05-04", "overall": "x" });
    w.wrote("coord_a", &id, answers).await;
    let board = w
        .started("coord_a", w.staff_body("coord_a", "school_board", false))
        .await;
    let seen = async |who: &str, id: &str| {
        let (st, j) = w.call("GET", &format!("{PATH}/{id}"), who, None).await;
        (st == StatusCode::OK).then_some(j)
    };
    for who in ["coord_b", "vol2", "parent", "child", "other"] {
        assert!(seen(who, &id).await.is_none(), "{who} READS IT");
    }
    for who in ["coord_self", "admin", "coord_b", "vol", "other"] {
        assert!(seen(who, &board).await.is_none(), "{who} READS THE BOARD'S");
    }
    assert!(seen("manager", &board).await.is_some());
    // Staff find it by the name of the person, as far as they read it.
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id)
         VALUES ('{}', '{}', '{}', 'Ada', 'Lovelace', 'staff', '{}')",
        w.tenant.0,
        Uuid::now_v7(),
        w.site_a,
        w.id["coord_self"]
    ))
    .await;
    for (who, words, n) in [
        ("coord_a", "lovelace", 1),
        ("manager", "lovelace%20ada", 1),
        ("coord_b", "lovelace", 0),
    ] {
        let (_, l) = w.call("GET", &format!("{PATH}?q={words}"), who, None).await;
        assert_eq!(l["total"], json!(n), "{who} FINDS ONE by {words}: {l}");
    }
    for step in ["to enter", "submitted"] {
        assert!(seen("coord_self", &id).await.is_none(), "READ WHEN {step}");
        w.ran("coord_self", &id, "discard", 404).await;
        if step == "to enter" {
            w.ran("coord_a", &id, "turn_in", 200).await;
        }
    }
    for (who, born) in [("coord_a", true), ("manager", true), ("admin", false)] {
        let j = seen(who, &id).await.unwrap();
        assert_eq!(
            j["birth_date"] == json!("2001-05-04"),
            born,
            "THE DATE OF BIRTH FOR {who}: {j}"
        );
    }
    w.ran("manager", &id, "approve", 200).await;
    let j = seen("coord_self", &id).await.expect("read once validated");
    assert_eq!(j["overall"], "x", "{j}");
    assert_ne!(j["birth_date"], "2001-05-04", "{j}");
    // Someone who only volunteers: nothing before, the whole of it but the date after.
    let theirs = w
        .started("coord_a", w.staff_body("coord_a", "named", true))
        .await;
    let answers = json!({ "birth_date": "2001-05-04", "overall": "y" });
    w.wrote("coord_a", &theirs, answers).await;
    w.ran("coord_a", &theirs, "turn_in", 200).await;
    assert!(seen("vol", &theirs).await.is_none(), "vol READS IT EARLY");
    w.ran("manager", &theirs, "approve", 200).await;
    let j = seen("vol", &theirs).await.expect("THE PERSON READS THEIRS");
    assert_eq!(j["overall"], "y", "{j}");
    assert_ne!(j["birth_date"], "2001-05-04", "{j}");
    // Opening one about oneself says the same whether there is one or not, whoever writes it.
    for role in ["coordinator", "manager"] {
        for (kind, writer) in [("named", "coord_self"), ("general", "coord_a")] {
            let mut own = w.staff_body(writer, kind, true);
            own["person_id"] = json!(w.id["coord_self"]);
            let (st, j) = w.call("POST", PATH, "coord_self", Some(own)).await;
            assert_eq!(
                st,
                StatusCode::FORBIDDEN,
                "TOLD OF THEIRS, {role} {kind}: {j}"
            );
        }
        let me = ActorId(w.id["coord_self"]);
        w.db.bootstrap_member(w.tenant, me, w.site_a, "manager", &[])
            .await;
    }
    let person = ActorId(w.id["coord_self"]);
    w.db.bootstrap_member(w.tenant, person, w.site_b, "manager", &[])
        .await;
    let j = seen("coord_self", &id).await.expect("read as a manager");
    assert_ne!(
        j["birth_date"], "2001-05-04",
        "A MANAGER READS THEIR OWN DATE OF BIRTH: {j}"
    );
    w.done().await;
}
