//! Guests of an event (k-event-guests): a pupil without an account is saved by name and contact where the agency says so,
//! read by the staff of the event's site only, and erased once the agency's time after the event is over. Real database,
//! real HTTP router, controlled clock.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, Records, TenantId, Uuid, Value};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// An agency with two schools, a coordinator for each, a manager and an event at the first school.
struct Agency {
    tenant: TenantId,
    staff: String,
    other_site: String,
    manager: String,
    /// A coordinator of the whole agency, who sets the test up.
    office: String,
    site: Uuid,
    far: Uuid,
    tutor: String,
    event: String,
}

struct W {
    db: TestDb,
    s: Shared,
}

async fn world() -> Option<W> {
    world_with(&[]).await
}

/// The same on a platform with its own values.
async fn world_with(own: &[(&str, J)]) -> Option<W> {
    let m = manifest::tutoring();
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s: Shared = Arc::new(AppState {
        kernel: Arc::new(
            server::edge::widest_rates(m)
                .into_iter()
                .map(|(key, v)| (key.to_string(), v))
                .chain(own.iter().map(|(k, v)| (k.to_string(), v.clone())))
                .fold(db.kernel_on(clock.clone(), m), |k, (key, v)| {
                    k.with_platform_setting(&key, v).unwrap()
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
    Some(W { db, s })
}

const ENDS: &str = "2027-02-01T12:00:00Z";

impl W {
    /// An agency whose guests are kept `keep_days` days, with its event on 1 February.
    async fn agency(&self, keep_days: i64) -> Agency {
        let tenant = TenantId(Uuid::new_v4());
        self.db.add_tenant(tenant, true).await;
        let ids: [Uuid; 7] = std::array::from_fn(|_| Uuid::new_v4());
        let [net, site, far, staff, other, manager, office] = ids;
        let units = [(net, None), (site, Some(net)), (far, Some(net))];
        self.db.add_org(tenant, &units).await;
        let members = [
            (staff, site, "coordinator"),
            (other, far, "coordinator"),
            (manager, net, "manager"),
            (office, net, "manager"),
            (office, net, "coordinator"),
            (office, net, "test_admin"),
        ];
        for (who, at, role) in members {
            self.db
                .bootstrap_member(tenant, ActorId(who), at, role, &[at])
                .await;
        }
        let tok = |who: Uuid| self.s.auth.issue(tenant, ActorId(who), 3600).unwrap();
        let mut a = Agency {
            tenant,
            staff: tok(staff),
            other_site: tok(other),
            manager: tok(manager),
            office: tok(office),
            site,
            far,
            tutor: String::new(),
            event: String::new(),
        };
        self.clock(&a, "2027-01-02T10:00:00Z").await;
        self.set(&a, "event_guest.enabled", json!(true)).await;
        self.set(&a, "event_guest.keep_days", json!(keep_days))
            .await;
        let at = json!({ "site": site });
        let t = self
            .ok(
                &a.office,
                "POST",
                "/test/scenarios/provider_ready",
                at.clone(),
            )
            .await;
        let f = self
            .ok(&a.office, "POST", "/test/scenarios/family_with_child", at)
            .await;
        a.tutor = tok(Uuid::parse_str(t["tutor"].as_str().unwrap()).unwrap());
        let event = json!({ "site_id": site, "title": "Science day", "kind": "field_event",
            "provider_id": t["tutor"], "beneficiary_id": f["child"], "organisers": [t["tutor"]],
            "starts_at": "2027-02-01T09:00:00Z", "ends_at": ENDS });
        let e = self.ok(&a.office, "POST", "/v1/occurrences", event).await;
        a.event = e["id"].as_str().unwrap().to_string();
        a
    }

    async fn send(&self, tok: &str, method: &str, path: &str, body: J) -> (u16, J) {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .header("content-type", "application/json")
            .body(if body.is_null() {
                Body::empty()
            } else {
                Body::from(body.to_string())
            })
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn ok(&self, tok: &str, method: &str, path: &str, body: J) -> J {
        let (st, j) = self.send(tok, method, path, body).await;
        assert!((200..300).contains(&st), "{method} {path}: {st} {j}");
        j
    }

    /// The agency's clock is set and what fell due by then is run (a schedule plans its jobs in one round).
    async fn clock(&self, a: &Agency, at: &str) {
        self.ok(&a.office, "POST", "/test/clock", json!({ "set": at }))
            .await;
        for _ in 0..3 {
            self.ok(&a.office, "POST", "/test/timers/run", J::Null)
                .await;
        }
    }

    /// The night before `day` (year, month, day) goes by: a schedule's firing is planned from the clock, so a jump over
    /// it would run nothing.
    async fn night(&self, a: &Agency, day: &str) {
        let morning: kernel_api::DateTime<kernel_api::Utc> =
            format!("{day}T11:00:00Z").parse().unwrap();
        let before = morning - std::time::Duration::from_secs(24 * 3600);
        self.clock(a, &before.to_rfc3339()).await;
        self.clock(a, &morning.to_rfc3339()).await;
    }

    async fn set(&self, a: &Agency, key: &str, value: J) {
        self.db
            .exec(&format!(
                "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', '{key}', '{value}')
                 ON CONFLICT (tenant_id, key) DO UPDATE SET value = EXCLUDED.value",
                a.tenant.0,
                Uuid::now_v7()
            ))
            .await;
    }

    async fn add(&self, a: &Agency, tok: &str, body: J) -> (u16, J) {
        let path = format!("/v1/occurrences/{}/guests", a.event);
        self.send(tok, "POST", &path, body).await
    }

    async fn guests(&self, a: &Agency, tok: &str) -> Vec<J> {
        let path = format!("/v1/records/event_guest?f.occurrence_id={}", a.event);
        let j = self.ok(tok, "GET", &path, J::Null).await;
        j["items"].as_array().unwrap().clone()
    }

    async fn named(&self, a: &Agency) -> usize {
        let all = self.guests(a, &a.manager).await;
        all.iter().filter(|g| !g["last_name"].is_null()).count()
    }
}

/// The rows that still hold a name, whatever the agency's modules are.
async fn named_rows(w: &W, a: &Agency) -> i64 {
    let of = a.tenant.0;
    w.db.scalar(&format!(
        "SELECT count(*) FROM event_guests WHERE tenant_id = '{of}' AND last_name IS NOT NULL"
    ))
    .await
}

fn ctx(w: &W, tok: &str) -> kernel_api::RequestCtx {
    let bearer = format!("Bearer {tok}");
    w.s.auth.verify_dev(Some(&bearer), None).unwrap()
}

fn move_to(day: &str) -> J {
    json!({ "inputs": { "starts_at": format!("{day}T09:00:00Z"), "ends_at": format!("{day}T12:00:00Z"),
        "reason": "other", "detail": "room taken" } })
}

fn guest() -> J {
    json!({ "first_name": "Nour", "last_name": "Quillfeather", "phone": "0100000042" })
}

#[tokio::test]
async fn a_guest_is_read_by_the_sites_staff_only() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.agency(30).await, w.agency(30).await);
    let (st, j) = w.add(&a, &a.staff, guest()).await;
    assert_eq!(st, 201, "{j}");
    assert!(!j.to_string().contains("Quillfeather"), "the answer: {j}");
    let path = format!("/v1/records/event_guest/{}", j["id"].as_str().unwrap());
    for (who, tok) in [("the site's staff", &a.staff), ("a manager", &a.manager)] {
        let g = w.ok(tok, "GET", &path, J::Null).await;
        assert!(g.to_string().contains("Quillfeather"), "{who} reads: {g}");
        assert_eq!(w.guests(&a, tok).await.len(), 1, "{who} lists");
    }
    for (who, tok) in [
        ("another site's staff", &a.other_site),
        ("the event's tutor", &a.tutor),
        ("another agency", &b.manager),
    ] {
        let (st, j) = w.send(tok, "GET", &path, J::Null).await;
        assert_eq!(st, 404, "a guest read by {who}: {j}");
        let (st, j) = w
            .send(tok, "POST", &format!("{path}/erase_guest"), json!({}))
            .await;
        assert_eq!(st, 404, "a guest erased by {who}: {j}");
        let list = format!("/v1/records/event_guest?f.occurrence_id={}", a.event);
        let (_, j) = w.send(tok, "GET", &list, J::Null).await;
        let none = j["items"].as_array().is_none_or(Vec::is_empty);
        assert!(none, "guests listed by {who}: {j}");
        let (st, j) = w.add(&a, tok, guest()).await;
        assert!([403, 404].contains(&st), "a guest added by {who}: {st} {j}");
    }
    assert_eq!(w.guests(&a, &a.manager).await.len(), 1);
    // Neither made nor changed but through the event.
    let (st, j) = w
        .send(
            &a.manager,
            "PATCH",
            &path,
            json!({ "version": 1, "ends_at": "2030-01-01T00:00:00Z" }),
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (422, &json!("record.module_only")),
        "a guest put off by hand: {j}"
    );
    let fields = json!({ "occurrence_id": a.event, "site_id": a.site, "first_name": "Ada", "last_name": "Brook",
        "ends_at": ENDS, "keep_days": 365, "place_no": 2 });
    let path_all = "/v1/records/event_guest";
    let (st, j) = w.send(&a.manager, "POST", path_all, fields).await;
    assert_eq!(
        (st, &j["code"]),
        (422, &json!("record.module_only")),
        "A GUEST MADE PAST THE AGENCY'S SETTINGS: {j}"
    );
    // The history of a guest holds no name. A manager erases as staff do.
    w.ok(
        &a.manager,
        "POST",
        &format!("{path}/erase_guest"),
        json!({}),
    )
    .await;
    assert_eq!(w.named(&a).await, 0, "erased by staff before its time");
    let kept = w
        .db
        .scalar(&format!(
            "SELECT count(*) FROM trail t WHERE t.tenant_id = '{}' AND t::text LIKE '%Quillfeather%'",
            a.tenant.0
        ))
        .await;
    assert_eq!(kept, 0, "the history names a guest");
}

/// An event says how many came without an account, to whoever may read them, and still once they are erased.
#[tokio::test]
async fn an_event_counts_its_guests_for_its_staff_only() {
    let Some(w) = world().await else { return };
    let a = w.agency(3).await;
    for _ in 0..2 {
        assert_eq!(w.add(&a, &a.staff, guest()).await.0, 201);
    }
    let count = async |tok: &str| {
        let j = w
            .ok(tok, "GET", "/v1/records/occurrence?limit=50", J::Null)
            .await;
        let all = j["items"].as_array().unwrap().clone();
        let e = all.into_iter().find(|o| o["id"] == json!(a.event));
        e.unwrap_or_else(|| panic!("the event is not listed: {j}"))["guest_count"].clone()
    };
    assert_eq!(count(&a.staff).await, json!(2), "THE STAFF'S COUNT");
    assert_eq!(count(&a.tutor).await, json!(0), "THE TUTOR'S COUNT");
    w.night(&a, "2027-02-08").await;
    assert_eq!(w.named(&a).await, 0, "control: both are erased");
    assert_eq!(count(&a.staff).await, json!(2), "ERASED GUESTS CAME TOO");
}

#[tokio::test]
async fn each_agency_asks_what_it_wants_and_only_that() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.agency(30).await, w.agency(30).await);
    w.set(
        &b,
        "event_guest.contacts",
        json!(["email", "guardian_name"]),
    )
    .await;
    let refused = |a: &Agency, body: J| {
        let (w, a_event, tok) = (&w, a.event.clone(), a.staff.clone());
        async move {
            let path = format!("/v1/occurrences/{a_event}/guests");
            let (st, j) = w.send(&tok, "POST", &path, body).await;
            (st, j["code"].as_str().unwrap_or_default().to_string())
        }
    };
    let mail =
        json!({ "first_name": "Nour", "last_name": "Quillfeather", "email": "nour@example.test" });
    let not_asked = (422, "event_guest.contact_not_asked".to_string());
    assert_eq!(
        refused(&a, mail.clone()).await,
        not_asked,
        "agency a asks a phone"
    );
    assert_eq!(
        refused(&b, guest()).await,
        not_asked,
        "agency b asks no phone"
    );
    assert_eq!(w.add(&b, &b.staff, mail).await.0, 201);
    let bare = json!({ "first_name": "Nour", "last_name": "Quillfeather", "phone": " " });
    let missing = (422, "event_guest.contact_required".to_string());
    assert_eq!(refused(&a, bare.clone()).await, missing);
    w.set(&a, "event_guest.contacts", json!([])).await;
    assert_eq!(w.add(&a, &a.staff, bare).await.0, 201, "a name alone");
    let blank = json!({ "first_name": " ", "last_name": "Quillfeather" });
    assert_eq!(refused(&a, blank).await, (422, "field.too_short".into()));
    // The most one event has, the erased ones counted.
    w.set(&a, "event_guest.per_event_max", json!(1)).await;
    w.set(&a, "event_guest.contacts", json!(["phone"])).await;
    let id = w.guests(&a, &a.staff).await[0]["id"].clone();
    let erase = format!(
        "/v1/records/event_guest/{}/erase_guest",
        id.as_str().unwrap()
    );
    w.ok(&a.staff, "POST", &erase, json!({})).await;
    assert_eq!(
        refused(&a, guest()).await,
        (409, "event_guest.full".into()),
        "AN ERASED GUEST CAME TOO"
    );
    // A manager adds one too, up to the new number.
    w.set(&a, "event_guest.per_event_max", json!(2)).await;
    let (st, j) = w.add(&a, &a.manager, guest()).await;
    assert_eq!(st, 201, "A MANAGER ADDS A GUEST: {j}");
    w.set(&a, "event_guest.per_event_max", json!(3)).await;
    // Off, for one school, then for one agency only.
    let office = ctx(&w, &a.office);
    let at_site = |on: bool| {
        w.s.kernel
            .set_org_unit_setting(&office, "event_guest.enabled", a.site, json!(on))
    };
    at_site(false).await.unwrap();
    assert_eq!(
        refused(&a, guest()).await,
        (409, "event_guest.off".into()),
        "OFF AT THIS SCHOOL ALONE"
    );
    at_site(true).await.unwrap();
    assert_eq!(w.add(&a, &a.staff, guest()).await.0, 201);
    w.set(&a, "event_guest.per_event_max", json!(4)).await;
    let gone = "DELETE FROM org_unit_config_values";
    w.db.exec(gone).await;
    w.set(&a, "event_guest.enabled", json!(false)).await;
    assert_eq!(refused(&a, guest()).await, (409, "event_guest.off".into()));
    let path = format!("/v1/occurrences/{}/guests?dry_run=true", b.event);
    let mail = json!({ "first_name": "Ada", "last_name": "Brook", "guardian_name": "Sam Brook" });
    let j = w.ok(&b.staff, "POST", &path, mail).await;
    assert_eq!(j["dry_run"], json!(true), "{j}");
    assert_eq!(w.guests(&b, &b.staff).await.len(), 1, "a preview saved");
}

#[tokio::test]
async fn a_guest_is_erased_once_the_agencys_time_is_over() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.agency(3).await, w.agency(10).await);
    let mut full = guest();
    full["email"] = json!("nour@example.test");
    full["guardian_name"] = json!("Sam Quillfeather");
    for x in [&a, &b] {
        let all = json!(["phone", "email", "guardian_name"]);
        w.set(x, "event_guest.contacts", all).await;
        assert_eq!(w.add(x, &x.staff, full.clone()).await.0, 201);
        let g = &w.guests(x, &x.staff).await[0];
        assert_eq!(g["guardian_name"], full["guardian_name"], "{g}");
    }
    let on = |day: &'static str| {
        let (w, a, b) = (&w, &a, &b);
        async move {
            for x in [a, b] {
                w.night(x, day).await;
            }
            (w.named(a).await, w.named(b).await)
        }
    };
    assert_eq!(on("2027-02-04").await, (1, 1), "a day too early");
    assert_eq!(on("2027-02-05").await, (0, 1), "three days, ten days");
    assert_eq!(on("2027-02-13").await, (0, 0), "ten days");
    let left = w.guests(&a, &a.staff).await;
    assert_eq!(left.len(), 1, "the head count stays: {left:?}");
    for f in ["first_name", "last_name", "phone", "email", "guardian_name"] {
        assert!(left[0][f].is_null(), "{f} kept: {}", left[0]);
    }
    // Too late to add one: they would be erased the same night.
    let (st, j) = w.add(&a, &a.staff, guest()).await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("event_guest.time_over")),
        "{j}"
    );
}

#[tokio::test]
async fn a_moved_event_moves_the_day_its_guests_are_erased() {
    let Some(w) = world().await else { return };
    let (later, sooner) = (w.agency(3).await, w.agency(3).await);
    for (x, day) in [(&later, "2027-03-01"), (&sooner, "2027-01-10")] {
        assert_eq!(w.add(x, &x.staff, guest()).await.0, 201);
        // The event's tutor may move it, and has no right on its guests.
        let path = format!("/v1/records/occurrence/{}/move", x.event);
        w.ok(&x.tutor, "POST", &path, move_to(day)).await;
    }
    w.night(&sooner, "2027-01-14").await;
    assert_eq!(w.named(&sooner).await, 0, "kept past the event's new day");
    w.night(&later, "2027-02-20").await;
    assert_eq!(w.named(&later).await, 1, "erased before the event");
    w.night(&later, "2027-03-05").await;
    assert_eq!(w.named(&later).await, 0);
}

#[tokio::test]
async fn no_agency_stops_the_erasing() {
    let Some(w) = world().await else { return };
    let a = w.agency(3).await;
    let bearer = format!("Bearer {}", a.office);
    let ctx = w.s.auth.verify_dev(Some(&bearer), None).unwrap();
    for key in ["automations.paused", "automations.shadow"] {
        let set = |flow: &str| w.s.kernel.set_tenant_setting(&ctx, key, json!([flow]));
        let e = set("guest_retention")
            .await
            .expect_err("an agency stops the erasing of guests");
        assert_eq!(e.reason().code, "config.flow_always_runs", "{key}");
        let now = w.ok(&a.office, "GET", "/v1/settings", J::Null).await;
        let body = json!({ "version": now["version"], "values": { key: ["guest_retention"] } });
        let (st, j) = w.send(&a.office, "PATCH", "/v1/settings", body).await;
        assert_eq!(st, 422, "the settings page stops the erasing: {j}");
        assert!(j.to_string().contains("config.flow_always_runs"), "{j}");
        // The same person may stop another flow.
        set("evening_reminder").await.expect("another flow");
    }
}

#[tokio::test]
async fn guests_are_for_an_event_that_takes_place() {
    let Some(w) = world().await else { return };
    let a = w.agency(30).await;
    let path = format!("/v1/records/occurrence/{}/cancel", a.event);
    let why = json!({ "inputs": { "reason": "site_closed" } });
    w.ok(&a.staff, "POST", &path, why).await;
    let (st, j) = w.add(&a, &a.staff, guest()).await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("event_guest.event_cancelled")),
        "{j}"
    );
}

/// What erases the guests is no person: it has no inbox, not even its own.
#[tokio::test]
async fn the_erasing_has_no_inbox() {
    let Some(w) = world().await else { return };
    let a = w.agency(3).await;
    let erasing = kernel::automations::principal_ctx(a.tenant, "guest_retention");
    let own = w.s.kernel.inbox(&erasing, false).await;
    assert!(
        matches!(own, Err(kernel_api::PortError::Forbidden)),
        "THE ERASING READS AN INBOX: {:?}",
        own.map(|p| p.items.len())
    );
}

/// The erasing goes on with the module that keeps the guests off, for as long as it is off.
#[tokio::test]
async fn turning_the_module_off_keeps_no_guest() {
    let Some(w) = world().await else { return };
    let a = w.agency(3).await;
    assert_eq!(w.add(&a, &a.staff, guest()).await.0, 201);
    let office = ctx(&w, &a.office);
    let off =
        w.s.kernel
            .set_tenant_setting(&office, "modules.enabled", json!([]));
    off.await.unwrap();
    w.night(&a, "2027-02-04").await;
    assert_eq!(named_rows(&w, &a).await, 1, "a day too early");
    w.night(&a, "2027-02-05").await;
    let dead = "SELECT count(*) FROM jobs WHERE state = 'dead'";
    assert_eq!(w.db.scalar(dead).await, 0, "REFUSED WITH THE MODULE OFF");
    assert_eq!(named_rows(&w, &a).await, 0, "KEPT WITH THE MODULE OFF");
}

/// However many guests still have time left, those whose time is over are erased the same night.
#[tokio::test]
async fn guests_with_time_left_keep_no_other_guest() {
    let few = [
        ("automations.fanout_max", json!(3)),
        ("automations.fanout_page", json!(2)),
    ];
    let Some(w) = world_with(&few).await else {
        return;
    };
    let a = w.agency(30).await;
    for days in [30, 30, 3, 3, 3, 3, 3] {
        w.set(&a, "event_guest.keep_days", json!(days)).await;
        assert_eq!(w.add(&a, &a.staff, guest()).await.0, 201);
    }
    w.night(&a, "2027-02-05").await;
    // Five are due, more than the cap lets through.
    let kept = named_rows(&w, &a).await;
    assert_ne!(kept, 6, "ONE ERASED: A PAGE HELD TO THE CAP");
    assert_eq!(kept, 2, "THE CAP LEFT ONE WHOSE TIME IS OVER");
}

/// Many staff at the door at once: never one guest more than the agency allows.
#[tokio::test]
async fn guests_added_at_once_stay_within_the_number() {
    let Some(w) = world().await else { return };
    let a = w.agency(30).await;
    w.set(&a, "event_guest.per_event_max", json!(2)).await;
    let g = || w.add(&a, &a.staff, guest());
    let (r1, r2, r3, r4, r5, r6) = tokio::join!(g(), g(), g(), g(), g(), g());
    let all = [r1, r2, r3, r4, r5, r6];
    let saved = all.iter().filter(|x| x.0 == 201).count();
    assert!(saved <= 2, "MORE THAN THE NUMBER: {all:?}");
    let full = all
        .iter()
        .filter(|x| x.1["code"] == json!("event_guest.full"));
    assert_eq!(full.count(), 4, "NOT TOLD THE EVENT IS FULL: {all:?}");
    assert_eq!(saved, 2, "FEWER THAN THE NUMBER: {all:?}");
}

/// More people at once than there are rounds: whoever gets no number is told to try again, not of a duplicate.
#[tokio::test]
async fn whoever_is_beaten_to_every_number_is_told_to_try_again() {
    let Some(w) = world().await else { return };
    let a = w.agency(30).await;
    let g = || async { tokio::join!(add4(&w, &a), add4(&w, &a), add4(&w, &a), add4(&w, &a)) };
    let (x, y) = tokio::join!(g(), g());
    let all: Vec<(u16, J)> = [x.0, x.1, x.2, x.3, y.0, y.1, y.2, y.3].concat();
    let saved = all.iter().filter(|x| x.0 == 201).count();
    let again = all
        .iter()
        .filter(|x| x.1["code"] == json!("write.contended"));
    assert_eq!(saved + again.count(), 32, "TOLD OF A DUPLICATE: {all:?}");
    assert!(saved < 32, "nobody was beaten: more at once than this");
}

async fn add4(w: &W, a: &Agency) -> Vec<(u16, J)> {
    let g = || w.add(a, &a.staff, guest());
    let (r1, r2, r3, r4) = tokio::join!(g(), g(), g(), g());
    vec![r1, r2, r3, r4]
}

/// A guest added while the event is moved is kept from its new end.
#[tokio::test]
async fn a_guest_added_while_the_event_moves_has_its_new_end() {
    let Some(w) = world().await else { return };
    let a = w.agency(30).await;
    let path = format!("/v1/records/occurrence/{}/move", a.event);
    for day in 2..14 {
        let to = move_to(&format!("2027-03-{day:02}"));
        let g = || w.add(&a, &a.staff, guest());
        let (moved, g1, g2, g3) = tokio::join!(w.send(&a.staff, "POST", &path, to), g(), g(), g());
        assert_eq!(moved.0, 200, "{}", moved.1);
        for (st, j) in [g1, g2, g3] {
            assert_eq!(st, 201, "a guest is lost to the move: {j}");
        }
        let stale = "SELECT count(*) FROM event_guests g JOIN occurrences o \
            ON o.tenant_id = g.tenant_id AND o.id = g.occurrence_id WHERE g.ends_at <> o.ends_at";
        assert_eq!(w.db.scalar(stale).await, 0, "KEPT FROM THE OLD END");
    }
}

/// Guests are for a field event, at its own school, whoever writes one.
#[tokio::test]
async fn a_guest_is_at_a_field_event_and_its_own_school() {
    let Some(w) = world().await else { return };
    let a = w.agency(30).await;
    let office = ctx(&w, &a.office);
    let row = |site: Uuid| {
        kernel_api::Record::from([
            (
                "occurrence_id".to_string(),
                Value::Uuid(Uuid::parse_str(&a.event).unwrap()),
            ),
            ("site_id".into(), Value::Uuid(site)),
            ("first_name".into(), Value::Text("Nour".into())),
            ("last_name".into(), Value::Text("Quillfeather".into())),
            ("ends_at".into(), Value::Time(ENDS.parse().unwrap())),
            ("keep_days".into(), Value::Int(3)),
            ("place_no".into(), Value::Int(1)),
        ])
    };
    let code = |r: kernel_api::PortResult<kernel_api::Record>| match r {
        Err(e) => e.reason().code.to_string(),
        Ok(r) => format!("saved {r:?}"),
    };
    let k = &w.s.kernel;
    let far = k.create(&office, "event_guests", row(a.far)).await;
    assert_eq!(
        code(far),
        "event_guest.occurrence_mismatch",
        "ANOTHER SCHOOL'S EVENT"
    );
    let of = a.tenant.0;
    w.db.exec(&format!(
        "UPDATE occurrences SET kind = 'tutorial' WHERE tenant_id = '{of}'"
    ))
    .await;
    let class = k.create(&office, "event_guests", row(a.site)).await;
    assert_eq!(
        code(class),
        "event_guest.occurrence_mismatch",
        "A GUEST AT A LESSON"
    );
}

/// k-search-related: an event is found by the name of whoever takes part, and by a guest's, for whoever reads that row of
/// the event, and for nobody else: another pupil at the same event does not learn who else comes by searching.
#[tokio::test]
async fn an_event_is_found_by_whoever_takes_part() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.agency(30).await, w.agency(30).await);
    let mut tokens = vec![];
    for (x, named) in [(&a, "Zoé"), (&a, "Basil"), (&b, "Zoé")] {
        let at = json!({ "site": x.site });
        let f = w
            .ok(&x.office, "POST", "/test/scenarios/family_with_child", at)
            .await;
        let child = f["child"].as_str().unwrap().to_string();
        let (of, site, id) = (x.tenant.0, x.site, Uuid::now_v7());
        w.db.exec(&format!(
            "DELETE FROM individuals WHERE tenant_id = '{of}' AND actor_id = '{child}'"
        ))
        .await;
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id)
             VALUES ('{of}', '{id}', '{site}', '{named}', 'Oakhollow', 'learner', '{child}')"
        ))
        .await;
        let path = format!("/v1/occurrences/{}/participants", x.event);
        let body = json!({ "party_id": child, "role": "beneficiary" });
        w.ok(&x.office, "POST", &path, body).await;
        let who = ActorId(Uuid::parse_str(&child).unwrap());
        tokens.push(w.s.auth.issue(x.tenant, who, 3600).unwrap());
    }
    for x in [&a, &b] {
        let (st, j) = w.add(x, &x.staff, guest()).await;
        assert_eq!(st, 201, "{j}");
    }
    let find = |tok: String, q: &'static str| {
        let w = &w;
        async move {
            let path = format!("/v1/records/occurrence?q={q}");
            let j = w.ok(&tok, "GET", &path, J::Null).await;
            let ids = j["items"].as_array().unwrap().iter();
            ids.map(|x| x["id"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        }
    };
    let event = vec![a.event.clone()];
    for tok in [&a.staff, &a.manager, &a.tutor] {
        for q in ["oakhollow", "zoe%20OAKhollow", "science%20basil"] {
            let got = find(tok.clone(), q).await;
            assert_eq!(got, event, "FOUND BY A PARTICIPANT: {q}");
        }
        assert!(find(tok.clone(), "zoe%20nobody").await.is_empty());
    }
    for tok in [&a.staff, &a.manager] {
        let got = find(tok.clone(), "nour%20quillfeather").await;
        assert_eq!(got, event, "FOUND BY A GUEST");
    }
    assert!(
        find(a.tutor.clone(), "quillfeather").await.is_empty(),
        "A GUEST THE TUTOR DOES NOT READ is found"
    );
    // A pupil sees a meeting they are on, never a field event: the same one as a meeting. Zoé finds it by its title and
    // by her own name, never by who else is there.
    let (zoe, of) = (tokens[0].clone(), a.tenant.0);
    assert!(find(zoe.clone(), "zoe").await.is_empty());
    let kind = async |kind: &str| {
        w.db.exec(&format!(
            "UPDATE occurrences SET kind = '{kind}' WHERE tenant_id = '{of}' AND id = '{}'",
            a.event
        ))
        .await;
    };
    kind("meeting").await;
    assert_eq!(find(zoe.clone(), "science").await, event);
    assert_eq!(find(zoe.clone(), "zoe").await, event);
    for q in ["basil", "nour"] {
        let got = find(zoe.clone(), q).await;
        assert!(got.is_empty(), "WHO ELSE COMES is told to a pupil: {q}");
    }
    kind("field_event").await;
    assert!(find(a.other_site.clone(), "oakhollow").await.is_empty());
    assert_eq!(
        find(b.staff.clone(), "zoe").await,
        std::slice::from_ref(&b.event),
        "each agency finds its own"
    );
    // Off the event, or erased, a name finds nothing more.
    w.db.exec(&format!(
        "UPDATE participations SET status = 'removed' WHERE tenant_id = '{of}' AND party_id IN
           (SELECT actor_id FROM individuals WHERE tenant_id = '{of}' AND first_name = 'Basil')"
    ))
    .await;
    assert!(
        find(a.staff.clone(), "basil").await.is_empty(),
        "SOMEONE TAKEN OFF still finds the event"
    );
    assert_eq!(find(a.staff.clone(), "zoe").await, event);
    let g = w.guests(&a, &a.staff).await[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let path = format!("/v1/records/event_guest/{g}/erase_guest");
    w.ok(&a.staff, "POST", &path, json!({})).await;
    assert!(find(a.staff.clone(), "quillfeather").await.is_empty());
}
