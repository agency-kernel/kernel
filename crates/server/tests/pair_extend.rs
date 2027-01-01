//! Extending the sessions of a pair (f-pair-extend): one pair or several, active or paused; only a clash on the same slot
//! blocks a date. Real database, real HTTP router, controlled clock.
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

/// A pair and its weekly series: Mondays 4, 11, 18 and 25 January 2027 at 17:00 in Paris.
struct Pair {
    id: Uuid,
    tutor: Uuid,
    child: Uuid,
    series: Uuid,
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

/// The start days of the listed sessions or blocked dates.
fn days(j: &J) -> Vec<String> {
    let mut d: Vec<String> = j
        .as_array()
        .unwrap_or_else(|| panic!("no list: {j}"))
        .iter()
        .map(|o| o["starts_at"].as_str().unwrap()[..10].to_string())
        .collect();
    d.sort();
    d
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

    async fn pair(&self, a: &Agency, status: &str) -> Pair {
        let (tutor, child) = self.people(a).await;
        let p = Uuid::now_v7();
        self.db
            .exec(&format!(
                "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, delivery_mode, provider_id,
                   beneficiary_id, starts_on, commitment_ends_on, status)
                 VALUES ('{}', '{p}', '{}', 'Pair', '{}', 'in_person', '{tutor}', '{child}', '2027-01-01',
                   '2027-01-31', 'active')",
                a.tenant.0,
                a.site,
                Uuid::now_v7()
            ))
            .await;
        let j = self
            .ok(
                a,
                "POST",
                "/v1/series",
                Some(json!({
                    "site_id": a.site, "provider_id": tutor, "beneficiary_id": child, "period_id": a.period,
                    "engagement_id": p, "title": "Maths", "starts_at": "2027-01-04T16:00:00Z",
                    "time_zone": "Europe/Paris", "rrule": "FREQ=WEEKLY;BYDAY=MO", "duration_minutes": 60,
                    "until_on": "2027-01-31",
                    "roster": [{ "party_id": tutor, "role": "provider" }, { "party_id": child, "role": "beneficiary" }],
                })),
            )
            .await;
        assert_eq!(j["occurrences"].as_array().unwrap().len(), 4, "{j}");
        self.db
            .exec(&format!(
                "UPDATE engagements SET status = '{status}' WHERE id = '{p}'"
            ))
            .await;
        Pair {
            id: p,
            tutor,
            child,
            series: id(&j["series"]["id"]),
        }
    }

    /// Another session of the tutor (with another pupil) at the pair's hour on `day`.
    async fn busy(&self, a: &Agency, tutor: Uuid, day: &str) -> Uuid {
        let (_, other) = self.people(a).await;
        let j = self
            .ok(
                a,
                "POST",
                "/v1/occurrences",
                Some(json!({
                    "site_id": a.site, "provider_id": tutor, "beneficiary_id": other, "title": "Other",
                    "starts_at": format!("{day}T16:30:00Z"), "ends_at": format!("{day}T17:30:00Z"),
                    "delivery_mode": "in_person",
                })),
            )
            .await;
        id(&j["id"])
    }

    async fn extend(&self, a: &Agency, pair: Uuid, until: &str, query: &str) -> (u16, J) {
        let path = format!("/v1/pairs/{pair}/extend{query}");
        let b = json!({ "until_on": until });
        send(&self.s, "POST", &path, &a.staff, Some(b)).await
    }

    async fn sessions(&self, p: &Pair) -> i64 {
        self.db
            .scalar(&format!(
                "SELECT count(*) FROM occurrences WHERE series_id = '{}'",
                p.series
            ))
            .await
    }

    async fn ends_on(&self, a: &Agency, p: &Pair) -> J {
        let path = format!("/v1/records/engagement/{}", p.id);
        self.ok(a, "GET", &path, None).await["commitment_ends_on"].clone()
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

const FEBRUARY: [&str; 4] = ["2027-02-01", "2027-02-08", "2027-02-15", "2027-02-22"];

/// A date whose slot is taken is left out and reported; every other date is planned, with its roster, and the pair's
/// end follows. The preview answers the same and keeps nothing; a freed slot is planned by the next extension.
#[tokio::test]
async fn only_a_clash_on_the_same_slot_blocks_a_date() {
    let Some(w) = world().await else { return };
    for status in ["active", "paused"] {
        let p = w.pair(&w.a, status).await;
        let first = w.busy(&w.a, p.tutor, "2027-02-08").await;
        let second = w.busy(&w.a, p.tutor, "2027-02-22").await;
        // The same day at another hour takes no slot of the pair.
        let (_, other) = w.people(&w.a).await;
        w.ok(
            &w.a,
            "POST",
            "/v1/occurrences",
            Some(json!({
                "site_id": w.a.site, "provider_id": p.tutor, "beneficiary_id": other, "title": "Earlier",
                "starts_at": "2027-02-15T10:00:00Z", "ends_at": "2027-02-15T11:00:00Z",
                "delivery_mode": "in_person",
            })),
        )
        .await;

        let (st, preview) = w.extend(&w.a, p.id, "2027-02-28", "?dry_run=true").await;
        assert_eq!(
            (st, &preview["dry_run"]),
            (200, &json!(true)),
            "a {status} pair's preview extends around a clash: {preview}"
        );
        assert_eq!(w.sessions(&p).await, 4, "a preview keeps no session");
        assert_eq!(
            w.ends_on(&w.a, &p).await,
            json!("2027-01-31"),
            "a preview moves no end"
        );

        let (st, j) = w.extend(&w.a, p.id, "2027-02-28", "").await;
        assert_eq!(st, 200, "a {status} pair extends around a clash: {j}");
        assert_eq!(days(&j["items"]), [FEBRUARY[0], FEBRUARY[2]], "{j}");
        assert_eq!(days(&j["blocked"]), [FEBRUARY[1], FEBRUARY[3]], "{j}");
        assert_eq!(
            (days(&preview["items"]), &preview["blocked"]),
            (days(&j["items"]), &j["blocked"]),
            "the preview is the write"
        );
        let clashes: Vec<(&J, Uuid)> = j["blocked"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| (&b["code"], id(&b["params"]["conflicts"][0]["id"])))
            .collect();
        let code = json!("occurrence.conflict");
        assert_eq!(clashes, [(&code, first), (&code, second)], "{j}");
        assert_eq!(id(&j["blocked"][0]["series_id"]), p.series);
        assert_eq!(
            w.ends_on(&w.a, &p).await,
            json!("2027-02-28"),
            "the pair's end follows its sessions"
        );
        let on_roster =
            w.db.scalar(&format!(
                "SELECT count(*) FROM participations WHERE party_id = '{}'",
                p.child
            ))
            .await;
        assert_eq!(on_roster, 6, "each new session has its roster");

        // Again: only what is still missing. The slot freed meanwhile is planned.
        w.ok(
            &w.a,
            "POST",
            &format!("/v1/commands/occurrences/{first}/cancel"),
            Some(json!({ "inputs": { "reason": "provider_unavailable" } })),
        )
        .await;
        let (_, j) = w.extend(&w.a, p.id, "2027-02-28", "").await;
        assert_eq!(days(&j["items"]), [FEBRUARY[1]], "{j}");
        assert_eq!(days(&j["blocked"]), [FEBRUARY[3]], "{j}");
        assert_eq!(w.sessions(&p).await, 7);
    }
    w.done().await;
}

/// A series split by an edit goes on from its last part only, and requests sent at once plan each date once.
#[tokio::test]
async fn a_split_series_and_two_requests_at_once_plan_each_date_once() {
    let Some(w) = world().await else { return };
    let p = w.pair(&w.a, "active").await;
    let j = w.ok(&w.a, "GET", "/v1/occurrences?limit=200", None).await;
    let from = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["starts_at"].as_str().unwrap().starts_with("2027-01-18"))
        .unwrap()["id"]
        .clone();
    let edit = format!("/v1/occurrences/{}/edit", id(&from));
    let b = json!({ "scope": "following", "local_time": "18:00:00" });
    w.ok(&w.a, "POST", &edit, Some(b)).await;

    let (one, two) = tokio::join!(
        w.extend(&w.a, p.id, "2027-02-28", ""),
        w.extend(&w.a, p.id, "2027-02-28", "")
    );
    assert_eq!(
        (one.0, two.0),
        (200, 200),
        "both requests are answered: {} {}",
        one.1,
        two.1
    );
    let mut added = days(&one.1["items"]);
    added.extend(days(&two.1["items"]));
    added.sort();
    assert_eq!(added, FEBRUARY, "each date once: {} {}", one.1, two.1);
    for j in [&one.1, &two.1] {
        assert_eq!(j["blocked"], json!([]), "none blocks itself: {j}");
        for o in j["items"].as_array().unwrap() {
            let at = o["starts_at"].as_str().unwrap();
            assert!(at.ends_with("T17:00:00Z"), "at the new hour: {j}");
        }
    }
    w.done().await;
}

/// What refuses the whole extension writes nothing: a pair that ended, one without a series, an unknown one, another
/// agency's, a reader who may not change it. An earlier day shortens nothing.
#[tokio::test]
async fn a_refused_extension_changes_nothing() {
    let Some(w) = world().await else { return };
    let ended = w.pair(&w.a, "ended").await;
    // Its commitment ran past the day asked: nothing of the pair itself would change.
    w.db.exec(&format!(
        "UPDATE engagements SET commitment_ends_on = '2027-06-30' WHERE id = '{}'",
        ended.id
    ))
    .await;
    let (st, j) = w.extend(&w.a, ended.id, "2027-02-28", "").await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("lifecycle.read_only")),
        "an ended pair gains no session: {j}"
    );
    assert_eq!(w.sessions(&ended).await, 4);

    let bare = w.pair(&w.a, "active").await;
    w.db.exec(&format!(
        "UPDATE series SET engagement_id = NULL WHERE id = '{}'",
        bare.series
    ))
    .await;
    let (st, j) = w.extend(&w.a, bare.id, "2027-02-28", "").await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("series.none_for_pair")),
        "a pair without a series has nothing to extend: {j}"
    );
    assert_eq!(w.ends_on(&w.a, &bare).await, json!("2027-01-31"));
    let tok =
        w.s.auth
            .issue(w.a.tenant, ActorId(bare.child), 3600)
            .unwrap();
    let path = format!("/v1/pairs/{}/extend", bare.id);
    let b = json!({ "until_on": "2027-02-28" });
    let (st, j) = send(&w.s, "POST", &path, &tok, Some(b)).await;
    assert_eq!(
        (st, &j["code"]),
        (403, &json!("access.forbidden")),
        "who may not change a pair learns that it has no series: {j}"
    );

    let p = w.pair(&w.a, "active").await;
    let unknown = w.extend(&w.a, Uuid::now_v7(), "2027-02-28", "").await;
    let theirs = w.extend(&w.b, p.id, "2027-02-28", "").await;
    assert_eq!((unknown.0, &unknown), (404, &theirs), "told alike");
    // Who may not change it, on both routes: its tutor and its pupil read it (403); a tutor of other pairs and the
    // coordinator of another school do not know it (404).
    let other = w.pair(&w.a, "active").await;
    let (next_door, away) = (Uuid::new_v4(), Uuid::new_v4());
    w.db.add_org(w.a.tenant, &[(next_door, None)]).await;
    w.db.bootstrap_member(
        w.a.tenant,
        ActorId(away),
        next_door,
        "coordinator",
        &[next_door],
    )
    .await;
    for (who, actor, want, code) in [
        ("its tutor", p.tutor, 403, "access.forbidden"),
        ("its pupil", p.child, 403, "access.forbidden"),
        ("another tutor", other.tutor, 404, "record.not_found"),
        (
            "another school's coordinator",
            away,
            404,
            "record.not_found",
        ),
    ] {
        let tok = w.s.auth.issue(w.a.tenant, ActorId(actor), 3600).unwrap();
        let path = format!("/v1/pairs/{}/extend", p.id);
        let b = json!({ "until_on": "2027-02-28" });
        let (st, j) = send(&w.s, "POST", &path, &tok, Some(b)).await;
        assert_eq!((st, &j["code"]), (want, &json!(code)), "{who}: {j}");
        let b = json!({ "ids": [p.id], "until_on": "2027-02-28" });
        let (st, j) = send(&w.s, "POST", "/v1/pairs/extend", &tok, Some(b)).await;
        let r = &j["results"][0];
        assert_eq!(
            (st, &r["outcome"], &r["code"]),
            (200, &json!("refused"), &json!(code)),
            "{who}, in bulk: {j}"
        );
    }
    assert_eq!(w.sessions(&p).await, 4);
    assert_eq!(w.ends_on(&w.a, &p).await, json!("2027-01-31"));

    let (st, j) = w.extend(&w.a, p.id, "2027-01-15", "").await;
    assert_eq!((st, &j["items"]), (200, &json!([])), "{j}");
    assert_eq!(
        w.ends_on(&w.a, &p).await,
        json!("2027-01-31"),
        "an earlier day shortens nothing"
    );
    let until = w
        .ok(&w.a, "GET", &format!("/v1/series/{}", p.series), None)
        .await["until_on"]
        .clone();
    assert_eq!(until, json!("2027-01-31"), "nor the series");
    w.done().await;
}

/// Dates left out for another reason than a taken slot are never dropped in silence: past the series maximum, or refused
/// by another rule, the pair is refused and nothing moves; past the period's end the answer names the last day.
#[tokio::test]
async fn what_is_not_a_clash_is_told() {
    let Some(w) = world().await else { return };
    let untouched = |p: Pair| {
        let w = &w;
        async move {
            assert_eq!(w.sessions(&p).await, 4);
            assert_eq!(w.ends_on(&w.a, &p).await, json!("2027-01-31"));
        }
    };
    // A session of no length: a rule of the session refuses it, not its slot.
    let p = w.pair(&w.a, "active").await;
    w.db.exec(&format!(
        "UPDATE series SET duration_minutes = 0 WHERE id = '{}'",
        p.series
    ))
    .await;
    let (st, j) = w.extend(&w.a, p.id, "2027-02-28", "").await;
    assert_eq!(
        (st, &j["code"]),
        (422, &json!("occurrence.ends_before_start")),
        "a rule of the session does not refuse the extension: {j}"
    );
    untouched(p).await;
    // The session of 1 February exists at a school the caller does not see, on another day: a duplicate, no clash.
    let p = w.pair(&w.a, "active").await;
    let (st, j) = w.extend(&w.a, p.id, "2027-02-01", "").await;
    assert_eq!((st, days(&j["items"]).len()), (200, 1), "{j}");
    let far = Uuid::new_v4();
    w.db.add_org(w.a.tenant, &[(far, None)]).await;
    w.db.exec(&format!(
        "UPDATE occurrences SET site_id = '{far}', starts_at = '2027-02-03T05:00:00Z', ends_at = '2027-02-03T06:00:00Z'
         WHERE series_id = '{}' AND starts_at >= '2027-02-01'",
        p.series
    ))
    .await;
    let (st, j) = w.extend(&w.a, p.id, "2027-02-02", "").await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("record.duplicate")),
        "another refusal is told as a taken slot: {j}"
    );
    assert_eq!(w.ends_on(&w.a, &p).await, json!("2027-02-01"));
    // A series no longer generating is not extended.
    let p = w.pair(&w.a, "active").await;
    w.db.exec(&format!(
        "UPDATE series SET status = 'ended' WHERE id = '{}'",
        p.series
    ))
    .await;
    let (st, j) = w.extend(&w.a, p.id, "2027-02-28", "").await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("series.none_for_pair")),
        "an ended series runs on: {j}"
    );
    untouched(p).await;
    // Past the period's end, and at the calendar's own last day.
    for until in ["2027-12-31", "+262142-12-31"] {
        let p = w.pair(&w.a, "active").await;
        let (st, j) = w.extend(&w.a, p.id, until, "").await;
        assert_eq!(st, 200, "{until}: {j}");
        assert_eq!(days(&j["items"]).last().unwrap(), "2027-06-28");
        assert_eq!(
            j["stopped"],
            json!([{ "series_id": p.series, "ends_on": "2027-06-30" }]),
            "sessions stop before the day asked in silence"
        );
    }
    // The maximum: six sessions fit exactly, a seventh refuses the extension.
    let p = w.pair(&w.a, "active").await;
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value)
         VALUES ('{}', '{}', 'series.max_occurrences', '6')",
        w.a.tenant.0,
        Uuid::now_v7()
    ))
    .await;
    let (st, j) = w.extend(&w.a, p.id, "2027-02-15", "").await;
    assert_eq!(
        (st, &j["code"], &j["params"]["max"]),
        (409, &json!("series.too_long"), &json!(6)),
        "dates past the maximum are dropped in silence: {j}"
    );
    assert_eq!(w.sessions(&p).await, 4);
    assert_eq!(w.ends_on(&w.a, &p).await, json!("2027-01-31"));
    let (st, j) = w.extend(&w.a, p.id, "2027-02-14", "").await;
    assert_eq!((st, &j["stopped"]), (200, &json!([])), "{j}");
    assert_eq!(days(&j["items"]), FEBRUARY[..2]);
    w.done().await;
}

/// Two pairs of one tutor at one hour, extended at once: whoever comes second finds the slots taken and says so.
#[tokio::test]
async fn a_slot_taken_meanwhile_is_reported() {
    let Some(w) = world().await else { return };
    let (p, q) = (w.pair(&w.a, "active").await, w.pair(&w.a, "active").await);
    for t in ["series", "engagements"] {
        w.db.exec(&format!(
            "UPDATE {t} SET provider_id = '{}' WHERE id IN ('{}', '{}')",
            p.tutor, q.id, q.series
        ))
        .await;
    }
    let (one, two) = tokio::join!(
        w.extend(&w.a, p.id, "2027-02-28", ""),
        w.extend(&w.a, q.id, "2027-02-28", "")
    );
    assert_eq!((one.0, two.0), (200, 200), "{} {}", one.1, two.1);
    let mut added = days(&one.1["items"]);
    added.extend(days(&two.1["items"]));
    added.sort();
    let mut blocked = days(&one.1["blocked"]);
    blocked.extend(days(&two.1["blocked"]));
    blocked.sort();
    assert_eq!(
        (added, blocked),
        (
            FEBRUARY.map(String::from).into(),
            FEBRUARY.map(String::from).into()
        )
    );
    w.done().await;
}

/// Several pairs in one request: each is extended on its own and answered in the order sent, and how many one request
/// takes is each agency's setting.
#[tokio::test]
async fn several_pairs_extend_each_on_its_own() {
    let Some(w) = world().await else { return };
    let (p, ended, q) = (
        w.pair(&w.a, "active").await,
        w.pair(&w.a, "ended").await,
        w.pair(&w.a, "paused").await,
    );
    let theirs = w.pair(&w.b, "active").await;
    let send_all = |a: &Agency, ids: Vec<Uuid>| {
        let (s, tok) = (w.s.clone(), a.staff.clone());
        async move {
            let b = json!({ "ids": ids, "until_on": "2027-02-28" });
            send(&s, "POST", "/v1/pairs/extend", &tok, Some(b)).await
        }
    };
    let (st, j) = send_all(&w.a, vec![p.id, ended.id, theirs.id, q.id]).await;
    assert_eq!(st, 200, "{j}");
    let got: Vec<(Uuid, &str, usize, &str)> = j["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                id(&r["id"]),
                r["outcome"].as_str().unwrap(),
                r["items"].as_array().map_or(0, Vec::len),
                r["code"].as_str().unwrap_or(""),
            )
        })
        .collect();
    assert_eq!(
        got[..2],
        [
            (p.id, "ok", 4, ""),
            (ended.id, "refused", 0, "lifecycle.read_only")
        ],
        "{j}"
    );
    assert_eq!((got[2].0, got[2].1, got[2].2), (theirs.id, "refused", 0));
    assert_eq!(got[3], (q.id, "ok", 4, ""), "a refusal keeps no other back");
    assert_eq!(w.sessions(&theirs).await, 4, "another agency's pair");

    // Agency A takes one pair a request, agency B two.
    for (a, max) in [(&w.a, 1), (&w.b, 2)] {
        w.db.exec(&format!(
            "INSERT INTO config_values (tenant_id, id, key, value)
             VALUES ('{}', '{}', 'series.extend_max_pairs', '{max}')",
            a.tenant.0,
            Uuid::now_v7()
        ))
        .await;
    }
    let two = vec![theirs.id, Uuid::now_v7()];
    let (st, j) = send_all(&w.a, two.clone()).await;
    assert_eq!(
        (st, &j["code"], &j["params"]["max"]),
        (422, &json!("bulk.item_count"), &json!(1)),
        "one pair a request in agency A: {j}"
    );
    let (st, j) = send_all(&w.b, two).await;
    assert_eq!(st, 200, "two in agency B: {j}");
    assert_eq!(w.sessions(&theirs).await, 8);
    let (st, _) = send_all(&w.b, vec![]).await;
    assert_eq!(st, 422, "none is no request");
    w.done().await;
}

impl W {
    async fn follow_setting(&self, a: &Agency, mode: &str) {
        self.db
            .exec(&format!(
                "INSERT INTO config_values (tenant_id, id, key, value)
                 VALUES ('{}', '{}', 'series.follow_engagement', '\"{mode}\"')",
                a.tenant.0,
                Uuid::now_v7()
            ))
            .await;
    }

    /// The person record of the pair's tutor, committed for three months from 31 October: to the pair's own end.
    async fn person(&self, a: &Agency, p: &Pair) -> Uuid {
        let who = Uuid::now_v7();
        self.db
            .exec(&format!(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, actor_id,
                   engagement_starts_on, engagement_months)
                 VALUES ('{}', '{who}', '{}', 'Ada', 'Low', 'tutor', 'active', '{}', '2026-10-31', 3)",
                a.tenant.0, a.site, p.tutor
            ))
            .await;
        who
    }

    async fn commit_for(&self, tok: &str, person: Uuid, from: J, months: J, more: J) -> (u16, J) {
        let mut b = json!({ "starts_on": from, "months": months, "agreed_end_on": null });
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        let path = format!("/v1/people/{person}/engagement");
        send(&self.s, "POST", &path, tok, Some(b)).await
    }

    /// The days of the pair's sessions that are not cancelled.
    async fn live(&self, p: &Pair) -> i64 {
        self.db
            .scalar(&format!(
                "SELECT count(*) FROM occurrences WHERE series_id = '{}' AND status <> 'cancelled'",
                p.series
            ))
            .await
    }
}

/// At a school that is not open neither the pair's end nor the tutor's commitment plans a session: the pair is refused,
/// the tutor's dates change and the series stops where it did. An earlier end still calls sessions off.
#[tokio::test]
async fn nothing_runs_on_at_a_school_that_is_not_open() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    w.follow_setting(a, "apply").await;
    let p = w.pair(a, "active").await;
    let who = w.person(a, &p).await;
    let other = w.pair(a, "active").await;
    // A manager may change the pair and plan nothing: told so, and nothing of the school. The first day asked plans
    // no session, the second does.
    let manager = Uuid::new_v4();
    w.db.bootstrap_member(a.tenant, ActorId(manager), a.site, "manager", &[a.site])
        .await;
    let manager = w.s.auth.issue(a.tenant, ActorId(manager), 3600).unwrap();
    let path = format!("/v1/pairs/{}/extend", other.id);
    let b = json!({ "until_on": "2027-02-02" });
    let (st, j) = send(&w.s, "POST", &path, &a.staff, Some(b)).await;
    assert_eq!(st, 200, "{j}");
    let ask = async |until: &str| {
        let b = json!({ "until_on": until });
        let path = format!("/v1/pairs/{}/extend", other.id);
        let one = send(&w.s, "POST", &path, &manager, Some(b)).await;
        let b = json!({ "ids": [other.id], "until_on": until });
        let many = send(&w.s, "POST", "/v1/pairs/extend", &manager, Some(b)).await;
        (one, many)
    };
    let open = (ask("2027-02-03").await, ask("2027-02-28").await);
    assert_eq!(open.0.0.0, 403, "{open:?}");
    let had = w.live(&p).await;
    w.db.exec(&format!(
        "DELETE FROM site_profiles WHERE org_unit_id = '{site}';
         INSERT INTO site_profiles (tenant_id, id, org_unit_id, status) VALUES ('{}', '{}', '{site}', 'closed')",
        a.tenant.0,
        Uuid::now_v7(),
        site = a.site
    ))
    .await;
    assert_eq!(
        ask("2027-02-28").await,
        open.1,
        "A SHUT SCHOOL IS TOLD BY A PAIR"
    );
    assert_eq!(
        ask("2027-02-03").await,
        open.0,
        "A SHUT SCHOOL IS TOLD BY A LAST DAY"
    );
    let path = format!("/v1/pairs/{}/extend", p.id);
    let b = json!({ "until_on": "2027-02-28" });
    let (st, j) = send(&w.s, "POST", &path, &a.staff, Some(b)).await;
    let told = (st, j["code"].as_str());
    assert_eq!(
        told,
        (409, Some("occurrence.site_closed")),
        "A PAIR RUNS ON: {j}"
    );
    let set = |from: &'static str| {
        let more = json!({});
        w.commit_for(&a.staff, who, json!(from), json!(3), more)
    };
    let (st, j) = set("2026-11-28").await;
    assert_eq!(st, 200, "THE TUTOR'S DATES ARE STUCK: {j}");
    assert_eq!(j["items"], json!([]), "A COMMITMENT RUNS ON: {j}");
    assert_eq!(w.live(&p).await, had, "A COMMITMENT RUNS ON");
    let stopped = json!([{ "series_id": p.series, "ends_on": "2027-01-31" }]);
    assert_eq!(j["stopped"], stopped, "the series that stops is told");
    let (st, j) = set("2026-10-15").await;
    assert_eq!(st, 200, "{j}");
    assert!(w.live(&p).await < had, "nothing is called off: {j}");
    w.done().await;
}

/// A tutor's commitment ends earlier, then later: their series stop at the new end, then run on to it, the dates
/// cancelled before planned again. What has started stays as it is.
#[tokio::test]
async fn nothing_runs_on_in_a_mode_its_people_left() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    w.follow_setting(a, "apply").await;
    let p = w.pair(a, "active").await;
    let who = w.person(a, &p).await;
    w.db.exec(&format!(
        "UPDATE individuals SET modes = '[\"remote\"]' WHERE id = '{who}';
         INSERT INTO config_values (tenant_id, id, key, value)
         VALUES ('{}', '{}', 'occurrence.needs_person_mode', '[\"tutorial\"]')",
        a.tenant.0,
        Uuid::now_v7()
    ))
    .await;
    let had = w.live(&p).await;
    let (st, j) = w.extend(a, p.id, "2027-02-28", "").await;
    let told = (st, j["code"].as_str(), j["params"]["field"].as_str());
    let want = (409, Some("occurrence.person_mode"), Some("provider_id"));
    assert_eq!(told, want, "A PAIR RUNS ON IN THE OTHER MODE: {j}");
    let ends = json!("2027-01-31");
    assert_eq!(w.ends_on(a, &p).await, ends, "a refused pair moved");
    let (st, j) = w
        .commit_for(&a.staff, who, json!("2026-11-28"), json!(3), json!({}))
        .await;
    assert_eq!(st, 200, "THE TUTOR'S DATES ARE STUCK: {j}");
    let stopped = json!([{ "series_id": p.series, "ends_on": "2027-01-31" }]);
    assert_eq!(
        (&j["items"], &j["stopped"]),
        (&json!([]), &stopped),
        "A COMMITMENT RUNS ON IN THE OTHER MODE: {j}"
    );
    assert_eq!(w.live(&p).await, had);
    w.done().await;
}

#[tokio::test]
async fn series_follow_the_commitment_both_ways() {
    let Some(w) = world().await else { return };
    w.follow_setting(&w.a, "apply").await;
    let p = w.pair(&w.a, "active").await;
    let who = w.person(&w.a, &p).await;
    let staff = &w.a.staff;
    let at = json!({ "set": "2027-01-12T10:00:00Z" });
    assert_eq!(
        send(&w.s, "POST", "/test/clock", staff, Some(at)).await.0,
        200
    );
    let set = |from: &'static str, months: i64| {
        let w = &w;
        async move {
            let (st, j) = w
                .commit_for(&w.a.staff, who, json!(from), json!(months), json!({}))
                .await;
            assert_eq!((st, &j["applied"]), (200, &json!(true)), "{j}");
            j
        }
    };
    let j = set("2026-10-15", 3).await;
    assert_eq!(j["ends_on"], json!("2027-01-15"));
    assert_eq!(
        days(&j["cancelled"]),
        ["2027-01-18", "2027-01-25"],
        "sessions past the commitment stay planned"
    );
    assert_eq!(w.ends_on(&w.a, &p).await, json!("2027-01-15"));
    // An end already past: the sessions that took place stay.
    let r = w.commit_for(staff, who, json!("2026-10-05"), json!(3), json!({}));
    let (st, j) = r.await;
    assert_eq!(
        (st, &j["cancelled"], w.live(&p).await),
        (200, &json!([]), 2),
        "a session that took place is cancelled: {j}"
    );
    // Later again: from now on, the cancelled dates included.
    let j = set("2026-10-31", 3).await;
    assert_eq!(
        days(&j["items"]),
        ["2027-01-18", "2027-01-25"],
        "a date cut before is not planned again"
    );
    let j = set("2026-11-28", 3).await;
    assert_eq!(days(&j["items"]), FEBRUARY, "the series does not run on");
    assert_eq!(w.ends_on(&w.a, &p).await, json!("2027-02-28"));
    // The same dates again change nothing; no end asks for nothing.
    let j = set("2026-11-28", 3).await;
    assert_eq!((&j["items"], &j["cancelled"]), (&json!([]), &json!([])));
    let (st, j) = w.commit_for(staff, who, J::Null, J::Null, json!({})).await;
    assert_eq!((st, &j["ends_on"]), (200, &J::Null), "{j}");
    assert_eq!(w.live(&p).await, 8);
    w.done().await;
}

/// A series that ends before the commitment for its own reason keeps its end when the commitment runs on.
#[tokio::test]
async fn a_series_with_its_own_end_keeps_it() {
    let Some(w) = world().await else { return };
    w.follow_setting(&w.a, "apply").await;
    let p = w.pair(&w.a, "active").await;
    let who = w.person(&w.a, &p).await;
    w.db.exec(&format!(
        "UPDATE individuals SET engagement_starts_on = '2026-11-15' WHERE id = '{who}'"
    ))
    .await;
    let r = w.commit_for(&w.a.staff, who, json!("2026-11-28"), json!(3), json!({}));
    let (st, j) = r.await;
    assert_eq!(st, 200, "{j}");
    assert_eq!(j["items"], json!([]), "a series with its own end runs on");
    assert_eq!(w.ends_on(&w.a, &p).await, json!("2027-01-31"));
    w.done().await;
}

/// The tutor's commitment moves later: a series whose pair ends before it runs on to the pair's day at most.
#[tokio::test]
async fn a_series_that_follows_its_tutor_stops_at_its_pairs_own_end() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    w.follow_setting(a, "apply").await;
    for (day, sessions) in [("2027-01-25", 4), ("2027-02-10", 6)] {
        let p = w.pair(a, "active").await;
        w.db.exec(&format!(
            "UPDATE engagements SET commitment_ends_on = '{day}' WHERE id = '{}'",
            p.id
        ))
        .await;
        let who = w.person(a, &p).await;
        let was = w.live(&p).await;
        let (st, j) = w
            .commit_for(
                &a.staff,
                who,
                json!("2026-10-31"),
                json!(3),
                json!({ "agreed_end_on": "2027-02-28" }),
            )
            .await;
        assert_eq!(st, 200, "{j}");
        assert_eq!(j["ends_on"], json!("2027-02-28"));
        assert_eq!(w.ends_on(a, &p).await, json!(day), "the pair keeps its day");
        assert_eq!(
            (was, w.live(&p).await),
            (4, sessions),
            "RUN ON PAST THE PAIR'S {day}: {j}"
        );
    }
    w.done().await;
}

/// Each agency's setting: shown first and written once confirmed, or the dates alone. Whoever may not change the
/// person's record changes nothing.
#[tokio::test]
async fn a_change_waits_for_staff_where_the_agency_says_so() {
    let Some(w) = world().await else { return };
    w.follow_setting(&w.b, "off").await;
    let (p, q) = (w.pair(&w.a, "active").await, w.pair(&w.b, "active").await);
    let (who, other) = (w.person(&w.a, &p).await, w.person(&w.b, &q).await);
    let (from, months) = (json!("2026-10-15"), json!(3));
    let started = || async {
        let sql = "SELECT count(*) FROM individuals WHERE engagement_starts_on = '2026-10-31'";
        w.db.scalar(sql).await
    };
    // By default the change is shown, and nothing is written.
    let (st, j) = w
        .commit_for(&w.a.staff, who, from.clone(), months.clone(), json!({}))
        .await;
    assert_eq!((st, &j["applied"]), (200, &json!(false)), "{j}");
    assert_eq!(days(&j["cancelled"]), ["2027-01-18", "2027-01-25"]);
    assert_eq!(
        (w.live(&p).await, started().await),
        (4, 2),
        "a proposal is written"
    );
    for (tok, st) in [
        (
            w.s.auth.issue(w.a.tenant, ActorId(p.tutor), 3600).unwrap(),
            403,
        ),
        (
            w.s.auth.issue(w.a.tenant, ActorId(p.child), 3600).unwrap(),
            404,
        ),
        (w.b.staff.clone(), 404),
    ] {
        let yes = json!({ "confirm": true });
        let r = w
            .commit_for(&tok, who, from.clone(), months.clone(), yes)
            .await;
        assert_eq!(r.0, st, "{}", r.1);
    }
    assert_eq!((w.live(&p).await, started().await), (4, 2));
    let yes = json!({ "confirm": true });
    let (st, j) = w
        .commit_for(&w.a.staff, who, from.clone(), months.clone(), yes)
        .await;
    assert_eq!((st, &j["applied"]), (200, &json!(true)), "{j}");
    assert_eq!((w.live(&p).await, started().await), (2, 1));
    // The other agency's series do not follow.
    let (st, j) = w
        .commit_for(&w.b.staff, other, from, months, json!({}))
        .await;
    assert_eq!((st, &j["applied"]), (200, &json!(true)), "{j}");
    assert_eq!(
        (w.live(&q).await, started().await),
        (4, 0),
        "a series follows where the agency says off"
    );
    w.done().await;
}

/// An end agreed with the person is their end: the months count for nothing while it stands, before and after.
#[tokio::test]
async fn an_agreed_end_wins_over_the_months() {
    let Some(w) = world().await else { return };
    w.follow_setting(&w.a, "apply").await;
    let p = w.pair(&w.a, "active").await;
    let who = w.person(&w.a, &p).await;
    w.db.exec(&format!(
        "UPDATE individuals SET engagement_starts_on = '2026-10-15', engagement_custom_end_on = '2027-01-31'
         WHERE id = '{who}'"
    ))
    .await;
    let set = async |agreed: J| {
        let more = json!({ "agreed_end_on": agreed });
        let r = w.commit_for(&w.a.staff, who, json!("2026-10-15"), json!(3), more);
        let (st, j) = r.await;
        assert_eq!(st, 200, "{j}");
        j
    };
    let j = set(json!("2027-01-31")).await;
    assert_eq!(
        (&j["ends_on"], &j["cancelled"]),
        (&json!("2027-01-31"), &json!([])),
        "sessions inside an agreed commitment are cancelled"
    );
    // Moved, the series that ended with it run on; withdrawn, the months count.
    let j = set(json!("2027-02-28")).await;
    assert_eq!(days(&j["items"]), FEBRUARY, "an agreed end moves no series");
    let j = set(J::Null).await;
    assert_eq!(j["ends_on"], json!("2027-01-15"));
    assert_eq!(w.live(&p).await, 2);
    w.done().await;
}

/// A commitment cut and restored comes back whole each time: a session cancelled by a cut leaves its place in the
/// series' maximum. The same for the earlier part of a series that was split.
#[tokio::test]
async fn a_cut_commitment_can_be_restored() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    w.follow_setting(a, "apply").await;
    let p = w.pair(a, "active").await;
    let who = w.person(a, &p).await;
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value)
         VALUES ('{}', '{}', 'series.max_occurrences', '5')",
        a.tenant.0,
        Uuid::now_v7()
    ))
    .await;
    let set = async |from: &str| {
        w.commit_for(&a.staff, who, json!(from), json!(3), json!({}))
            .await
    };
    for _ in 0..3 {
        assert_eq!(set("2026-10-15").await.0, 200);
        assert_eq!(w.live(&p).await, 2);
        let (st, j) = set("2026-10-31").await;
        assert_eq!(st, 200, "a cut commitment cannot be restored: {j}");
        assert_eq!(w.live(&p).await, 4);
    }
    // The series extended on its own, the same.
    assert_eq!(set("2026-10-15").await.0, 200);
    let path = format!("/v1/series/{}/extend", p.series);
    let b = json!({ "until_on": "2027-01-31" });
    let (st, j) = send(&w.s, "POST", &path, &a.staff, Some(b)).await;
    assert_eq!(
        (st, w.live(&p).await),
        (200, 4),
        "a series cut cannot be extended: {j}"
    );
    assert_eq!(set("2026-10-31").await.0, 200);
    assert_eq!(w.live(&p).await, 4);
    // Its two last sessions become a series of their own, from the first one's day.
    let path = format!("/v1/records/occurrence?f.series_id={}", p.series);
    let all = w.ok(a, "GET", &path, None).await;
    let third = all["items"].as_array().unwrap().iter().find(|o| {
        o["original_start"]
            .as_str()
            .is_some_and(|d| d.starts_with("2027-01-18"))
    });
    let third = third.unwrap()["id"].as_str().unwrap();
    let b = json!({ "scope": "following", "title": "Physics" });
    let path = format!("/v1/occurrences/{third}/edit");
    w.ok(a, "POST", &path, Some(b)).await;
    let (st, j) = set("2026-11-05").await;
    assert_eq!(st, 200, "the earlier part's cancelled sessions count: {j}");
    w.done().await;
}

/// The three dates are sent each time: one left out is refused, never read as "none".
#[tokio::test]
async fn a_date_left_out_is_refused() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    w.follow_setting(a, "apply").await;
    let p = w.pair(a, "active").await;
    let who = w.person(a, &p).await;
    w.db.exec(&format!(
        "UPDATE individuals SET engagement_starts_on = '2026-10-15', engagement_custom_end_on = '2027-01-31'
         WHERE id = '{who}'"
    ))
    .await;
    for left_out in ["agreed_end_on", "months", "starts_on"] {
        let mut b =
            json!({ "starts_on": "2026-10-15", "months": 3, "agreed_end_on": "2027-01-31" });
        b.as_object_mut().unwrap().remove(left_out);
        let path = format!("/v1/people/{who}/engagement");
        let (st, j) = send(&w.s, "POST", &path, &a.staff, Some(b)).await;
        assert_eq!(
            (st, w.live(&p).await),
            (422, 4),
            "{left_out} left out is read as none: {j}"
        );
    }
    w.done().await;
}

/// An ended pair keeps its dates and holds nothing back; a series with no last day of its own stops with the
/// commitment too.
#[tokio::test]
async fn ended_pairs_stay_and_open_series_stop() {
    let Some(w) = world().await else { return };
    w.follow_setting(&w.a, "apply").await;
    let p = w.pair(&w.a, "ended").await;
    let who = w.person(&w.a, &p).await;
    w.db.exec(&format!(
        "UPDATE series SET until_on = NULL WHERE id = '{}'",
        p.series
    ))
    .await;
    let r = w.commit_for(&w.a.staff, who, json!("2026-10-15"), json!(3), json!({}));
    let (st, j) = r.await;
    assert_eq!(st, 200, "an ended pair refuses the whole change: {j}");
    assert_eq!(w.ends_on(&w.a, &p).await, json!("2027-01-31"));
    assert_eq!(
        days(&j["cancelled"]),
        ["2027-01-18", "2027-01-25"],
        "a series with no last day runs past the commitment"
    );
    w.done().await;
}

/// Whoever may not change the person's record learns nothing of their sessions; staff who confirm confirm what they
/// were shown.
#[tokio::test]
async fn a_change_is_refused_before_anything_is_told() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let p = w.pair(a, "active").await;
    let who = w.person(a, &p).await;
    let key = |n: i64| {
        format!(
            "INSERT INTO config_values (tenant_id, id, key, value)
             VALUES ('{}', '{}', 'series.max_occurrences', '{n}')",
            a.tenant.0,
            Uuid::now_v7()
        )
    };
    let shown = w
        .commit_for(&a.staff, who, json!("2026-10-15"), json!(3), json!({}))
        .await;
    assert_eq!(shown.1["cancelled"].as_array().unwrap().len(), 2);
    for (n, st) in [(1, 409), (2, 200)] {
        let more = json!({ "confirm": true, "cancelled": n });
        let r = w.commit_for(&a.staff, who, json!("2026-10-15"), json!(3), more);
        let (got, j) = r.await;
        assert_eq!(got, st, "more is cancelled than was shown: {j}");
        if st == 409 {
            assert_eq!(j["code"], json!("series.cancels_changed"));
            assert_eq!(w.live(&p).await, 4);
        }
    }
    w.db.exec(&key(1)).await;
    let tutor = w.s.auth.issue(a.tenant, ActorId(p.tutor), 3600).unwrap();
    let (st, j) = w
        .commit_for(&tutor, who, json!("2026-10-31"), json!(3), json!({}))
        .await;
    assert_eq!(
        st, 403,
        "someone who may not change the record hears of its sessions: {j}"
    );
    w.done().await;
}

/// G-PCW-4: the session list filters on the pair (`engagement_id`): the pair's four sessions, never the tutor's other
/// session, and another agency filtering on that pair finds nothing.
#[tokio::test]
async fn sessions_are_listed_by_their_pair() {
    let Some(w) = world().await else { return };
    let p = w.pair(&w.a, "active").await;
    let other = w.busy(&w.a, p.tutor, "2027-02-08").await;
    let path = format!("/v1/records/occurrence?f.engagement_id={}&limit=50", p.id);
    let (st, j) = send(&w.s, "GET", &path, &w.a.staff, None).await;
    assert_eq!(
        st, 200,
        "PAIR FILTER: a session list does not filter on its pair: {j}"
    );
    let ids: Vec<Uuid> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| id(&r["id"]))
        .collect();
    assert_eq!(
        ids.len(),
        4,
        "PAIR FILTER: the pair's sessions are not listed by the pair: {j}"
    );
    assert!(!ids.contains(&other), "{j}");
    let (st, j) = send(&w.s, "GET", &path, &w.b.staff, None).await;
    assert_eq!(st, 200, "{j}");
    assert_eq!(j["items"].as_array().unwrap().len(), 0, "{j}");
}

/// Where the agency says so, a tutor's sessions are planned within their commitment dates only, both days included:
/// one session, a series, an extension and a move to another day. A session already outside may be edited on its day.
#[tokio::test]
async fn sessions_are_planned_within_the_commitment() {
    let Some(w) = world().await else { return };
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value)
         VALUES ('{}', '{}', 'occurrence.within_commitment', 'false')",
        w.b.tenant.0,
        Uuid::now_v7()
    ))
    .await;
    let one = |a: &Agency, p: &Pair, day: &str| {
        let (s, tok) = (w.s.clone(), a.staff.clone());
        let b = json!({
            "site_id": a.site, "provider_id": p.tutor, "beneficiary_id": p.child, "title": "One",
            "starts_at": format!("{day}T09:00:00Z"), "ends_at": format!("{day}T10:00:00Z"),
            "delivery_mode": "in_person",
        });
        async move { send(&s, "POST", "/v1/occurrences", &tok, Some(b)).await }
    };
    let outside = |r: &(u16, J), day: &str, what: &str| {
        assert_eq!(
            (r.0, &r.1["code"], &r.1["params"]["day"]),
            (409, &json!("occurrence.outside_commitment"), &json!(day)),
            "{what} is planned outside the commitment: {}",
            r.1
        );
    };
    let a = &w.a;
    let p = w.pair(a, "active").await;
    let who = w.person(a, &p).await;
    let post = |path: String, b: J| {
        let (s, tok) = (w.s.clone(), a.staff.clone());
        async move { send(&s, "POST", &path, &tok, Some(b)).await }
    };

    // The commitment ends on 31 January, that day included.
    outside(&one(a, &p, "2027-02-01").await, "2027-02-01", "a session");
    let (st, j) = one(a, &p, "2027-01-31").await;
    assert_eq!(st, 201, "the last day is in the commitment: {j}");
    let series = json!({
        "site_id": a.site, "provider_id": p.tutor, "beneficiary_id": p.child, "period_id": a.period,
        "title": "French", "starts_at": "2027-01-06T16:00:00Z", "time_zone": "Europe/Paris",
        "rrule": "FREQ=WEEKLY;BYDAY=WE", "duration_minutes": 60, "until_on": "2027-02-28", "roster": [],
    });
    let r = post("/v1/series".into(), series).await;
    outside(&r, "2027-02-03", "a series");
    let r = w.extend(a, p.id, "2027-02-28", "").await;
    outside(&r, FEBRUARY[0], "an extension of the pair");
    assert_eq!(w.ends_on(a, &p).await, json!("2027-01-31"));
    let r = post(
        format!("/v1/series/{}/extend", p.series),
        json!({ "until_on": "2027-02-28" }),
    )
    .await;
    outside(&r, FEBRUARY[0], "an extension of the series");
    assert_eq!(w.sessions(&p).await, 4, "a refusal keeps no session");
    let last = id(
        &w.ok(a, "GET", "/v1/occurrences?limit=200", None).await["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["starts_at"].as_str().unwrap().starts_with("2027-01-25"))
            .unwrap()["id"],
    );
    let edit = |b: J| post(format!("/v1/occurrences/{last}/edit"), b);
    let r = edit(json!({ "scope": "this", "date": "2027-02-03" })).await;
    outside(&r, "2027-02-03", "a moved session");
    // A joint session moves by the move command.
    let kind = async |k: &str| {
        w.db.exec(&format!(
            "UPDATE occurrences SET kind = {k} WHERE id = '{last}'"
        ))
        .await;
    };
    kind("'joint'").await;
    let r = edit(json!({ "scope": "this", "date": "2027-02-03",
        "move_inputs": { "reason": "schedule_change" } }))
    .await;
    outside(&r, "2027-02-03", "a moved joint session");
    kind("'tutorial'").await;

    // It starts on 20 January and now ends on 20 February; the session of the 18th is there already.
    w.db.exec(&format!(
        "UPDATE individuals SET engagement_starts_on = '2027-01-20', engagement_months = 1 WHERE id = '{who}'"
    ))
    .await;
    outside(
        &one(a, &p, "2027-01-19").await,
        "2027-01-19",
        "an early session",
    );
    let (st, j) = one(a, &p, "2027-01-20").await;
    assert_eq!(st, 201, "the first day is in the commitment: {j}");
    let (st, j) = edit(json!({ "scope": "all", "local_time": "18:30:00" })).await;
    assert_eq!(
        st, 200,
        "a session keeps its day outside the commitment: {j}"
    );

    // An end agreed with the person is their end, whatever the months say.
    w.db.exec(&format!(
        "UPDATE individuals SET engagement_custom_end_on = '2027-01-26' WHERE id = '{who}'"
    ))
    .await;
    let r = one(a, &p, "2027-01-27").await;
    outside(&r, "2027-01-27", "a session past an agreed end");

    // The other agency binds nothing.
    let q = w.pair(&w.b, "active").await;
    w.person(&w.b, &q).await;
    let (st, j) = one(&w.b, &q, "2027-02-01").await;
    assert_eq!(st, 201, "an agency that switched it off: {j}");
    w.done().await;
}

/// A tutor who is also a parent has a second record, without dates: it does not free them of the commitment the first
/// one has. Someone with no dates anywhere is not bound.
#[tokio::test]
async fn a_second_record_without_dates_does_not_lift_the_commitment() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let p = w.pair(a, "active").await;
    let one = async |day: &str| {
        let b = json!({
            "site_id": a.site, "provider_id": p.tutor, "beneficiary_id": p.child, "title": "One",
            "starts_at": format!("{day}T09:00:00Z"), "ends_at": format!("{day}T10:00:00Z"),
            "delivery_mode": "in_person",
        });
        send(&w.s, "POST", "/v1/occurrences", &a.staff, Some(b)).await
    };
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, actor_id)
         VALUES ('{}', '{}', '{}', 'Ada', 'Low', 'guardian', 'active', '{}')",
        a.tenant.0,
        Uuid::now_v7(),
        a.site,
        p.tutor
    ))
    .await;
    let (st, j) = one("2027-02-02").await;
    assert_eq!(st, 201, "nobody declared dates: {j}");
    // The commitment ends on 31 January.
    w.person(a, &p).await;
    let (st, j) = one("2027-02-01").await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("occurrence.outside_commitment")),
        "A RECORD WITHOUT DATES LIFTS THE COMMITMENT: {j}"
    );
    w.done().await;
}

/// The setting may differ from one school to the next: a school hidden from the caller still answers as one that does
/// not exist, on a day outside the commitment as on one inside it, for a session and for a series.
#[tokio::test]
async fn the_commitment_does_not_tell_a_hidden_school_from_an_unknown_one() {
    let Some(w) = world().await else { return };
    let a = &w.a;
    let p = w.pair(a, "active").await;
    w.person(a, &p).await;
    // Added after the coordinator was given their schools: not one of theirs.
    let (hidden, unknown) = (Uuid::new_v4(), Uuid::new_v4());
    w.db.add_org(a.tenant, &[(hidden, None)]).await;
    w.db.exec(&format!(
        "INSERT INTO org_unit_config_values (tenant_id, id, org_unit_id, key, value)
         VALUES ('{}', '{}', '{hidden}', 'occurrence.within_commitment', 'false')",
        a.tenant.0,
        Uuid::now_v7()
    ))
    .await;
    // The commitment ends on 31 January.
    for day in ["2027-01-13", "2027-02-10"] {
        let ask = async |site: Uuid| {
            let one = json!({
                "site_id": site, "provider_id": p.tutor, "beneficiary_id": p.child, "title": "One",
                "starts_at": format!("{day}T09:00:00Z"), "ends_at": format!("{day}T10:00:00Z"),
                "delivery_mode": "in_person",
            });
            let series = json!({
                "site_id": site, "provider_id": p.tutor, "beneficiary_id": p.child, "period_id": a.period,
                "title": "French", "starts_at": format!("{day}T16:00:00Z"), "time_zone": "Europe/Paris",
                "rrule": "FREQ=WEEKLY", "duration_minutes": 60, "until_on": day, "roster": [],
            });
            (
                send(&w.s, "POST", "/v1/occurrences", &a.staff, Some(one)).await,
                send(&w.s, "POST", "/v1/series", &a.staff, Some(series)).await,
            )
        };
        let (h, u) = (ask(hidden).await, ask(unknown).await);
        assert!(h.0.0 >= 400 && h.1.0 >= 400, "planned at a hidden school");
        assert_eq!(h.0, u.0, "a session tells of a hidden school on {day}");
        assert_eq!(h.1, u.1, "a series tells of a hidden school on {day}");
    }
    w.done().await;
}

/// A session of a pair stays within the pair's own last day, whoever's dates bind the tutor: a session, a series and a
/// series run on alone are refused past it, and extending the pair moves the day itself.
#[tokio::test]
async fn a_session_of_a_pair_stays_within_the_pairs_last_day() {
    let Some(w) = world().await else { return };
    let off = |t: &Agency| {
        format!(
            "INSERT INTO config_values (tenant_id, id, key, value)
             VALUES ('{}', '{}', 'occurrence.within_commitment', 'false')",
            t.tenant.0,
            Uuid::now_v7()
        )
    };
    w.db.exec(&off(&w.b)).await;
    let one = |a: &Agency, p: &Pair, pair: Option<Uuid>, day: &str| {
        let (s, tok) = (w.s.clone(), a.staff.clone());
        let b = json!({
            "site_id": a.site, "provider_id": p.tutor, "beneficiary_id": p.child, "title": "One",
            "engagement_id": pair, "delivery_mode": "in_person",
            "starts_at": format!("{day}T09:00:00Z"), "ends_at": format!("{day}T10:00:00Z"),
        });
        async move { send(&s, "POST", "/v1/occurrences", &tok, Some(b)).await }
    };
    let outside = |r: &(u16, J), day: &str, what: &str| {
        assert_eq!(
            (r.0, &r.1["code"], &r.1["params"]["day"]),
            (409, &json!("occurrence.outside_commitment"), &json!(day)),
            "{what} IS PLANNED PAST THE PAIR: {}",
            r.1
        );
    };
    let a = &w.a;
    // Both end on 31 January; nobody declared dates for the tutors.
    let (p, open) = (w.pair(a, "active").await, w.pair(a, "active").await);
    w.db.exec(&format!(
        "UPDATE engagements SET commitment_ends_on = NULL WHERE id = '{}'",
        open.id
    ))
    .await;
    outside(
        &one(a, &p, Some(p.id), "2027-02-02").await,
        "2027-02-02",
        "A SESSION",
    );
    let (st, j) = one(a, &p, Some(p.id), "2027-01-31").await;
    assert_eq!(st, 201, "THE LAST DAY IS THE PAIR'S: {j}");
    let (st, j) = one(a, &p, None, "2027-02-02").await;
    assert_eq!(st, 201, "a session of no pair is bound by none: {j}");
    let (st, j) = one(a, &open, Some(open.id), "2027-02-02").await;
    assert_eq!(st, 201, "a pair without a last day binds nothing: {j}");
    let run_on = json!({ "until_on": "2027-02-28" });
    let path = format!("/v1/series/{}/extend", p.series);
    let r = send(&w.s, "POST", &path, &a.staff, Some(run_on)).await;
    outside(&r, FEBRUARY[0], "A SERIES ALONE");
    // The pair extended takes its sessions with it, and its new last day binds in turn.
    let (st, j) = w.extend(a, p.id, "2027-02-28", "").await;
    assert_eq!(st, 200, "THE PAIR'S OWN EXTENSION IS REFUSED: {j}");
    assert_eq!(w.ends_on(a, &p).await, json!("2027-02-28"));
    let r = one(a, &p, Some(p.id), "2027-03-01").await;
    outside(&r, "2027-03-01", "A SESSION AFTER THE EXTENSION");
    // The agency that switched it off plans on.
    let q = w.pair(&w.b, "active").await;
    let (st, j) = one(&w.b, &q, Some(q.id), "2027-02-02").await;
    assert_eq!(st, 201, "an agency that switched it off: {j}");
    w.done().await;
}

impl W {
    /// Plans a run in `a`: one line a pair, all on 5 January 2027 at 17:00 in Paris, for an hour.
    async fn plan(&self, a: &Agency, pairs: &[Uuid], more: J, query: &str) -> (u16, J) {
        let line = |p: &Uuid| json!({ "id": p, "starts_at": "2027-01-05T16:00:00Z" });
        let mut b =
            json!({ "lines": pairs.iter().map(line).collect::<Vec<_>>(), "duration_minutes": 60 });
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        let path = format!("/v1/pairs/plan{query}");
        send(&self.s, "POST", &path, &a.staff, Some(b)).await
    }

    /// The sessions of `p` that belong to no series.
    async fn alone(&self, p: &Pair) -> i64 {
        self.db
            .scalar(&format!(
                "SELECT count(*) FROM occurrences WHERE engagement_id = '{}' AND series_id IS NULL",
                p.id
            ))
            .await
    }
}

/// (pair, outcome, sessions, code) a line.
fn lines(j: &J) -> Vec<(Uuid, &str, usize, &str)> {
    let all = j["results"].as_array().unwrap_or_else(|| panic!("{j}"));
    all.iter()
        .map(|r| {
            (
                id(&r["id"]),
                r["outcome"].as_str().unwrap(),
                r["items"].as_array().map_or(0, Vec::len),
                r["code"].as_str().unwrap_or(""),
            )
        })
        .collect()
}

/// k-session-bulk-plan: a run with two clashes plans the others and names the two, each with the session it clashes with;
/// its preview says the same and plans nothing.
#[tokio::test]
async fn a_run_with_two_clashes_plans_the_others_and_names_the_two() {
    let Some(w) = world().await else { return };
    let mut p = vec![];
    for _ in 0..4 {
        p.push(w.pair(&w.a, "active").await);
    }
    let (first, second) = (
        w.busy(&w.a, p[1].tutor, "2027-01-05").await,
        w.busy(&w.a, p[2].tutor, "2027-01-05").await,
    );
    let ids: Vec<Uuid> = p.iter().map(|p| p.id).collect();
    for (query, planned) in [("?dry_run=true", 0), ("", 1)] {
        let (st, j) = w.plan(&w.a, &ids, json!({}), query).await;
        assert_eq!(
            st, 200,
            "BULK PLAN: A CLASH KEEPS THE OTHERS BACK {query}: {j}"
        );
        let got: Vec<_> = lines(&j).iter().map(|l| (l.0, l.1, l.2)).collect();
        assert_eq!(
            got,
            [
                (ids[0], "ok", 1),
                (ids[1], "refused", 0),
                (ids[2], "refused", 0),
                (ids[3], "ok", 1)
            ],
            "BULK PLAN: A CLASH KEEPS THE OTHERS BACK {query}: {j}"
        );
        for (i, with) in [(1, first), (2, second)] {
            let e = &j["results"][i]["errors"][0];
            assert_eq!(id(&e["params"]["conflicts"][0]["id"]), with, "{j}");
        }
        for (i, p) in p.iter().enumerate() {
            let want = if i == 0 || i == 3 { planned } else { 0 };
            assert_eq!(w.alone(p).await, want, "pair {i} {query}");
        }
        // The people, the title and the mode are the pair's.
        let o = &j["results"][0]["items"][0];
        assert_eq!(
            (id(&o["provider_id"]), id(&o["beneficiary_id"]), &o["title"]),
            (p[0].tutor, p[0].child, &json!("Pair")),
            "{j}"
        );
        assert_eq!(o["ends_at"], json!("2027-01-05T17:00:00Z"), "{j}");
    }
    // The same run again plans nothing twice.
    let (_, j) = w.plan(&w.a, &ids, json!({}), "").await;
    assert!(lines(&j).iter().all(|l| l.1 == "refused"), "{j}");
    assert_eq!(w.alone(&p[0]).await, 1);
    w.done().await;
}

/// A run that repeats gives each pair its own series; half of what a repeat takes is refused, never read as one session.
#[tokio::test]
async fn a_run_that_repeats_plans_a_series_a_pair() {
    let Some(w) = world().await else { return };
    let (p, taken) = (w.pair(&w.a, "active").await, w.pair(&w.a, "active").await);
    w.busy(&w.a, taken.tutor, "2027-01-19").await;
    let weekly = json!({ "repeat": "weekly", "period_id": w.a.period, "until_on": "2027-01-31" });
    let all = format!(
        "SELECT count(*) FROM series WHERE engagement_id = '{}'",
        p.id
    );
    let had = w.db.scalar(&all).await;
    let (st, j) = w.plan(&w.a, &[p.id], weekly.clone(), "?dry_run=true").await;
    assert_eq!((st, days(&j["results"][0]["items"]).len()), (200, 4), "{j}");
    let now = w.db.scalar(&all).await;
    assert_eq!(now, had, "BULK PLAN: A PREVIEW PLANNED SERIES");
    let (st, j) = w.plan(&w.a, &[p.id, taken.id], weekly.clone(), "").await;
    assert_eq!(st, 200, "{j}");
    let r = &j["results"];
    assert_eq!(
        days(&r[0]["items"]),
        ["2027-01-05", "2027-01-12", "2027-01-19", "2027-01-26"],
        "{j}"
    );
    let own = format!(
        "SELECT count(*) FROM series WHERE id = '{}' AND engagement_id = '{}'",
        id(&r[0]["series_id"]),
        p.id
    );
    assert_eq!(w.db.scalar(&own).await, 1, "the series is the pair's");
    // One date taken refuses that pair's series whole.
    assert_eq!(r[1]["outcome"], json!("refused"), "{j}");
    assert_eq!(r[1]["errors"].as_array().unwrap().len(), 1, "{j}");
    let left = format!(
        "SELECT count(*) FROM series WHERE engagement_id = '{}'",
        taken.id
    );
    assert_eq!(w.db.scalar(&left).await, 1);

    for left_out in ["repeat", "period_id"] {
        let mut b = weekly.clone();
        b.as_object_mut().unwrap().remove(left_out);
        let (st, j) = w.plan(&w.a, &[p.id], b, "").await;
        assert_eq!(
            (st, &j["params"]["field"]),
            (422, &json!(left_out)),
            "BULK PLAN: HALF A REPEAT WAS PLANNED: {j}"
        );
    }
    let (st, j) = w
        .plan(&w.a, &[p.id], json!({ "until_on": "2027-01-31" }), "")
        .await;
    assert_eq!((st, &j["params"]["field"]), (422, &json!("repeat")), "{j}");
    assert_eq!(w.alone(&p).await, 0);
    w.done().await;
}

/// Each line is held to the caller's own rights and to its pair; a run holds what the agency allows.
#[tokio::test]
async fn a_run_is_held_to_the_callers_rights_and_the_agencys_size() {
    let Some(w) = world().await else { return };
    let (p, ended) = (w.pair(&w.a, "active").await, w.pair(&w.a, "ended").await);
    let theirs = w.pair(&w.b, "active").await;
    let (st, j) = w
        .plan(&w.a, &[theirs.id, ended.id, p.id], json!({}), "")
        .await;
    assert_eq!(st, 200, "{j}");
    assert_eq!(
        lines(&j),
        [
            (theirs.id, "refused", 0, "record.not_found"),
            (ended.id, "refused", 0, "engagement.not_active"),
            (p.id, "ok", 1, "")
        ],
        "BULK PLAN: AN ENDED OR FOREIGN PAIR: {j}"
    );
    assert_eq!((w.alone(&theirs).await, w.alone(&ended).await), (0, 0));

    // Its tutor sees the pair and may not plan it.
    let tutor = w.s.auth.issue(w.a.tenant, ActorId(p.tutor), 3600).unwrap();
    let line = json!({ "id": p.id, "starts_at": "2027-01-06T16:00:00Z" });
    let b = json!({ "lines": [line], "duration_minutes": 60 });
    let (st, j) = send(&w.s, "POST", "/v1/pairs/plan", &tutor, Some(b)).await;
    assert_eq!(st, 200, "{j}");
    assert_eq!(lines(&j), [(p.id, "refused", 0, "access.forbidden")], "{j}");
    assert_eq!(w.alone(&p).await, 1);

    // Past the pair's last day, and a time no calendar holds: refused by line, the others planned.
    let at = |t: &str| json!({ "id": p.id, "starts_at": t });
    let odd = [
        at("2027-02-02T16:00:00Z"),
        at("+262142-12-31T23:30:00Z"),
        at("2027-01-07T16:00:00Z"),
    ];
    let b = json!({ "lines": odd, "duration_minutes": 60 });
    let (st, j) = send(&w.s, "POST", "/v1/pairs/plan", &w.a.staff, Some(b)).await;
    assert_eq!(st, 200, "{j}");
    assert_eq!(
        lines(&j),
        [
            (p.id, "refused", 0, "occurrence.outside_commitment"),
            (p.id, "refused", 0, "occurrence.ends_before_start"),
            (p.id, "ok", 1, "")
        ],
        "BULK PLAN: A DAY THE PAIR DOES NOT HOLD: {j}"
    );

    // Agency A takes one line a run, agency B two.
    for (a, max) in [(&w.a, 1), (&w.b, 2)] {
        w.db.exec(&format!(
            "INSERT INTO config_values (tenant_id, id, key, value)
             VALUES ('{}', '{}', 'occurrence.plan_max_pairs', '{max}')",
            a.tenant.0,
            Uuid::now_v7()
        ))
        .await;
    }
    let two = [Uuid::now_v7(), theirs.id];
    let (st, j) = w.plan(&w.a, &two, json!({}), "").await;
    assert_eq!(
        (st, &j["code"], &j["params"]["max"]),
        (422, &json!("bulk.item_count"), &json!(1)),
        "BULK PLAN: A RUN PAST THE AGENCY'S SIZE: {j}"
    );
    let (st, j) = w.plan(&w.b, &two, json!({}), "").await;
    assert_eq!((st, w.alone(&theirs).await), (200, 1), "{j}");
    let (st, _) = w.plan(&w.b, &[], json!({}), "").await;
    assert_eq!(st, 422, "none is no run");
    w.done().await;
}
