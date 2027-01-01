//! Planning module routes for forms (lane `planning-server`): previews of the occurrence and series writes
//! (`?dry_run=true`), the row flag that drives the series edit (`can["occurrences.edit"]`), the `input:` schemas of
//! the module routes, and the step 8 follow-ups (joint sessions in the conflict lookup and in series edits). Every
//! answer is checked for what the caller may not see: unknown and hidden ids answer the same, hidden clashes are a
//! count only. Real database, real HTTP router.
#![cfg(feature = "testkit")]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, Record, RecordId, Records, RequestCtx, TenantId, Uuid, Value};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const CONFLICT: &str = "occurrence.conflict";

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    site_a: Uuid,
    site_b: Uuid,
    /// Coordinator of the whole network (sees both sites) and test admin.
    admin: String,
    admin_id: Uuid,
    /// Coordinator of site A only.
    coord_a: String,
    coord_a_id: Uuid,
}

async fn world() -> Option<W> {
    world_on(manifest::tutoring()).await
}

/// The tutoring pack with `config` (YAML lines of its overlay) added: a lower limit, say.
fn pack_with_config(config: &str) -> &'static manifest::Manifest {
    let anchor = "occurrence.late_alert_minutes: 5";
    pack_with(&[(
        "packs/tutoring/config.yaml",
        anchor,
        &format!("{anchor}\n  {config}"),
    )])
}

/// The tutoring pack with text edits (file, from, to) applied in memory, for a test of its own: the pack's files
/// are never changed.
fn pack_with(edits: &[(&str, &str, &str)]) -> &'static manifest::Manifest {
    let owned: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| {
            let mut t = t.to_string();
            for (path, from, to) in edits {
                if p == path {
                    assert!(t.contains(from), "{path} lost {from:?}");
                    t = t.replacen(from, to, 1);
                }
            }
            (p.to_string(), t)
        })
        .collect();
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: owned
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .unwrap_or_else(|e| panic!("{e}"));
    Box::leak(Box::new(m))
}

async fn world_on(m: &'static manifest::Manifest) -> Option<W> {
    world_counting(m, false).await.map(|(w, _)| w)
}

/// A world whose kernel reaches Postgres through a transaction counter when `count` is set (see [`TxCounter`]).
async fn world_counting(
    m: &'static manifest::Manifest,
    count: bool,
) -> Option<(W, Option<TxCounter>)> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site_a, site_b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(
        tenant,
        &[(net, None), (site_a, Some(net)), (site_b, Some(net))],
    )
    .await;
    let (admin, coord_a) = (Uuid::new_v4(), Uuid::new_v4());
    db.bootstrap_admin(tenant, ActorId(admin), net, &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(admin), net, "test_admin", &[])
        .await;
    db.bootstrap_member(tenant, ActorId(coord_a), site_a, "coordinator", &[site_a])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let counter = if count {
        Some(TxCounter::start(&db.app_url()).await)
    } else {
        None
    };
    let base = match &counter {
        None => db.kernel_on(clock.clone(), m),
        Some(c) => kernel::Kernel::new(
            kernel::KernelConfig {
                shared_url: c.url.clone(),
                databases: BTreeMap::new(),
                pool_size: 4,
                // Longer than any test: nothing kept in memory is read again in the middle of a count.
                placement_ttl: std::time::Duration::from_secs(3600),
            },
            kernel::Catalog::from_manifest(m),
            kernel::AccessEngine::from_manifest(m).expect("policies"),
            Arc::new(kernel::StaticDirectory::default()),
            clock.clone(),
        )
        .expect("kernel")
        .with_manifest(m)
        .roles_from_tenant_data()
        .expect("memberships blueprint")
        // The edge reads a tenant's limits again every 30 s, a transaction per key: a slow set-up put them in the count.
        .with_platform_setting("edge.limits_refresh_seconds", json!(600))
        .expect("declared"),
    };
    let s = Arc::new(AppState {
        kernel: Arc::new(
            server::edge::widest_rates(m)
                .into_iter()
                .fold(base, |k, (key, v)| k.with_platform_setting(key, v).unwrap()),
        ),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let tok = |a: Uuid| s.auth.issue(tenant, ActorId(a), 3600).unwrap();
    let (admin_id, admin, coord_a_id, coord_a) = (admin, tok(admin), coord_a, tok(coord_a));
    let w = W {
        db,
        s,
        tenant,
        site_a,
        site_b,
        admin,
        admin_id,
        coord_a,
        coord_a_id,
    };
    w.ok(
        "POST",
        "/test/clock",
        Some(json!({ "set": "2026-12-01T10:00:00Z" })),
    )
    .await;
    Some((w, counter))
}

fn uuid(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

fn ids(j: &J) -> Vec<Uuid> {
    j.as_array()
        .unwrap_or_else(|| panic!("not a list: {j}"))
        .iter()
        .map(|o| uuid(&o["id"]))
        .collect()
}

/// An occurrence row without what a write chooses afresh each time (ids, versions), to compare a preview with the
/// write it previews.
fn shape(o: &J) -> J {
    let mut o = o.clone();
    if let Some(m) = o.as_object_mut() {
        for k in ["id", "series_id", "version", "can"] {
            m.remove(k);
        }
    }
    o
}

impl W {
    async fn req(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (StatusCode, J) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"));
        let req = match body {
            Some(j) => b
                .header("content-type", "application/json")
                .body(Body::from(j.to_string()))
                .unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    /// A GET as `tok`, acting for `subject` (the `x-acting-for` header).
    async fn get_for(&self, path: &str, tok: &str, subject: Uuid) -> (StatusCode, J) {
        let req = Request::builder()
            .method("GET")
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .header("x-acting-for", subject.to_string())
            .body(Body::empty())
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn ok(&self, method: &str, path: &str, body: Option<J>) -> J {
        let (st, j) = self.req(method, path, &self.admin.clone(), body).await;
        assert!(st.is_success(), "{method} {path}: {st} {j}");
        j
    }

    /// A tutor and a child at `site`, the child's family reachable by SMS: (tutor, child).
    async fn people(&self, site: Uuid) -> (Uuid, Uuid) {
        let t = self
            .ok(
                "POST",
                "/test/scenarios/provider_ready",
                Some(json!({ "site": site })),
            )
            .await;
        let f = self
            .ok(
                "POST",
                "/test/scenarios/family_with_child",
                Some(json!({ "site": site })),
            )
            .await;
        self.db
            .add_contact_point(
                self.tenant,
                kernel::testkit::ContactPoint::verified(
                    uuid(&f["parent"]),
                    "sms",
                    "+15550101",
                    &["session_updates"],
                ),
            )
            .await;
        (uuid(&t["tutor"]), uuid(&f["child"]))
    }

    async fn room(&self, site: Uuid, name: &str) -> Uuid {
        let j = self
            .ok(
                "POST",
                "/v1/records/classroom",
                Some(json!({ "site_id": site, "name": name })),
            )
            .await;
        uuid(&j["id"])
    }

    fn occ_body(site: Uuid, who: (Uuid, Uuid), room: Option<Uuid>, start: &str, end: &str) -> J {
        json!({ "site_id": site, "provider_id": who.0, "beneficiary_id": who.1, "classroom_id": room,
                "title": "Maths", "starts_at": start, "ends_at": end })
    }

    async fn occ_ok(&self, body: J) -> J {
        let (st, j) = self
            .req("POST", "/v1/occurrences", &self.admin.clone(), Some(body))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        j
    }

    async fn period(&self) -> Uuid {
        self.period_at(self.site_a).await
    }

    async fn period_at(&self, site: Uuid) -> Uuid {
        let j = self
            .ok(
                "POST",
                "/v1/periods",
                Some(json!({
                    "org_unit_id": site, "kind": "school_year", "name": "2026-2027",
                    "starts_on": "2026-09-01", "ends_on": "2027-06-30", "time_zone": "Europe/Paris",
                    "closed_days": [],
                })),
            )
            .await;
        uuid(&j["id"])
    }

    /// A weekly series on Mondays in January 2027 at `site` (Paris time), 60 minutes: 4, 11, 18 and 25 January.
    fn series_body(
        site: Uuid,
        period: Uuid,
        who: (Uuid, Uuid),
        room: Option<Uuid>,
        start: &str,
    ) -> J {
        json!({
            "site_id": site, "provider_id": who.0, "beneficiary_id": who.1, "period_id": period,
            "classroom_id": room, "title": "Maths", "starts_at": start, "time_zone": "Europe/Paris",
            "rrule": "FREQ=WEEKLY;BYDAY=MO", "duration_minutes": 60, "until_on": "2027-01-31",
        })
    }

    /// Every occurrence the network coordinator sees, by id.
    async fn stored(&self) -> BTreeMap<Uuid, J> {
        let j = self.ok("GET", "/v1/occurrences?limit=200", None).await;
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| (uuid(&o["id"]), o.clone()))
            .collect()
    }

    /// Timer and automation jobs, and outbox deliveries, of the tenant (owner read): what a preview must not add.
    async fn ledger(&self) -> (Vec<Uuid>, i64) {
        let jobs = self
            .db
            .jobs(self.tenant)
            .await
            .iter()
            .map(|j| j.id)
            .collect();
        (jobs, self.db.count(self.tenant, "deliveries").await)
    }

    async fn series_count(&self) -> usize {
        let j = self.ok("GET", "/v1/series?limit=200", None).await;
        j["items"].as_array().unwrap().len()
    }

    /// Messages put in the outbox so far (after running what is due).
    async fn messages(&self) -> usize {
        self.ok("POST", "/test/timers/run", None).await;
        let j = self.ok("GET", "/test/messages", None).await;
        j["items"].as_array().unwrap().len()
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

/// A preview of a one-off create answers what the create would (the would-be row, or the same refusal: status,
/// code, visible clashes and hidden count) and keeps nothing; a site-A coordinator's preview against a site-B
/// booking names nothing of it, exactly like the write.
#[tokio::test]
async fn previews_of_a_one_off_answer_like_the_write_and_keep_nothing() {
    let Some(w) = world().await else { return };
    let (ta, ca) = w.people(w.site_a).await;
    let (_, cb) = w.people(w.site_b).await;
    let room = w.room(w.site_a, "Room 1").await;
    let body = W::occ_body(
        w.site_a,
        (ta, ca),
        Some(room),
        "2026-12-08T16:00:00Z",
        "2026-12-08T17:00:00Z",
    );
    let before = w.stored().await;
    let ledger = w.ledger().await;
    let (st, p) = w
        .req(
            "POST",
            "/v1/occurrences?dry_run=true",
            &w.admin.clone(),
            Some(body.clone()),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["dry_run"], json!(true), "{p}");
    assert_eq!(w.stored().await, before, "a preview keeps nothing");
    assert_eq!(
        w.ledger().await,
        ledger,
        "a preview plans no job and queues no message"
    );
    let real = w.occ_ok(body).await;
    assert_eq!(
        shape(&p["record"]),
        shape(&real),
        "the preview is the write"
    );

    // The site-A tutor is booked at site B (by the network coordinator), out of the site-A coordinator's sight.
    let hidden = w
        .occ_ok(W::occ_body(
            w.site_b,
            (ta, cb),
            None,
            "2026-12-09T16:00:00Z",
            "2026-12-09T17:00:00Z",
        ))
        .await;
    let (_, other) = w.people(w.site_a).await;
    let clash = W::occ_body(
        w.site_a,
        (ta, other),
        None,
        "2026-12-09T16:30:00Z",
        "2026-12-09T17:30:00Z",
    );
    let coord = w.coord_a.clone();
    let (st_p, j_p) = w
        .req(
            "POST",
            "/v1/occurrences?dry_run=true",
            &coord,
            Some(clash.clone()),
        )
        .await;
    let (st_w, j_w) = w.req("POST", "/v1/occurrences", &coord, Some(clash)).await;
    assert_eq!((st_p, &j_p), (st_w, &j_w), "preview and write answer alike");
    assert_eq!(st_w, StatusCode::CONFLICT, "{j_w}");
    assert_eq!(j_w["code"], json!(CONFLICT));
    assert_eq!(
        (&j_w["params"]["conflicts"], &j_w["params"]["hidden"]),
        (&json!([]), &json!(1)),
        "a hidden clash is a count, never a name"
    );
    for leak in [hidden["id"].as_str().unwrap(), &w.site_b.to_string()] {
        assert!(!j_p.to_string().contains(leak), "names {leak}: {j_p}");
    }
    // A malformed flag is refused like on the records edge, before anything runs.
    let (st, j) = w
        .req(
            "POST",
            "/v1/occurrences?dry_run=yes",
            &coord,
            Some(json!({})),
        )
        .await;
    assert!(st.is_client_error(), "{st} {j}");
    w.done().await;
}

/// A series preview gives the recurrence (count, first and last start, last local day) and the occurrences the
/// create would make, keeps nothing (no series, no occurrence, no message), and a clash is the write's own refusal.
#[tokio::test]
async fn a_series_preview_gives_the_recurrence_and_keeps_nothing() {
    let Some(w) = world().await else { return };
    let period = w.period().await;
    let (t1, c1) = w.people(w.site_a).await;
    let (t2, c2) = w.people(w.site_a).await;
    let room = w.room(w.site_a, "Room 1").await;
    let body = W::series_body(
        w.site_a,
        period,
        (t1, c1),
        Some(room),
        "2027-01-04T16:00:00Z",
    );
    let (before, sent) = (w.stored().await, w.messages().await);
    let ledger = w.ledger().await;
    let (st, p) = w
        .req(
            "POST",
            "/v1/series?dry_run=true",
            &w.admin.clone(),
            Some(body.clone()),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["dry_run"], json!(true));
    assert_eq!(
        p["recurrence"],
        json!({ "count": 4, "first_start": "2027-01-04T16:00:00Z", "last_start": "2027-01-25T16:00:00Z",
                "last_on": "2027-01-25" }),
        "{p}"
    );
    assert_eq!(p["occurrences"].as_array().unwrap().len(), 4);
    assert_eq!(w.stored().await, before, "no occurrence kept");
    assert_eq!(w.series_count().await, 0, "no series kept");
    assert_eq!(w.messages().await, sent, "nothing sent or planned");
    assert_eq!(
        w.ledger().await,
        ledger,
        "no job planned, no message queued"
    );
    let (st, real) = w
        .req("POST", "/v1/series", &w.admin.clone(), Some(body))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{real}");
    assert_eq!(
        real["recurrence"], p["recurrence"],
        "the write's own outline"
    );
    let starts = |j: &J| -> Vec<J> {
        j["occurrences"]
            .as_array()
            .unwrap()
            .iter()
            .map(shape)
            .collect()
    };
    assert_eq!(starts(&p), starts(&real), "the preview is the write");
    // The whole series, not one field: everything but what the write chooses afresh (id, version).
    let series = |j: &J| {
        let mut x = j["series"].clone();
        for k in ["id", "version"] {
            x.as_object_mut().unwrap().remove(k);
        }
        x
    };
    assert_eq!(
        series(&p),
        series(&real),
        "the preview's series is the write's"
    );

    // One minute into the first series' room: the preview refuses like the write, naming the clash.
    let clash = W::series_body(
        w.site_a,
        period,
        (t2, c2),
        Some(room),
        "2027-01-04T15:01:00Z",
    );
    let (st_p, j_p) = w
        .req(
            "POST",
            "/v1/series?dry_run=true",
            &w.admin.clone(),
            Some(clash.clone()),
        )
        .await;
    let (st_w, j_w) = w
        .req("POST", "/v1/series", &w.admin.clone(), Some(clash))
        .await;
    assert_eq!(st_w, StatusCode::CONFLICT, "{j_w}");
    assert_eq!((st_p, &j_p), (st_w, &j_w), "preview and write answer alike");
    assert_eq!(w.series_count().await, 1);
    w.done().await;
}

/// Previews of the series edit (each scope, and a cancellation) and of the extension answer what the write does
/// and change nothing; an id the caller may not see and an id that does not exist answer the same.
#[tokio::test]
async fn edit_and_extend_previews_change_nothing() {
    let Some(w) = world().await else { return };
    let period = w.period().await;
    let (t1, c1) = w.people(w.site_a).await;
    let (st, s1) = w
        .req(
            "POST",
            "/v1/series",
            &w.admin.clone(),
            Some(W::series_body(
                w.site_a,
                period,
                (t1, c1),
                None,
                "2027-01-04T16:00:00Z",
            )),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{s1}");
    let occ = ids(&s1["occurrences"]);
    let edit = |id: Uuid, dry: bool| format!("/v1/occurrences/{id}/edit?dry_run={dry}");
    let (before, sent) = (w.stored().await, w.messages().await);
    let ledger = w.ledger().await;
    for b in [
        json!({ "scope": "all", "local_time": "18:00:00" }),
        json!({ "scope": "following", "duration_minutes": 45 }),
        json!({ "scope": "this", "date": "2027-01-12" }),
        json!({ "scope": "this", "cancel": { "reason": "site_closed" } }),
    ] {
        let (st, p) = w
            .req(
                "POST",
                &edit(occ[1], true),
                &w.admin.clone(),
                Some(b.clone()),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{b}: {p}");
        assert_eq!(p["dry_run"], json!(true));
        assert!(!p["items"].as_array().unwrap().is_empty(), "{b}: {p}");
        assert_eq!(w.stored().await, before, "{b}: a preview changes nothing");
        assert_eq!(w.series_count().await, 1, "{b}: no split kept");
    }
    assert_eq!(w.messages().await, sent, "a preview sends nothing");
    assert_eq!(
        w.ledger().await,
        ledger,
        "edit previews plan no job, queue no message"
    );
    let b = json!({ "scope": "all", "local_time": "18:00:00" });
    let (_, p) = w
        .req(
            "POST",
            &edit(occ[1], true),
            &w.admin.clone(),
            Some(b.clone()),
        )
        .await;
    let (st, real) = w
        .req("POST", &edit(occ[1], false), &w.admin.clone(), Some(b))
        .await;
    assert_eq!(st, StatusCode::OK, "{real}");
    let rows = |j: &J| -> Vec<J> { j["items"].as_array().unwrap().iter().map(shape).collect() };
    assert_eq!(rows(&p), rows(&real), "the preview is the write");

    // Extension: the preview lists what the write adds, and adds nothing.
    let series = uuid(&s1["series"]["id"]);
    let ext = |dry: bool| format!("/v1/series/{series}/extend?dry_run={dry}");
    let ledger_ext = w.ledger().await;
    let before = w.stored().await;
    let (st, p) = w
        .req(
            "POST",
            &ext(true),
            &w.admin.clone(),
            Some(json!({ "until_on": "2027-02-28" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["items"].as_array().unwrap().len(), 4, "{p}");
    assert_eq!(
        w.stored().await,
        before,
        "an extension preview adds nothing"
    );
    assert_eq!(
        w.ledger().await,
        ledger_ext,
        "an extension preview plans no job"
    );
    let (_, real) = w
        .req(
            "POST",
            &ext(false),
            &w.admin.clone(),
            Some(json!({ "until_on": "2027-02-28" })),
        )
        .await;
    assert_eq!(rows(&p), rows(&real));

    // Unknown and hidden: a site-B occurrence for the site-A coordinator answers like an id that does not exist.
    let (tb, cb) = w.people(w.site_b).await;
    let hidden = w
        .occ_ok(W::occ_body(
            w.site_b,
            (tb, cb),
            None,
            "2026-12-08T16:00:00Z",
            "2026-12-08T17:00:00Z",
        ))
        .await;
    let (st, sb) = w
        .req(
            "POST",
            "/v1/series",
            &w.admin.clone(),
            Some(W::series_body(
                w.site_b,
                // A series sits in a period of its own site or above it (kd2 #11, `ref_covers`).
                w.period_at(w.site_b).await,
                (tb, cb),
                None,
                "2027-01-05T16:00:00Z",
            )),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{sb}");
    let hidden_series = sb["series"]["id"].as_str().unwrap().to_string();
    let coord = w.coord_a.clone();
    let b = json!({ "scope": "this", "title": "Probe" });
    for dry in [true, false] {
        let (st_h, j_h) = w
            .req(
                "POST",
                &edit(uuid(&hidden["id"]), dry),
                &coord,
                Some(b.clone()),
            )
            .await;
        let (st_u, j_u) = w
            .req("POST", &edit(Uuid::now_v7(), dry), &coord, Some(b.clone()))
            .await;
        assert_eq!((st_h, &j_h), (st_u, &j_u), "dry_run={dry}");
        assert_eq!(st_h, StatusCode::NOT_FOUND, "{j_h}");
        // A site-B series and one that does not exist: the same answer for the site-A coordinator.
        let extend = |id: String| format!("/v1/series/{id}/extend?dry_run={dry}");
        let until = json!({ "until_on": "2027-02-28" });
        let (st_h, j_h) = w
            .req(
                "POST",
                &extend(hidden_series.clone()),
                &coord,
                Some(until.clone()),
            )
            .await;
        let (st_u, j_u) = w
            .req(
                "POST",
                &extend(Uuid::now_v7().to_string()),
                &coord,
                Some(until),
            )
            .await;
        assert_eq!((st_h, &j_h), (st_u, &j_u), "extend, dry_run={dry}");
        assert_eq!(st_h, StatusCode::NOT_FOUND, "{j_h}");
    }
    w.done().await;
}

/// Row flag `can["occurrences.edit"]`: for each reader (network coordinator, site coordinator, the tutor) and each
/// row (future, past, cancelled, a one-off), the listed scopes are exactly the ones whose preview of the edit is
/// accepted, on the list and on the detail alike. A reader who does not see the series gets no series-wide scope,
/// the same answer as for a series that does not exist.
#[tokio::test]
async fn the_edit_flag_lists_exactly_the_scopes_the_edit_accepts() {
    let Some(w) = world().await else { return };
    let period = w.period().await;
    let (t1, c1) = w.people(w.site_a).await;
    // Mondays in January; the clock is moved past the first one below.
    let (st, s1) = w
        .req(
            "POST",
            "/v1/series",
            &w.admin.clone(),
            Some(W::series_body(
                w.site_a,
                period,
                (t1, c1),
                None,
                "2027-01-04T16:00:00Z",
            )),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{s1}");
    let occ = ids(&s1["occurrences"]);
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/occurrences/{}/edit", occ[3]),
            &w.admin.clone(),
            Some(json!({ "scope": "this", "cancel": { "reason": "site_closed" } })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let one_off = w
        .occ_ok(W::occ_body(
            w.site_a,
            (t1, c1),
            None,
            "2027-02-03T16:00:00Z",
            "2027-02-03T17:00:00Z",
        ))
        .await;
    // A site-A occurrence keyed in a site-B series (written through the kernel by the network coordinator): the
    // site-A coordinator sees the occurrence, never the series. It is the newest row, so the newest-first list
    // reaches it before the reader's own series: no answer about it may leak into theirs (list and detail agree).
    let (tb, cb) = w.people(w.site_b).await;
    let (st, sb) = w
        .req(
            "POST",
            "/v1/series",
            &w.admin.clone(),
            Some(W::series_body(
                w.site_b,
                // A series sits in a period of its own site or above it (kd2 #11, `ref_covers`).
                w.period_at(w.site_b).await,
                (tb, cb),
                None,
                "2027-01-04T18:00:00Z",
            )),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{sb}");
    let at = |t: &str| Value::Time(t.parse().unwrap());
    let rec = kernel_api::Record::from([
        ("site_id".to_string(), Value::Uuid(w.site_a)),
        ("provider_id".to_string(), Value::Uuid(t1)),
        ("beneficiary_id".to_string(), Value::Uuid(c1)),
        ("title".to_string(), Value::Text("Maths".into())),
        ("starts_at".to_string(), at("2027-02-10T16:00:00Z")),
        ("ends_at".to_string(), at("2027-02-10T17:00:00Z")),
        (
            "series_id".to_string(),
            Value::Uuid(uuid(&sb["series"]["id"])),
        ),
        ("original_start".to_string(), at("2027-02-10T16:00:00Z")),
        ("time_zone".to_string(), Value::Text("Europe/Paris".into())),
    ]);
    let ctx = kernel_api::RequestCtx::user(w.tenant, ActorId(w.admin_id));
    let unseen = match &kernel_api::Records::create(w.s.kernel.as_ref(), &ctx, "occurrences", rec)
        .await
        .expect("occurrence in a site-B series")["id"]
    {
        Value::Uuid(u) => *u,
        other => panic!("id {other:?}"),
    };
    // The site-A coordinator also tutors at site B: they see the site-B series they deliver (and edit its
    // sessions) but may not edit the series. Its rows come before their own series in the newest-first list, so a
    // per-request answer computed from that series would take "following" off their own rows.
    w.db.bootstrap_member(w.tenant, ActorId(w.coord_a_id), w.site_b, "tutor", &[])
        .await;
    let (_, cb2) = w.people(w.site_b).await;
    let (st, sc) = w
        .req(
            "POST",
            "/v1/series",
            &w.admin.clone(),
            Some(W::series_body(
                w.site_b,
                w.period_at(w.site_b).await,
                (w.coord_a_id, cb2),
                None,
                "2027-01-04T19:00:00Z",
            )),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{sc}");
    let tutored = ids(&sc["occurrences"]);
    w.ok(
        "POST",
        "/test/clock",
        Some(json!({ "set": "2027-01-13T10:00:00Z" })),
    )
    .await;
    let tutor = w.s.auth.issue(w.tenant, ActorId(t1), 3600).unwrap();
    // 4 January: past the 7-day retro window; 11 January: inside it; 18 January: ahead; 25 January: cancelled.
    let rows = [
        occ[0],
        occ[1],
        occ[2],
        occ[3],
        uuid(&one_off["id"]),
        unseen,
        tutored[3],
    ];
    let mut seen = BTreeMap::new();
    for (who, tok) in [
        ("network", w.admin.clone()),
        ("site", w.coord_a.clone()),
        ("tutor", tutor),
    ] {
        let (_, list) = w.req("GET", "/v1/occurrences?limit=200", &tok, None).await;
        let listed: BTreeMap<Uuid, J> = list["items"]
            .as_array()
            .unwrap_or_else(|| panic!("{who}: {list}"))
            .iter()
            .map(|o| (uuid(&o["id"]), o["can"]["occurrences.edit"].clone()))
            .collect();
        for id in rows {
            let (st, d) = w
                .req("GET", &format!("/v1/occurrences/{id}"), &tok, None)
                .await;
            if st == StatusCode::NOT_FOUND {
                assert!(!listed.contains_key(&id), "{who}: listed but not found");
                continue;
            }
            let flag = d["can"]["occurrences.edit"].clone();
            assert_eq!(
                listed.get(&id),
                Some(&flag),
                "{who} {id}: list and detail differ"
            );
            let mut accepted = vec![];
            for scope in ["this", "following", "all"] {
                let (st, j) = w
                    .req(
                        "POST",
                        &format!("/v1/occurrences/{id}/edit?dry_run=true"),
                        &tok,
                        Some(json!({ "scope": scope, "title": "Probe" })),
                    )
                    .await;
                if st == StatusCode::OK {
                    accepted.push(scope);
                } else {
                    assert!(st.is_client_error(), "{who} {scope}: {st} {j}");
                }
            }
            assert_eq!(flag, json!(accepted), "{who} {id}");
            seen.insert((who, id), accepted);
        }
    }
    // The cases the flag has to tell apart all occurred.
    assert_eq!(
        seen[&("network", occ[2])],
        vec!["this", "following", "all"],
        "a future occurrence"
    );
    assert_eq!(
        seen[&("network", occ[1])],
        vec!["this", "all"],
        "inside the retro window"
    );
    assert_eq!(
        seen[&("network", occ[0])],
        vec!["all"],
        "past the retro window"
    );
    assert_eq!(
        seen[&("network", uuid(&one_off["id"]))],
        Vec::<&str>::new(),
        "a one-off is in no series"
    );
    assert_eq!(
        seen[&("site", tutored[3])],
        vec!["this"],
        "a series the reader sees but may not edit: this occurrence only"
    );
    assert_eq!(
        seen[&("site", occ[2])],
        vec!["this", "following", "all"],
        "their own series keeps every scope, whatever came first in the list"
    );
    assert_eq!(
        seen[&("site", unseen)],
        Vec::<&str>::new(),
        "a series the reader does not see gives no scope (the edit reads it for each)"
    );
    w.done().await;
}

/// An object with a sample of each of `fields`.
fn object(fields: &[serde_yaml_ng::Value]) -> J {
    J::Object(
        fields
            .iter()
            .map(|f| (f["name"].as_str().unwrap().to_string(), sample(f)))
            .collect(),
    )
}

/// One sample JSON value of a declared input type.
fn sample(item: &serde_yaml_ng::Value) -> J {
    match item["type"].as_str().unwrap_or_default() {
        "text" => json!("Probe"),
        "int" => json!(30),
        "bool" => json!(false),
        "date" => json!("2027-01-11"),
        "time" => json!("17:00:00"),
        "datetime" => json!("2027-01-11T16:00:00Z"),
        "ref" => json!(Uuid::now_v7()),
        "choice" => json!(item["options"][0].as_str().unwrap()),
        // One element of the declared item type (a type name, or an object's fields).
        "list" => match &item["items"] {
            serde_yaml_ng::Value::String(t) => {
                let mut one = serde_yaml_ng::Mapping::new();
                one.insert("type".into(), t.as_str().into());
                json!([sample(&serde_yaml_ng::Value::Mapping(one))])
            }
            serde_yaml_ng::Value::Sequence(fields) => json!([object(fields)]),
            other => panic!("a list without items: {item:?} ({other:?})"),
        },
        "inputs" => json!({}),
        other => panic!("undeclared input type {other:?}: {item:?}"),
    }
}

impl W {
    /// Status and raw text of a GET with `tok` (a CSV export is not JSON).
    async fn text_as(&self, path: &str, tok: &str) -> (StatusCode, String) {
        let req = Request::builder()
            .method("GET")
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .body(Body::empty())
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, String::from_utf8_lossy(&bytes).to_string())
    }

    /// Status and raw text of an answer (a body the handler's extractor refused is plain text).
    async fn raw(&self, method: &str, path: &str, body: &J) -> (StatusCode, String) {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.admin))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, String::from_utf8_lossy(&bytes).to_string())
    }
}

/// The body the handler refused before running (not a problem document of the module or the kernel).
fn refused_body(st: StatusCode, text: &str) -> bool {
    st.is_client_error() && serde_json::from_str::<J>(text).is_err()
}

/// `input:` of the module routes (`crates/server/routes.yaml`) is what the handler reads, so a form generated from it
/// sends what the route takes: the body's fields are exactly the declared names (an undeclared field is refused and
/// the refusal lists the body's fields), a body of every declared input with a value of its type is read, each
/// required input is required and no other is. Each item is well formed: a known type, options for a choice,
/// `only_if` over a declared choice and its options, `field` a field of the route's entity, `of` a declared command
/// with inputs.
#[tokio::test]
async fn route_inputs_are_what_the_handlers_read() {
    let Some(w) = world().await else { return };
    let m = manifest::tutoring();
    let reg: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(include_str!("../routes.yaml")).unwrap();
    let keys = [
        "name", "type", "required", "options", "only_if", "field", "of", "except", "items",
    ];
    let mut checked = 0;
    for r in reg["routes"].as_sequence().unwrap() {
        let Some(input) = r["input"].as_sequence() else {
            continue;
        };
        let (method, path) = (r["method"].as_str().unwrap(), r["path"].as_str().unwrap());
        let what = format!("{method} {path}");
        let entity = m
            .blueprint(r["entity"].as_str().unwrap())
            .unwrap_or_else(|| panic!("{what}: entity"));
        let names: Vec<&str> = input.iter().map(|i| i["name"].as_str().unwrap()).collect();
        for i in input {
            let n = i["name"].as_str().unwrap();
            for k in i.as_mapping().unwrap().keys() {
                assert!(keys.contains(&k.as_str().unwrap()), "{what} {n}: key {k:?}");
            }
            sample(i);
            if i["type"] == "choice" {
                assert!(
                    !i["options"].as_sequence().unwrap().is_empty(),
                    "{what} {n}"
                );
            }
            if let Some(f) = i["field"].as_str() {
                assert!(entity.field(f).is_some(), "{what} {n}: no field {f}");
            }
            if let Some(of) = i["of"].as_str() {
                let (e, c) = of.split_once('.').unwrap();
                let cmd = m.blueprint(e).and_then(|b| b.commands.get(c));
                assert!(
                    cmd.is_some_and(|c| !c.inputs.is_empty()),
                    "{what} {n}: {of}"
                );
                // `except` names inputs of that command (the route fills them itself).
                for x in i["except"].as_sequence().into_iter().flatten() {
                    assert!(
                        cmd.unwrap()
                            .inputs
                            .iter()
                            .any(|d| d.name == x.as_str().unwrap()),
                        "{what} {n}: except {x:?} is no input of {of}"
                    );
                }
            }
            assert!(
                i["except"].is_null() || i["type"] == "inputs",
                "{what} {n}: except goes with inputs"
            );
            assert!(
                i["items"].is_null() || i["type"] == "list",
                "{what} {n}: items go with a list"
            );
            // An object item: its fields are exactly what the handler reads in each element.
            if let Some(fields) = i["items"].as_sequence() {
                let mut extra = object(fields);
                extra["zz_undeclared"] = json!(1);
                let mut b: serde_json::Map<String, J> = input
                    .iter()
                    .map(|x| (x["name"].as_str().unwrap().to_string(), sample(x)))
                    .collect();
                b.insert(n.to_string(), json!([extra]));
                let p = r["path"]
                    .as_str()
                    .unwrap()
                    .replace("{id}", &Uuid::now_v7().to_string());
                let (st, text) = w
                    .raw(method, &format!("{p}?dry_run=true"), &J::Object(b))
                    .await;
                assert!(
                    refused_body(st, &text),
                    "{what} {n}: an undeclared item field was read: {st} {text}"
                );
                for f in fields {
                    let name = f["name"].as_str().unwrap();
                    assert!(text.contains(&format!("`{name}`")), "{what} {n}: {text}");
                }
            }
            for (other, vals) in i["only_if"].as_mapping().into_iter().flatten() {
                let o = input
                    .iter()
                    .find(|x| x["name"] == *other)
                    .unwrap_or_else(|| panic!("{what} {n}: only_if {other:?}"));
                for v in vals.as_sequence().unwrap() {
                    assert!(
                        o["options"].as_sequence().unwrap().contains(v),
                        "{what} {n}: only_if {v:?}"
                    );
                }
            }
        }
        let path = path.replace("{id}", &Uuid::now_v7().to_string());
        let url = if r["preview"].as_bool() == Some(true) {
            format!("{path}?dry_run=true")
        } else {
            path.clone()
        };
        let full: serde_json::Map<String, J> = input
            .iter()
            .map(|i| (i["name"].as_str().unwrap().to_string(), sample(i)))
            .collect();
        // Exactly the declared fields.
        let mut extra = full.clone();
        extra.insert("zz_undeclared".into(), json!(1));
        let (st, text) = w.raw(method, &url, &J::Object(extra)).await;
        assert!(
            refused_body(st, &text),
            "{what}: an undeclared field was read: {st} {text}"
        );
        // serde lists the body's fields: "expected one of `a`, `b`, `c`", "expected `a` or `b`" for two, "expected `a`"
        // for one.
        let expected = text
            .split("expected one of ")
            .nth(1)
            .or_else(|| text.split("expected ").nth(1))
            .unwrap_or_else(|| panic!("{what}: {text}"));
        let expected = expected.split(" at line ").next().unwrap_or(expected);
        let mut body_fields: Vec<&str> = expected
            .split(", ")
            .flat_map(|x| x.split("` or `"))
            .map(|x| x.trim().trim_matches('`'))
            .collect();
        let mut declared = names.clone();
        body_fields.sort();
        declared.sort();
        assert_eq!(
            body_fields, declared,
            "{what}: body fields and declared inputs"
        );
        // Every declared input, each with a value of its type, is read.
        let (st, text) = w.raw(method, &url, &J::Object(full.clone())).await;
        assert!(!refused_body(st, &text), "{what}: {st} {text}");
        // Required exactly where declared.
        for i in input {
            let n = i["name"].as_str().unwrap();
            let mut less = full.clone();
            less.remove(n);
            let (st, text) = w.raw(method, &url, &J::Object(less)).await;
            let required = i["required"].as_bool() == Some(true);
            assert_eq!(
                refused_body(st, &text),
                required,
                "{what}: without {n}: {st} {text}"
            );
        }
        checked += 1;
    }
    assert!(checked >= 5, "{checked} routes with inputs");
    w.done().await;
}

/// G50: the matching routes' declared inputs are the matchers' own declarations (`packs/<pack>/matching.yaml`), so
/// a form built from them sends what the module checks: a proposal takes `matcher` (a choice of the declared matchers),
/// each request field with its required flag, type and options, and optionally the party the proposal is for (the
/// matcher's `proposal.party`, a reference); an accept takes `matcher` alone. Every input fills the proposal field of
/// its name. (That the handler reads exactly these is `route_inputs_are_what_the_handlers_read`.)
#[test]
fn matching_inputs_are_the_matchers_request() {
    let m = manifest::tutoring();
    let reg: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(include_str!("../routes.yaml")).unwrap();
    let input = |path: &str| -> Vec<serde_yaml_ng::Value> {
        reg["routes"]
            .as_sequence()
            .unwrap()
            .iter()
            .find(|r| r["method"] == "POST" && r["path"] == path)
            .and_then(|r| r["input"].as_sequence().cloned())
            .unwrap_or_else(|| panic!("POST {path} declares no input"))
    };
    let ids: Vec<&str> = m.matching.matchers.iter().map(|x| x.id.as_str()).collect();
    let matcher_input = serde_yaml_ng::to_value(serde_json::json!(
        { "name": "matcher", "type": "choice", "required": true, "options": ids }
    ))
    .unwrap();
    assert_eq!(
        input("/v1/matching/proposals/{id}/accept"),
        vec![matcher_input.clone()]
    );
    let propose = input("/v1/matching/proposals");
    assert_eq!(propose[0], matcher_input);
    for x in &m.matching.matchers {
        let proposal = m.blueprint(&x.proposal.entity).unwrap();
        let mut want = vec![];
        for r in &x.request {
            let ty = match (&r.ty, r.options.is_empty()) {
                (manifest::FieldType::Uuid, _) => "ref",
                (manifest::FieldType::Text, false) => "choice",
                (manifest::FieldType::Text, true) => "text",
                (manifest::FieldType::Int, _) => "int",
                (manifest::FieldType::Date, _) => "date",
                (manifest::FieldType::Bool, _) => "bool",
                (other, _) => panic!("{}: request {} of type {other:?}", x.id, r.name),
            };
            want.push((r.name.clone(), ty, r.required, r.options.clone()));
        }
        want.push((x.proposal.party.clone(), "ref", false, vec![]));
        want.sort();
        let mut got: Vec<(String, &str, bool, Vec<String>)> = propose[1..]
            .iter()
            .map(|i| {
                let n = i["name"].as_str().unwrap().to_string();
                assert_eq!(
                    i["field"].as_str(),
                    Some(n.as_str()),
                    "{n}: the proposal field it fills"
                );
                assert!(
                    proposal.field(&n).is_some(),
                    "{n}: no field of {}",
                    proposal.entity
                );
                let opts = i["options"]
                    .as_sequence()
                    .map(|o| o.iter().map(|v| v.as_str().unwrap().to_string()).collect())
                    .unwrap_or_default();
                (
                    n,
                    i["type"].as_str().unwrap(),
                    i["required"].as_bool() == Some(true),
                    opts,
                )
            })
            .collect();
        got.sort();
        assert_eq!(got, want, "{}: the propose route's inputs", x.id);
    }
}

/// The codes a refusal answers (its own and every one in `errors`).
fn codes(j: &J) -> Vec<String> {
    let mut v = vec![j["code"].as_str().unwrap_or_default().to_string()];
    for e in j["errors"].as_array().into_iter().flatten() {
        v.push(e["code"].as_str().unwrap_or_default().to_string());
    }
    v
}

/// A refused joint move answers the move's refusal only: never the `record.stale` of the update that follows it.
fn no_stale(j: &J, what: &str) {
    assert!(
        !codes(j).iter().any(|c| c == "record.stale"),
        "a refused joint move also answered record.stale ({what}): {j}"
    );
}

fn mv(start: &str, end: &str) -> J {
    json!({ "inputs": { "starts_at": start, "ends_at": end, "reason": "schedule_change" } })
}

/// Step 8 follow-up: the conflict lookup reads at most `command.related_max` clashes per field, and rows that are
/// no clash never take a place on that page. With the limit at 2: two cancelled sessions in a room ahead of a live
/// one, and a joint session's two children ahead of a stranger in the room, used to fill the page and hide the live
/// clash (a double booking was accepted). Each refusal still names only what the caller may see.
#[tokio::test]
async fn rows_that_are_no_clash_never_fill_the_lookup_page() {
    let Some(w) = world_on(pack_with_config("command.related_max: 2")).await else {
        return;
    };
    let room = w.room(w.site_a, "Room 1").await;
    // Two sessions booked and cancelled (older ids), then a live one in the same room and slot.
    let (s1, e1) = ("2026-12-08T16:00:00Z", "2026-12-08T17:00:00Z");
    for _ in 0..2 {
        let who = w.people(w.site_a).await;
        let o = w
            .occ_ok(W::occ_body(w.site_a, who, Some(room), s1, e1))
            .await;
        let (st, j) = w
            .req(
                "POST",
                &format!(
                    "/v1/commands/occurrences/{}/cancel",
                    o["id"].as_str().unwrap()
                ),
                &w.admin.clone(),
                Some(json!({ "inputs": { "reason": "site_closed" } })),
            )
            .await;
        assert!(st.is_success(), "{j}");
    }
    let who = w.people(w.site_a).await;
    let live = w
        .occ_ok(W::occ_body(w.site_a, who, Some(room), s1, e1))
        .await;
    let who = w.people(w.site_a).await;
    let (st, j) = w
        .req(
            "POST",
            "/v1/occurrences",
            &w.admin.clone(),
            Some(W::occ_body(w.site_a, who, Some(room), s1, e1)),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::CONFLICT,
        "cancelled rows hid the live one: {j}"
    );
    assert_eq!(j["params"]["conflicts"][0]["id"], live["id"], "{j}");

    // A joint session with two children in a second room, a stranger booked in that room right after it. Moving
    // the session half an hour later overlaps the stranger: its children (at the old slot, same room) come first
    // in the lookup, and must not hide the stranger.
    let room2 = w.room(w.site_a, "Room 2").await;
    let (s2, e2) = ("2026-12-09T16:00:00Z", "2026-12-09T17:00:00Z");
    let (lead, pupil) = w.people(w.site_a).await;
    let mut p = W::occ_body(w.site_a, (lead, pupil), Some(room2), s2, e2);
    p["kind"] = json!("joint");
    let parent = w.occ_ok(p).await;
    let mut a = W::occ_body(w.site_a, (lead, pupil), Some(room2), s2, e2);
    a["parent_id"] = parent["id"].clone();
    w.occ_ok(a).await;
    let mut b = W::occ_body(w.site_a, w.people(w.site_a).await, Some(room2), s2, e2);
    b["parent_id"] = parent["id"].clone();
    w.occ_ok(b).await;
    let stranger = w
        .occ_ok(W::occ_body(
            w.site_a,
            w.people(w.site_a).await,
            Some(room2),
            "2026-12-09T17:00:00Z",
            "2026-12-09T18:00:00Z",
        ))
        .await;
    let before = w.stored().await;
    let (st, j) = w
        .req(
            "POST",
            &format!(
                "/v1/commands/occurrences/{}/move",
                parent["id"].as_str().unwrap()
            ),
            &w.admin.clone(),
            Some(mv("2026-12-09T16:30:00Z", "2026-12-09T17:30:00Z")),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT, "children hid the stranger: {j}");
    assert_eq!(j["code"], json!(CONFLICT));
    assert_eq!(j["params"]["conflicts"][0]["id"], stranger["id"], "{j}");
    assert_eq!(w.stored().await, before, "nothing moved");
    // The site-A coordinator sees all of it here; a stranger at site B is a count, never a name.
    let (tb, cb) = w.people(w.site_b).await;
    let hidden = w
        .occ_ok(W::occ_body(
            w.site_b,
            (tb, cb),
            None,
            "2026-12-10T16:00:00Z",
            "2026-12-10T17:00:00Z",
        ))
        .await;
    let (_, other) = w.people(w.site_a).await;
    let (st, j) = w
        .req(
            "POST",
            "/v1/occurrences",
            &w.coord_a.clone(),
            Some(W::occ_body(
                w.site_a,
                (tb, other),
                None,
                "2026-12-10T16:30:00Z",
                "2026-12-10T17:30:00Z",
            )),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT, "{j}");
    assert_eq!(
        (&j["params"]["conflicts"], &j["params"]["hidden"]),
        (&json!([]), &json!(1)),
        "a hidden clash is a count, never a name"
    );
    assert!(!j.to_string().contains(hidden["id"].as_str().unwrap()));
    w.done().await;
}

impl W {
    /// Records of the moved-session messages sent so far (after running what is due).
    async fn moved_messages(&self) -> Vec<Uuid> {
        self.ok("POST", "/test/timers/run", None).await;
        let j = self.ok("GET", "/test/messages", None).await;
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["template"] == "message.occurrence.moved")
            .map(|m| uuid(&m["record"]))
            .collect()
    }

    async fn get(&self, id: &J) -> J {
        self.ok(
            "GET",
            &format!("/v1/occurrences/{}", id.as_str().unwrap()),
            None,
        )
        .await
    }
}

/// Step 8 follow-up: a series edit that changes the slot of a joint session in the series moves it by the move
/// command, so each child is moved by its own move (guards, trail, a message to its people) and stays in the
/// group, instead of having the times copied to it silently. Without the move's inputs (a reason) the edit is the
/// command's own refusal and changes nothing; the preview answers the same and changes nothing; the session still
/// follows the series' rule afterwards.
#[tokio::test]
async fn a_series_edit_moves_a_joint_session_and_its_children_by_the_move_command() {
    let Some(w) = world().await else { return };
    let period = w.period().await;
    let (t1, c1) = w.people(w.site_a).await;
    let (st, s1) = w
        .req(
            "POST",
            "/v1/series",
            &w.admin.clone(),
            Some(W::series_body(
                w.site_a,
                period,
                (t1, c1),
                None,
                "2027-01-04T16:00:00Z",
            )),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{s1}");
    let series = s1["series"]["id"].clone();
    let first = s1["occurrences"][0]["id"].clone();
    // A joint session on Tuesday 5 January, keyed in the series, with one child per tutor.
    let (lead, pupil) = w.people(w.site_a).await;
    let (t2, c2) = w.people(w.site_a).await;
    let room = w.room(w.site_a, "Hall").await;
    let at = ("2027-01-05T16:00:00Z", "2027-01-05T17:00:00Z");
    // No route puts a joint session in a series yet (occurrence creates are module-only on the records edge):
    // the network coordinator's write through the kernel, with every check.
    let rec = kernel_api::Record::from([
        ("site_id".to_string(), Value::Uuid(w.site_a)),
        ("provider_id".to_string(), Value::Uuid(lead)),
        ("beneficiary_id".to_string(), Value::Uuid(pupil)),
        ("classroom_id".to_string(), Value::Uuid(room)),
        ("title".to_string(), Value::Text("Science day".into())),
        ("kind".to_string(), Value::Text("joint".into())),
        ("starts_at".to_string(), Value::Time(at.0.parse().unwrap())),
        ("ends_at".to_string(), Value::Time(at.1.parse().unwrap())),
        ("series_id".to_string(), Value::Uuid(uuid(&series))),
        (
            "original_start".to_string(),
            Value::Time(at.0.parse().unwrap()),
        ),
        ("time_zone".to_string(), Value::Text("Europe/Paris".into())),
    ]);
    let ctx = kernel_api::RequestCtx::user(w.tenant, ActorId(w.admin_id));
    let created = kernel_api::Records::create(w.s.kernel.as_ref(), &ctx, "occurrences", rec)
        .await
        .expect("joint session");
    let joint = match &created["id"] {
        Value::Uuid(u) => json!({ "id": u }),
        other => panic!("id {other:?}"),
    };
    let mut a = W::occ_body(w.site_a, (lead, pupil), Some(room), at.0, at.1);
    a["parent_id"] = joint["id"].clone();
    let a = w.occ_ok(a).await;
    let mut b = W::occ_body(w.site_a, (t2, c2), Some(room), at.0, at.1);
    b["parent_id"] = joint["id"].clone();
    let b = w.occ_ok(b).await;
    let edit = |dry: bool| {
        format!(
            "/v1/occurrences/{}/edit?dry_run={dry}",
            first.as_str().unwrap()
        )
    };
    let all = json!({ "scope": "all", "local_time": "18:00:00" });
    let (before, moved) = (w.stored().await, w.moved_messages().await);

    // No reason for the move: the move command's own refusal, preview and write alike, and nothing changes.
    for dry in [true, false] {
        let (st, j) = w
            .req("POST", &edit(dry), &w.admin.clone(), Some(all.clone()))
            .await;
        assert_eq!(
            (st, &j["code"]),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                &json!("command.input_required")
            ),
            "a joint session's move needs the move's reason (all, dry_run={dry}): {j}"
        );
        no_stale(&j, "all, no reason");
        assert_eq!(w.stored().await, before, "dry_run={dry}: nothing changed");
    }
    let mut with_reason = all.clone();
    with_reason["move_inputs"] = json!({ "reason": "schedule_change" });
    let (st, p) = w
        .req(
            "POST",
            &edit(true),
            &w.admin.clone(),
            Some(with_reason.clone()),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(w.stored().await, before, "a preview changes nothing");
    assert_eq!(w.moved_messages().await, moved, "a preview sends nothing");

    let (st, j) = w
        .req("POST", &edit(false), &w.admin.clone(), Some(with_reason))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let new = ("2027-01-05T17:00:00Z", "2027-01-05T18:00:00Z");
    for (who, id) in [("joint", &joint["id"]), ("a", &a["id"]), ("b", &b["id"])] {
        let o = w.get(id).await;
        assert_eq!(
            (o["starts_at"].as_str(), o["ends_at"].as_str()),
            (Some(new.0), Some(new.1)),
            "{who}: {o}"
        );
        if who != "joint" {
            assert_eq!(o["parent_id"], joint["id"], "{who} stays in its group");
        }
    }
    let o = w.get(&joint["id"]).await;
    assert_eq!(
        o["overridden"],
        json!(false),
        "the session still follows the rule: {o}"
    );
    assert_eq!(o["series_id"], series);
    // Each child was moved by its own move: its people are told about it, once per child record.
    let sent: Vec<Uuid> = w
        .moved_messages()
        .await
        .into_iter()
        .skip(moved.len())
        .collect();
    for c in [&a["id"], &b["id"]] {
        assert!(
            sent.contains(&uuid(c)),
            "no move message for child {c}: {sent:?}"
        );
    }

    // The group at a slot, each child still in it, and a move message per child since `since` messages.
    let group_at = |start: &'static str, end: &'static str, since: usize| {
        let w = &w;
        let (joint, a, b) = (joint.clone(), a.clone(), b.clone());
        async move {
            for (who, id) in [("joint", &joint["id"]), ("a", &a["id"]), ("b", &b["id"])] {
                let o = w.get(id).await;
                assert_eq!(
                    (o["starts_at"].as_str(), o["ends_at"].as_str()),
                    (Some(start), Some(end)),
                    "{who}: {o}"
                );
                if who != "joint" {
                    assert_eq!(o["parent_id"], joint["id"], "{who} stays in its group");
                }
            }
            let sent: Vec<Uuid> = w.moved_messages().await.into_iter().skip(since).collect();
            for c in [&a["id"], &b["id"]] {
                assert!(
                    sent.contains(&uuid(c)),
                    "no move message for child {c}: {sent:?}"
                );
            }
        }
    };

    // A stranger in the hall at 20:00 Paris on that Tuesday: moving the series there is the conflict, and only it.
    let stranger = w
        .occ_ok(W::occ_body(
            w.site_a,
            w.people(w.site_a).await,
            Some(room),
            "2027-01-05T19:00:00Z",
            "2027-01-05T20:00:00Z",
        ))
        .await;
    let into = json!({ "scope": "all", "local_time": "20:00:00",
                       "move_inputs": { "reason": "schedule_change" } });
    let before = w.stored().await;
    let (st, j) = w
        .req("POST", &edit(false), &w.admin.clone(), Some(into))
        .await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::CONFLICT, &json!(CONFLICT)),
        "{j}"
    );
    no_stale(&j, "all into a booked hall");
    assert!(
        j.to_string().contains(stranger["id"].as_str().unwrap()),
        "{j}"
    );
    assert_eq!(w.stored().await, before, "nothing changed");

    // "This and following" from the first Monday: the series splits, the session takes the new series' key and is
    // moved by the command, its children with it.
    let since = w.moved_messages().await.len();
    let following = json!({ "scope": "following", "local_time": "19:00:00",
                            "move_inputs": { "reason": "schedule_change" } });
    let (st, j) = w
        .req("POST", &edit(false), &w.admin.clone(), Some(following))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    group_at("2027-01-05T18:00:00Z", "2027-01-05T19:00:00Z", since).await;
    let o = w.get(&joint["id"]).await;
    assert_ne!(
        o["series_id"], series,
        "the session moved to the new series: {o}"
    );
    assert_eq!(o["overridden"], json!(false), "{o}");

    // "This" on the session itself: another day and a title, by the move command (the session leaves the rule) and
    // the title on the moved row; without the reason, the command's refusal and nothing changes.
    let this_edit = |dry: bool| {
        format!(
            "/v1/occurrences/{}/edit?dry_run={dry}",
            joint["id"].as_str().unwrap()
        )
    };
    let mut this = json!({ "scope": "this", "date": "2027-01-06", "title": "Science day, moved" });
    let before = w.stored().await;
    let (st, j) = w
        .req(
            "POST",
            &this_edit(false),
            &w.admin.clone(),
            Some(this.clone()),
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("command.input_required")
        ),
        "a joint session's move needs the move's reason (this): {j}"
    );
    no_stale(&j, "this, no reason");
    assert_eq!(w.stored().await, before, "nothing changed");
    this["move_inputs"] = json!({ "reason": "schedule_change" });
    let since = w.moved_messages().await.len();
    let (st, j) = w
        .req("POST", &this_edit(false), &w.admin.clone(), Some(this))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    group_at("2027-01-06T18:00:00Z", "2027-01-06T19:00:00Z", since).await;
    let o = w.get(&joint["id"]).await;
    assert_eq!(
        (&o["title"], &o["overridden"]),
        (&json!("Science day, moved"), &json!(true)),
        "{o}"
    );
    w.done().await;
}

/// `from_today` on a date column compares days: west of UTC, where the agency's day starts after midnight UTC, a pair that
/// starts today counts and yesterday's does not.
#[tokio::test]
async fn a_count_from_today_on_a_date_reads_the_agencys_day() {
    let count =
        "on: actor_id, where: { status: [active, paused] }, label: field.individual.pairs_provided";
    let m = pack_with(&[(
        "packs/tutoring/blueprints/individual.yaml",
        count,
        &format!("from_today: starts_on, {count}"),
    )]);
    let Some(w) = world_on(m).await else { return };
    let (t, child) = w.people(w.site_a).await;
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{t0}', '{}', 'tenant.time_zone', '\"America/New_York\"');
         INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id)
           VALUES ('{t0}', '{}', '{s}', 'Ann', 'Doe', 'tutor', '{t}')",
        Uuid::new_v4(),
        Uuid::now_v7(),
        t0 = w.tenant.0,
        s = w.site_a,
    ))
    .await;
    for day in ["2026-11-30", "2026-12-01"] {
        w.db.exec(&format!(
            "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, delivery_mode, provider_id,
               beneficiary_id, starts_on, status)
             VALUES ('{}', '{}', '{}', 'Pair', '{}', 'in_person', '{t}', '{child}', '{day}', 'active')",
            w.tenant.0,
            Uuid::now_v7(),
            w.site_a,
            Uuid::now_v7()
        ))
        .await;
    }
    let path = format!("/v1/records/individual?f.actor_id={t}");
    let (st, j) = w.req("GET", &path, &w.admin.clone(), None).await;
    assert_eq!(st, StatusCode::OK, "PAIRS FROM TODAY ON: {j}");
    let n = &j["items"][0]["pairs_provided"];
    assert_eq!(n, &json!(1), "PAIRS FROM TODAY ON: {j}");
}

/// Review round 2 (S5): the flag offers no scope on a row the caller may not edit, and the edit agrees. With a
/// policy (in memory, this test only) under which nobody may edit a cancelled session, the network
/// coordinator may still edit the series: the cancelled row's flag is empty, and a series-wide edit from it is
/// refused, a title-only "all" included (it would write nothing to the row itself).
#[tokio::test]
async fn no_scope_and_no_edit_from_a_row_the_caller_may_not_edit() {
    let anchor = "@id(\"coordinator-scope\")";
    let forbid = "@id(\"no-edit-cancelled\")\nforbid (principal, action == Action::\"edit\", resource is Occurrence)\nwhen { resource.status == \"cancelled\" };\n\n@id(\"coordinator-scope\")";
    let m = pack_with(&[("packs/tutoring/access/policies.cedar", anchor, forbid)]);
    let Some(w) = world_on(m).await else { return };
    let period = w.period().await;
    let (t1, c1) = w.people(w.site_a).await;
    let (st, s1) = w
        .req(
            "POST",
            "/v1/series",
            &w.admin.clone(),
            Some(W::series_body(
                w.site_a,
                period,
                (t1, c1),
                None,
                "2027-01-04T16:00:00Z",
            )),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{s1}");
    let occ = ids(&s1["occurrences"]);
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/occurrences/{}/edit", occ[3]),
            &w.admin.clone(),
            Some(json!({ "scope": "this", "cancel": { "reason": "site_closed" } })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let d = w.get(&json!(occ[3])).await;
    assert_eq!(
        d["can"]["occurrences.edit"],
        json!([]),
        "no scope on a row the caller may not edit: {d}"
    );
    let before = w.stored().await;
    for b in [
        json!({ "scope": "all", "title": "Renamed" }),
        json!({ "scope": "following", "title": "Renamed" }),
    ] {
        let (st, j) = w
            .req(
                "POST",
                &format!("/v1/occurrences/{}/edit?dry_run=true", occ[3]),
                &w.admin.clone(),
                Some(b.clone()),
            )
            .await;
        assert!(
            st.is_client_error(),
            "a series-wide edit from a row the caller may not edit was accepted ({b}): {st} {j}"
        );
    }
    assert_eq!(w.stored().await, before);
    // From a row they may edit, the same "all" passes.
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/occurrences/{}/edit?dry_run=true", occ[2]),
            &w.admin.clone(),
            Some(json!({ "scope": "all", "title": "Renamed" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.done().await;
}

/// Counts the transactions a kernel opens: a TCP proxy between the kernel's pool and Postgres that counts each
/// simple query starting with `BEGIN` the client sends (the kernel opens every unit of work with one, `db/tx.rs`).
/// Only this kernel's connections pass through it, and the count is exact the moment a request returns: nothing
/// other tests or other connections do reaches it, and no statistics have to be flushed first.
struct TxCounter {
    /// The app role's URL through the proxy.
    url: String,
    begins: Arc<std::sync::atomic::AtomicUsize>,
}

impl TxCounter {
    async fn start(app_url: &str) -> Self {
        let at = app_url.find('@').expect("user@host in the URL");
        let slash = at + app_url[at..].find('/').expect("/database in the URL");
        let upstream = app_url[at + 1..slash].to_string();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let begins = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = begins.clone();
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                let (upstream, counted) = (upstream.clone(), counted.clone());
                tokio::spawn(async move {
                    let Ok(server) = tokio::net::TcpStream::connect(&upstream).await else {
                        return;
                    };
                    // Every message is forwarded as it comes: no waiting to fill a segment.
                    let _ = (client.set_nodelay(true), server.set_nodelay(true));
                    let (mut cr, mut cw) = client.into_split();
                    let (mut sr, mut sw) = server.into_split();
                    tokio::spawn(async move {
                        let _ = tokio::io::copy(&mut sr, &mut cw).await;
                    });
                    let _ = Self::pump(&mut cr, &mut sw, &counted).await;
                });
            }
        });
        Self {
            url: format!("{}127.0.0.1:{port}{}", &app_url[..=at], &app_url[slash..]),
            begins,
        }
    }

    /// Forwards the client's messages, counting `BEGIN` queries: the untyped start-up messages first (an SSL or
    /// GSS request, then the start-up message), then typed ones (one type byte, a length, the body). Each message
    /// goes on in one write, on a socket that sends at once.
    async fn pump(
        r: &mut tokio::net::tcp::OwnedReadHalf,
        w: &mut tokio::net::tcp::OwnedWriteHalf,
        begins: &std::sync::atomic::AtomicUsize,
    ) -> std::io::Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut r = tokio::io::BufReader::with_capacity(64 * 1024, r);
        loop {
            let mut len = [0u8; 4];
            r.read_exact(&mut len).await?;
            let mut msg = len.to_vec();
            msg.resize((u32::from_be_bytes(len) as usize).max(4), 0);
            r.read_exact(&mut msg[4..]).await?;
            w.write_all(&msg).await?;
            let code = msg
                .get(4..8)
                .map(|c| u32::from_be_bytes(c.try_into().unwrap()));
            if !matches!(code, Some(80877103 | 80877104)) {
                break;
            }
        }
        loop {
            let mut head = [0u8; 5];
            r.read_exact(&mut head).await?;
            let n = u32::from_be_bytes(head[1..5].try_into().unwrap()) as usize;
            let mut msg = head.to_vec();
            msg.resize(1 + n.max(4), 0);
            r.read_exact(&mut msg[5..]).await?;
            if head[0] == b'Q' && msg.len() >= 10 && msg[5..10].eq_ignore_ascii_case(b"BEGIN") {
                begins.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            w.write_all(&msg).await?;
        }
    }

    fn count(&self) -> usize {
        self.begins.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// Planning perf (ps-9 follow-ups): the edit flags of a 200-row list over 50 series cost a fixed number of
/// transactions, not one or more per row or per series: the occurrences' flags in one read, the series read by id
/// in one, their flags in one, their periods in one, the retro days once per site, the create rule once. Measured
/// as the transactions the kernel opens for the one request (`TxCounter`: a proxy counting its `BEGIN`s).
#[tokio::test]
async fn a_200_row_list_reads_its_flags_in_a_fixed_number_of_transactions() {
    let Some((w, Some(tx))) = world_counting(manifest::tutoring(), true).await else {
        return;
    };
    // Two sites, each with its own period: two retro floors (site, period, zone) to compute, each once.
    let places = [
        (
            w.site_a,
            w.period_at(w.site_a).await,
            w.people(w.site_a).await,
        ),
        (
            w.site_b,
            w.period_at(w.site_b).await,
            w.people(w.site_b).await,
        ),
    ];
    for i in 0..50u32 {
        // Each series on Mondays in January at its own time (no two overlap): 4 sessions each.
        let start = chrono::DateTime::parse_from_rfc3339("2027-01-04T06:00:00Z").unwrap()
            + chrono::TimeDelta::minutes(15 * i64::from(i));
        let (site, period, who) = places[(i % 2) as usize];
        let mut b = W::series_body(site, period, who, None, &start.to_rfc3339());
        b["duration_minutes"] = json!(10);
        let (st, j) = w.req("POST", "/v1/series", &w.admin.clone(), Some(b)).await;
        assert_eq!(st, StatusCode::CREATED, "series {i}: {j}");
    }
    let before = tx.count();
    let (st, list) = w
        .req("GET", "/v1/occurrences?limit=200", &w.admin.clone(), None)
        .await;
    let spent = tx.count() - before;
    assert_eq!(st, StatusCode::OK, "{list}");
    let items = list["items"].as_array().unwrap();
    assert_eq!(items.len(), 200, "a 200-row list");
    let series: BTreeSet<&str> = items
        .iter()
        .filter_map(|o| o["series_id"].as_str())
        .collect();
    assert_eq!(series.len(), 50, "over 50 series");
    assert!(
        items
            .iter()
            .all(|o| o["can"]["occurrences.edit"] == json!(["this", "following", "all"])),
        "every future row offers every scope"
    );
    eprintln!("a 200-row list over 50 series: {spent} transactions");
    // The request's own reads (token, settings, list, flags) are a fixed few.
    assert!(
        spent <= 20,
        "the list's flags cost {spent} transactions for 50 series: not a fixed number"
    );
    w.done().await;
}

/// Planning perf review (MUST): the check that a series-wide edit starts from a row the caller may change is run and
/// rolled back on its own, never kept in the edit: an "all" title from a past row leaves that row exactly as it was
/// (same version, so a reader holding it is not told it went stale; same history, no update by the caller; same
/// title, since a past row does not follow the rule; same jobs and deliveries, no timer re-planned).
#[tokio::test]
async fn a_series_wide_edit_from_a_past_row_leaves_that_row_untouched() {
    let Some(w) = world().await else { return };
    let period = w.period().await;
    let (t1, c1) = w.people(w.site_a).await;
    let (st, s1) = w
        .req(
            "POST",
            "/v1/series",
            &w.admin.clone(),
            Some(W::series_body(
                w.site_a,
                period,
                (t1, c1),
                None,
                "2027-01-04T16:00:00Z",
            )),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{s1}");
    let occ = ids(&s1["occurrences"]);
    w.ok(
        "POST",
        "/test/clock",
        Some(json!({ "set": "2027-01-13T10:00:00Z" })),
    )
    .await;
    let history = |id: Uuid| {
        let w = &w;
        async move {
            w.ok("GET", &format!("/v1/history/occurrence/{id}"), None)
                .await["items"]
                .clone()
        }
    };
    let (row, trail) = (w.get(&json!(occ[0])).await, history(occ[0]).await);
    let ledger = w.ledger().await;
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/occurrences/{}/edit", occ[0]),
            &w.admin.clone(),
            Some(json!({ "scope": "all", "title": "Renamed" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert!(
        !ids(&j["items"]).contains(&occ[0]),
        "the past row is not among the changes: {j}"
    );
    let after = w.get(&json!(occ[0])).await;
    assert_eq!(
        (&after["version"], &after["title"]),
        (&row["version"], &row["title"]),
        "the starting row kept its version and title"
    );
    assert_eq!(
        history(occ[0]).await,
        trail,
        "no history entry for the starting row"
    );
    // The rows ahead are renamed: a title moves no timer and sends nothing, so jobs and deliveries stay as they were
    // too (a kept write of the starting row re-plans its timers).
    assert_eq!(
        w.ledger().await,
        ledger,
        "no job re-planned, no message queued"
    );
    assert_eq!(
        w.get(&json!(occ[2])).await["title"],
        json!("Renamed"),
        "rows ahead follow"
    );
    w.done().await;
}

/// Planning perf review (nit): `records_by_ids` reads a list of ids longer than a list page in pages of the list
/// maximum, in its one session, and an id the caller may not see is absent exactly like one that does not exist.
#[tokio::test]
async fn records_by_ids_pages_a_long_id_list_and_hides_what_the_caller_may_not_see() {
    let Some(w) = world().await else { return };
    let (pa, pb) = (w.period_at(w.site_a).await, w.period_at(w.site_b).await);
    let mk = |site: Uuid, period: Uuid| {
        let w = &w;
        async move {
            let who = w.people(site).await;
            let (st, j) = w
                .req(
                    "POST",
                    "/v1/series",
                    &w.admin.clone(),
                    Some(W::series_body(
                        site,
                        period,
                        who,
                        None,
                        "2027-01-04T16:00:00Z",
                    )),
                )
                .await;
            assert_eq!(st, StatusCode::CREATED, "{j}");
            uuid(&j["series"]["id"])
        }
    };
    let (seen, hidden) = (mk(w.site_a, pa).await, mk(w.site_b, pb).await);
    let max = usize::try_from(w.s.kernel.list_limits().1).unwrap();
    // More than one page of ids: unknown ones first, the visible and the hidden one in the second page.
    let mut ask: Vec<Uuid> = (0..max + 3).map(|_| Uuid::now_v7()).collect();
    ask.push(seen);
    ask.push(hidden);
    let coord = kernel_api::RequestCtx::user(w.tenant, ActorId(w.coord_a_id));
    let got: Vec<Uuid> =
        w.s.kernel
            .records_by_ids(&coord, "series", &ask)
            .await
            .expect("records by ids")
            .iter()
            .map(|r| match &r["id"] {
                Value::Uuid(u) => *u,
                other => panic!("id {other:?}"),
            })
            .collect();
    assert_eq!(
        got,
        vec![seen],
        "the visible series only, past the first page"
    );
    let admin = kernel_api::RequestCtx::user(w.tenant, ActorId(w.admin_id));
    let all =
        w.s.kernel
            .records_by_ids(&admin, "series", &ask)
            .await
            .expect("records by ids");
    assert_eq!(all.len(), 2, "the network coordinator sees both");
    w.done().await;
}

impl W {
    /// A joint session at site A in a new room, with one child per `kids` entry (site, people): (session, children).
    async fn joint_with(&self, kids: &[Uuid], at: (&str, &str)) -> (J, Vec<J>) {
        let room = self.room(self.site_a, "Hall").await;
        let lead = self.people(self.site_a).await;
        let mut p = W::occ_body(self.site_a, lead, Some(room), at.0, at.1);
        p["kind"] = json!("joint");
        let parent = self.occ_ok(p).await;
        let mut children = vec![];
        for site in kids {
            let who = self.people(*site).await;
            let mut c = W::occ_body(*site, who, Some(room), at.0, at.1);
            c["parent_id"] = parent["id"].clone();
            children.push(self.occ_ok(c).await);
        }
        (parent, children)
    }

    /// The network coordinator's write of `fields` on an occurrence through the kernel (the path flows and batches
    /// take; the records edge refuses occurrence writes as module-only).
    async fn kernel_update(
        &self,
        id: &J,
        version: i64,
        fields: &[(&str, Value)],
    ) -> Result<J, kernel_api::PortError> {
        let mut rec: kernel_api::Record = fields
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        rec.insert("version".into(), Value::Int(version));
        let ctx = kernel_api::RequestCtx::user(self.tenant, ActorId(self.admin_id));
        kernel_api::Records::update(
            self.s.kernel.as_ref(),
            &ctx,
            "occurrences",
            kernel_api::RecordId(uuid(id)),
            rec,
        )
        .await
        .map(|r| json!(r.get("version").map(|v| format!("{v:?}"))))
    }
}

fn refusal_code(r: &Result<J, kernel_api::PortError>) -> String {
    match r {
        Err(kernel_api::PortError::Refused(x) | kernel_api::PortError::Invalid(x)) => {
            x.code.clone()
        }
        other => format!("{other:?}"),
    }
}

/// Step 8 review: a child keeps its joint session's slot (a write of its times that keeps `parent_id` is refused
/// with `occurrence.not_in_group_slot`, a child created at another slot too), and leaving the group is a change of
/// what it occupies: a child that drops `parent_id` without moving is checked for conflicts like any write (it would
/// keep the room its siblings and the session hold). The series edit of a joint session, which moves the session and
/// its children together under this rule, is covered by
/// `a_series_edit_moves_a_joint_session_and_its_children_by_the_move_command` (ps-4).
#[tokio::test]
async fn a_child_keeps_its_group_slot_and_leaving_the_group_is_checked() {
    let Some(w) = world().await else { return };
    let at = ("2026-12-09T16:00:00Z", "2026-12-09T17:00:00Z");
    let (parent, kids) = w.joint_with(&[w.site_a, w.site_a], at).await;
    let b = &kids[1];
    let r = w
        .kernel_update(
            &b["id"],
            1,
            &[
                (
                    "starts_at",
                    Value::Time("2026-12-09T16:30:00Z".parse().unwrap()),
                ),
                (
                    "ends_at",
                    Value::Time("2026-12-09T17:30:00Z".parse().unwrap()),
                ),
            ],
        )
        .await;
    assert_eq!(refusal_code(&r), "occurrence.not_in_group_slot", "{r:?}");
    // Created at another slot, with the group named: refused the same way.
    let who = w.people(w.site_a).await;
    let mut c = W::occ_body(
        w.site_a,
        who,
        None,
        "2026-12-09T16:30:00Z",
        "2026-12-09T17:30:00Z",
    );
    c["parent_id"] = parent["id"].clone();
    let (st, j) = w
        .req("POST", "/v1/occurrences", &w.admin.clone(), Some(c))
        .await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("occurrence.not_in_group_slot")
        ),
        "{j}"
    );
    // Leaving the group in place: the room is then double-booked with the session and the sibling.
    let r = w
        .kernel_update(&b["id"], 1, &[("parent_id", Value::Null)])
        .await;
    assert_eq!(
        refusal_code(&r),
        CONFLICT,
        "a child left its group in place unchecked: {r:?}"
    );
    // The joint move still moves the group and its children together.
    let (st, j) = w
        .req(
            "POST",
            &format!(
                "/v1/commands/occurrences/{}/move",
                parent["id"].as_str().unwrap()
            ),
            &w.admin.clone(),
            Some(mv("2026-12-10T16:00:00Z", "2026-12-10T17:00:00Z")),
        )
        .await;
    assert!(st.is_success(), "{j}");
    for k in &kids {
        let o = w.get(&k["id"]).await;
        assert_eq!(
            (o["starts_at"].as_str(), o["parent_id"].clone()),
            (Some("2026-12-10T16:00:00Z"), parent["id"].clone()),
            "{o}"
        );
    }
    w.done().await;
}

/// Step 8 review: a cascade's `command.related_too_many` counts only the linked records the caller sees, so it never
/// tells how many they may not see. With the limit at 2, a site-A coordinator cancelling a joint session with two
/// visible children and one at site B gets the hidden-record refusal (as with one visible and one hidden child),
/// never "too many"; the network coordinator, who sees all three, gets "too many".
#[tokio::test]
async fn related_too_many_counts_only_what_the_caller_sees() {
    let Some(w) = world_on(pack_with_config("command.related_max: 2")).await else {
        return;
    };
    let cancel = |id: &J| format!("/v1/commands/occurrences/{}/cancel", id.as_str().unwrap());
    let why = json!({ "inputs": { "reason": "site_closed" } });
    let (p3, _) = w
        .joint_with(
            &[w.site_a, w.site_a, w.site_b],
            ("2026-12-09T16:00:00Z", "2026-12-09T17:00:00Z"),
        )
        .await;
    let (p2, _) = w
        .joint_with(
            &[w.site_a, w.site_b],
            ("2026-12-10T16:00:00Z", "2026-12-10T17:00:00Z"),
        )
        .await;
    let coord = w.coord_a.clone();
    let (st3, j3) = w
        .req("POST", &cancel(&p3["id"]), &coord, Some(why.clone()))
        .await;
    let (st2, j2) = w
        .req("POST", &cancel(&p2["id"]), &coord, Some(why.clone()))
        .await;
    assert_eq!(st2, StatusCode::CONFLICT, "{j2}");
    assert_eq!(j2["code"], json!("cascade.refused"), "{j2}");
    assert_eq!(
        (st3, &j3),
        (st2, &j2),
        "past the limit only with a hidden child: the hidden-record answer, not a count"
    );
    let (st, j) = w
        .req("POST", &cancel(&p3["id"]), &w.admin.clone(), Some(why))
        .await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::CONFLICT, &json!("command.related_too_many")),
        "{j}"
    );
    w.done().await;
}

/// Review of kernel#53 (SHOULD-1): a cascade reads only the linked records it acts on (the command's `from` states),
/// so records it leaves alone never count against the related-read limit. At limit 2: a joint session with two
/// planned children and a cancelled one at site B is cancelled by the site-A coordinator (the cancelled child, hidden
/// from them, is not read); one with two planned and five cancelled children is cancelled by anyone who may.
#[tokio::test]
async fn records_a_cascade_leaves_alone_never_fill_its_limit() {
    let Some(w) = world_on(pack_with_config("command.related_max: 2")).await else {
        return;
    };
    let cancel = |id: &J| format!("/v1/commands/occurrences/{}/cancel", id.as_str().unwrap());
    let why = json!({ "inputs": { "reason": "site_closed" } });
    let drop_kids = |kids: Vec<J>| {
        let w = &w;
        let why = why.clone();
        async move {
            for k in kids {
                let (st, j) = w
                    .req(
                        "POST",
                        &cancel(&k["id"]),
                        &w.admin.clone(),
                        Some(why.clone()),
                    )
                    .await;
                assert!(st.is_success(), "{j}");
            }
        }
    };
    // Two planned children at site A, a third (site B) cancelled.
    let (p1, kids) = w
        .joint_with(
            &[w.site_a, w.site_a, w.site_b],
            ("2026-12-09T16:00:00Z", "2026-12-09T17:00:00Z"),
        )
        .await;
    drop_kids(vec![kids[2].clone()]).await;
    let (st, j) = w
        .req(
            "POST",
            &cancel(&p1["id"]),
            &w.coord_a.clone(),
            Some(why.clone()),
        )
        .await;
    assert!(
        st.is_success(),
        "a hidden cancelled child the cascade leaves alone filled its limit: {st} {j}"
    );
    // Two planned children and five cancelled ones.
    let sites = [w.site_a; 7];
    let (p2, kids) = w
        .joint_with(&sites, ("2026-12-10T16:00:00Z", "2026-12-10T17:00:00Z"))
        .await;
    drop_kids(kids[2..].to_vec()).await;
    let (st, j) = w
        .req("POST", &cancel(&p2["id"]), &w.admin.clone(), Some(why))
        .await;
    assert!(
        st.is_success(),
        "cancelled children the cascade leaves alone filled its limit: {st} {j}"
    );
    for k in &kids[..2] {
        assert_eq!(
            w.get(&k["id"]).await["status"],
            json!("cancelled"),
            "the planned children follow"
        );
    }
    w.done().await;
}

/// Demo lane A1, U4: a network manager sees every session of the agency, its series, its participants and its
/// period, at every site, and changes none of them (planning stays with coordinators and providers). Read on the
/// module routes and, for participants, through the kernel's own list.
#[tokio::test]
async fn a_network_manager_sees_every_session_and_changes_none() {
    let Some(w) = world().await else { return };
    let manager = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(manager), w.site_a, "manager", &[])
        .await;
    let tok = w.s.auth.issue(w.tenant, ActorId(manager), 3600).unwrap();
    let period = w.period_at(w.site_b).await;
    let (tb, cb) = w.people(w.site_b).await;
    let mut body = W::series_body(w.site_b, period, (tb, cb), None, "2027-01-04T16:00:00Z");
    body["roster"] = json!([{ "party_id": cb, "role": "beneficiary" }]);
    let (st, s1) = w
        .req("POST", "/v1/series", &w.admin.clone(), Some(body))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{s1}");
    let at_b = ids(&s1["occurrences"]);
    let at_a = w
        .occ_ok(W::occ_body(
            w.site_a,
            w.people(w.site_a).await,
            None,
            "2026-12-08T16:00:00Z",
            "2026-12-08T17:00:00Z",
        ))
        .await;
    // Sessions at both sites, their series and period.
    let (st, list) = w.req("GET", "/v1/occurrences?limit=200", &tok, None).await;
    assert_eq!(st, StatusCode::OK, "{list}");
    let seen = ids(&list["items"]);
    for id in at_b.iter().chain([uuid(&at_a["id"])].iter()) {
        assert!(
            seen.contains(id),
            "the manager does not see session {id}: {list}"
        );
    }
    let (st, _) = w
        .req("GET", &format!("/v1/occurrences/{}", at_b[0]), &tok, None)
        .await;
    assert_eq!(st, StatusCode::OK);
    let (_, series) = w.req("GET", "/v1/series?limit=200", &tok, None).await;
    assert_eq!(
        ids(&series["items"]),
        vec![uuid(&s1["series"]["id"])],
        "{series}"
    );
    let (_, periods) = w.req("GET", "/v1/periods", &tok, None).await;
    assert!(ids(&periods["items"]).contains(&period), "{periods}");
    let ctx = kernel_api::RequestCtx::user(w.tenant, ActorId(manager));
    let parts = kernel_api::Records::list(
        w.s.kernel.as_ref(),
        &ctx,
        "participations",
        kernel_api::ListQuery::default().limit(50),
    )
    .await
    .expect("participations");
    assert_eq!(
        parts.len(),
        at_b.len(),
        "one participant per session of the series"
    );
    // Read-only: no series edit, no cancel, no new session.
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/occurrences/{}/edit", at_b[1]),
            &tok,
            Some(json!({ "scope": "this", "title": "Manager" })),
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::FORBIDDEN, &json!("access.forbidden")),
        "a manager edited a session: {st} {j}"
    );
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/commands/occurrences/{}/cancel", at_b[1]),
            &tok,
            Some(json!({ "inputs": { "reason": "site_closed" } })),
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::FORBIDDEN, &json!("access.forbidden")),
        "a manager cancelled a session: {st} {j}"
    );
    let (st, j) = w
        .req(
            "POST",
            "/v1/occurrences",
            &tok,
            Some(W::occ_body(
                w.site_a,
                (tb, cb),
                None,
                "2026-12-11T16:00:00Z",
                "2026-12-11T17:00:00Z",
            )),
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::FORBIDDEN, &json!("access.forbidden")),
        "a manager created a session: {st} {j}"
    );
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/series/{}/extend", s1["series"]["id"].as_str().unwrap()),
            &tok,
            Some(json!({ "until_on": "2027-01-20" })),
        )
        .await;
    // Moving the series' last day earlier writes the series only: refused without edit on it.
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::FORBIDDEN, &json!("access.forbidden")),
        "a manager changed a series: {st} {j}"
    );
    let (st, j) = w
        .req(
            "GET",
            &format!("/v1/records/occurrence/{}", at_b[1]),
            &tok,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // GA5: the row's flags say what the write would answer.
    let offered: Vec<_> = j["_can"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, on)| **on != json!(false))
        .collect();
    assert!(
        offered.is_empty(),
        "a manager's session row offers a change: {offered:?}"
    );
    // Another agency's manager sees none of it.
    let other = TenantId(Uuid::new_v4());
    w.db.add_tenant(other, true).await;
    let other_site = Uuid::new_v4();
    w.db.add_org(other, &[(other_site, None)]).await;
    let stranger = Uuid::new_v4();
    w.db.bootstrap_member(other, ActorId(stranger), other_site, "manager", &[])
        .await;
    let stok = w.s.auth.issue(other, ActorId(stranger), 3600).unwrap();
    let (_, list) = w.req("GET", "/v1/occurrences?limit=200", &stok, None).await;
    assert_eq!(
        list["items"],
        json!([]),
        "another agency's manager sees sessions: {list}"
    );
    w.done().await;
}

/// G17: periods are on the generic records edge for reading, so a form picks one from a period list query (a series'
/// period): every member of the agency reads its periods (`members-see-periods`, agency reference data), another
/// agency's are neither listed nor read (one answer for hidden and unknown), the list filters and sorts, and the
/// module's route (`POST /v1/periods`) still creates. Edge writes are tested with the holiday periods.
#[tokio::test]
async fn periods_are_read_on_the_records_edge() {
    let Some(w) = world().await else { return };
    let pa = w.period_at(w.site_a).await;
    let pb = w
        .ok(
            "POST",
            "/v1/periods",
            Some(json!({
                "org_unit_id": w.site_b, "kind": "term", "name": "Autumn term",
                "starts_on": "2026-09-01", "ends_on": "2026-12-18", "time_zone": "Europe/Paris", "closed_days": [],
            })),
        )
        .await;
    let pb = uuid(&pb["id"]);
    // Another agency, with a period of its own.
    let other = TenantId(Uuid::new_v4());
    w.db.add_tenant(other, true).await;
    let other_unit = Uuid::new_v4();
    w.db.add_org(other, &[(other_unit, None)]).await;
    let other_coord = Uuid::new_v4();
    w.db.bootstrap_member(
        other,
        ActorId(other_coord),
        other_unit,
        "coordinator",
        &[other_unit],
    )
    .await;
    let other_tok = w.s.auth.issue(other, ActorId(other_coord), 3600).unwrap();
    let (st, po) = w
        .req(
            "POST",
            "/v1/periods",
            &other_tok,
            Some(json!({
                "org_unit_id": other_unit, "kind": "school_year", "name": "2026-2027",
                "starts_on": "2026-09-01", "ends_on": "2027-06-30", "time_zone": "Europe/Paris", "closed_days": [],
            })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{po}");
    let po = uuid(&po["id"]);

    let coord = w.coord_a.clone();
    let (st, list) = w.req("GET", "/v1/records/period", &coord, None).await;
    assert_eq!(st, StatusCode::OK, "{list}");
    // The default sort is `starts_on`, then the term after the year (same start): both of this agency, in order.
    // A school year comes with its terms: they are listed beside it.
    let of = |list: &J, year: Uuid| -> Vec<Uuid> {
        let made = |r: &&J| r["school_year_id"] == json!(year);
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(made)
            .map(|r| uuid(&r["id"]))
            .collect()
    };
    let mut seen = ids(&list["items"]);
    seen.sort();
    let terms = of(&list, pa);
    assert_eq!(terms.len(), 3, "{list}");
    let mut want = [vec![pa, pb], terms].concat();
    want.sort();
    assert_eq!(
        seen, want,
        "G17: a member lists their agency's periods, never another's: {list}"
    );
    let (_, theirs) = w.req("GET", "/v1/records/period", &other_tok, None).await;
    let mut want = [vec![po], of(&theirs, po)].concat();
    want.sort();
    let mut seen = ids(&theirs["items"]);
    seen.sort();
    assert_eq!(
        (seen, want.len()),
        (want.clone(), 4),
        "G17: the other agency lists its own period only: {theirs}"
    );
    // Filters and sort of the list contract: a picker narrows to a unit and a kind. The unit is a ref, so the
    // filter names a unit the caller sees (the admin); the coordinator's filter on a unit out of scope finds nothing.
    let q = format!(
        "/v1/records/period?f.org_unit_id={}&f.kind=term&sort=-ends_on",
        w.site_b
    );
    let (st, f) = w.req("GET", &q, &w.admin.clone(), None).await;
    assert_eq!((st, ids(&f["items"])), (StatusCode::OK, vec![pb]), "{f}");
    let (st, f) = w.req("GET", &q, &coord, None).await;
    assert_eq!((st, ids(&f["items"])), (StatusCode::OK, vec![]), "{f}");
    let (st, d) = w
        .req("GET", &format!("/v1/records/period/{pa}"), &coord, None)
        .await;
    assert_eq!(
        (st, &d["name"]),
        (StatusCode::OK, &json!("2026-2027")),
        "{d}"
    );
    // Another agency's period answers like one that does not exist.
    let (st_h, j_h) = w
        .req("GET", &format!("/v1/records/period/{po}"), &coord, None)
        .await;
    let (st_u, j_u) = w
        .req(
            "GET",
            &format!("/v1/records/period/{}", Uuid::now_v7()),
            &coord,
            None,
        )
        .await;
    assert_eq!(
        (st_h, &j_h),
        (st_u, &j_u),
        "G17: another agency's period answers as unknown"
    );
    assert_eq!(st_h, StatusCode::NOT_FOUND);
    // The series form's period is one of the listed ones.
    let who = w.people(w.site_a).await;
    let (st, j) = w
        .req(
            "POST",
            "/v1/series",
            &coord,
            Some(W::series_body(
                w.site_a,
                pa,
                who,
                None,
                "2027-01-04T16:00:00Z",
            )),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "a series in a listed period: {j}");
    w.done().await;
}

/// Demo lane A1, U5: series are on the generic records edge for reads (list, detail, flags), so the planning UI lists
/// and shows them, while creates and plain updates stay the module's (they generate and re-key occurrences): the edge
/// refuses both as module-only. A site-A coordinator lists site-A series only, and a site-B series answers like one
/// that does not exist.
#[tokio::test]
async fn series_are_read_on_the_records_edge_and_written_by_the_module() {
    let Some(w) = world().await else { return };
    let mk = |site: Uuid| {
        let w = &w;
        async move {
            let period = w.period_at(site).await;
            let who = w.people(site).await;
            let (st, j) = w
                .req(
                    "POST",
                    "/v1/series",
                    &w.admin.clone(),
                    Some(W::series_body(
                        site,
                        period,
                        who,
                        None,
                        "2027-01-04T16:00:00Z",
                    )),
                )
                .await;
            assert_eq!(st, StatusCode::CREATED, "{j}");
            (uuid(&j["series"]["id"]), period, who)
        }
    };
    let (sa, pa, who) = mk(w.site_a).await;
    let (sb, _, _) = mk(w.site_b).await;
    let coord = w.coord_a.clone();
    let (st, list) = w.req("GET", "/v1/records/series", &coord, None).await;
    assert_eq!(st, StatusCode::OK, "{list}");
    assert_eq!(
        ids(&list["items"]),
        vec![sa],
        "site A's series only: {list}"
    );
    assert_eq!(
        list["items"][0]["rrule"],
        json!("FREQ=WEEKLY;BYDAY=MO"),
        "{list}"
    );
    let (st, d) = w
        .req("GET", &format!("/v1/records/series/{sa}"), &coord, None)
        .await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(d["until_on"], json!("2027-01-31"), "{d}");
    let (st_h, j_h) = w
        .req("GET", &format!("/v1/records/series/{sb}"), &coord, None)
        .await;
    let (st_u, j_u) = w
        .req(
            "GET",
            &format!("/v1/records/series/{}", Uuid::now_v7()),
            &coord,
            None,
        )
        .await;
    assert_eq!(
        (st_h, &j_h),
        (st_u, &j_u),
        "hidden and unknown answer alike"
    );
    assert_eq!(st_h, StatusCode::NOT_FOUND);
    // Writes stay the module's: the edge refuses a create and a plain update as module-only.
    let body = json!({ "site_id": w.site_a, "provider_id": who.0, "beneficiary_id": who.1, "period_id": pa,
                       "title": "Edge", "starts_at": "2027-01-05T16:00:00Z", "time_zone": "Europe/Paris",
                       "rrule": "FREQ=WEEKLY", "duration_minutes": 60, "horizon_end": "2027-06-30T00:00:00Z" });
    let (st, j) = w
        .req("POST", "/v1/records/series", &w.admin.clone(), Some(body))
        .await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("record.module_only")
        ),
        "{j}"
    );
    let (st, j) = w
        .req(
            "PATCH",
            &format!("/v1/records/series/{sa}"),
            &w.admin.clone(),
            Some(json!({ "title": "Edge", "version": 1 })),
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("record.module_only")
        ),
        "{j}"
    );
    w.done().await;
}

/// Review of kernel#64: every reader gets exactly their series on the records edge, and the row's `edit` flag means
/// "may change it through the module's routes" (the edge itself refuses a plain update as module-only, and its
/// list offers no create). Site-A coordinator: site A's series, `edit` on, which the module's extend accepts; a
/// filter on a site-B beneficiary finds nothing (total 0), as do the count and the export. Tutor: their own
/// series, `edit` off. Parent: their child's series. Manager: every series, `edit` off.
#[tokio::test]
async fn series_on_the_records_edge_answer_each_reader() {
    let Some(w) = world().await else { return };
    let tutor_a = w
        .ok(
            "POST",
            "/test/scenarios/provider_ready",
            Some(json!({ "site": w.site_a })),
        )
        .await;
    let family_a = w
        .ok(
            "POST",
            "/test/scenarios/family_with_child",
            Some(json!({ "site": w.site_a })),
        )
        .await;
    let (ta, ca, pa) = (
        uuid(&tutor_a["tutor"]),
        uuid(&family_a["child"]),
        uuid(&family_a["parent"]),
    );
    let period_a = w.period_at(w.site_a).await;
    let (st, s_a) = w
        .req(
            "POST",
            "/v1/series",
            &w.admin.clone(),
            Some(W::series_body(
                w.site_a,
                period_a,
                (ta, ca),
                None,
                "2027-01-04T16:00:00Z",
            )),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{s_a}");
    let period_b = w.period_at(w.site_b).await;
    let (tb, cb) = w.people(w.site_b).await;
    let (st, s_b) = w
        .req(
            "POST",
            "/v1/series",
            &w.admin.clone(),
            Some(W::series_body(
                w.site_b,
                period_b,
                (tb, cb),
                None,
                "2027-01-04T16:00:00Z",
            )),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{s_b}");
    let (sa, sb) = (uuid(&s_a["series"]["id"]), uuid(&s_b["series"]["id"]));
    let manager = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(manager), w.site_a, "manager", &[])
        .await;
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let list = |t: String| {
        let w = &w;
        async move {
            let (st, j) = w.req("GET", "/v1/records/series", &t, None).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j
        }
    };
    let edits = |j: &J| -> Vec<(Uuid, J)> {
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| (uuid(&r["id"]), r["_can"]["edit"].clone()))
            .collect()
    };
    let coord = w.coord_a.clone();
    let j = list(coord.clone()).await;
    assert_eq!(
        edits(&j),
        vec![(sa, json!(true))],
        "site-A coordinator: {j}"
    );
    assert_eq!(
        j["can"]["create"],
        json!(false),
        "the edge offers no series create: {j}"
    );
    // `edit` on means the module's routes accept the change: a preview of the extension passes.
    let (st, p) = w
        .req(
            "POST",
            &format!("/v1/series/{sa}/extend?dry_run=true"),
            &coord,
            Some(json!({ "until_on": "2027-02-28" })),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "the edit flag promised a change the module refuses: {p}"
    );
    assert_eq!(
        edits(&list(tok(ta)).await),
        vec![(sa, json!(false))],
        "the tutor's own series"
    );
    assert_eq!(
        edits(&list(tok(pa)).await),
        vec![(sa, json!(false))],
        "the parent's child's series"
    );
    let all: BTreeMap<Uuid, J> = edits(&list(tok(manager)).await).into_iter().collect();
    let want: BTreeMap<Uuid, J> = [(sa, json!(false)), (sb, json!(false))]
        .into_iter()
        .collect();
    assert_eq!(all, want, "a manager sees every series and changes none");
    // A site-B beneficiary in a filter finds nothing for the site-A coordinator; count and export agree.
    let (_, j) = w
        .req(
            "GET",
            &format!("/v1/records/series?f.beneficiary_id={cb}"),
            &coord,
            None,
        )
        .await;
    assert_eq!((&j["items"], &j["total"]), (&json!([]), &json!(0)), "{j}");
    let (_, j) = w
        .req(
            "GET",
            &format!("/v1/records/series?f.beneficiary_id={ca}"),
            &coord,
            None,
        )
        .await;
    assert_eq!(j["total"], json!(1), "{j}");
    let (st, j) = w
        .req("GET", "/v1/records/series/count?by=status", &coord, None)
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        (&j["total"], &j["by"]["status"]["active"]),
        (&json!(1), &json!(1)),
        "{j}"
    );
    let (st, csv) = w
        .raw("GET", "/v1/records/series/export.csv", &json!(null))
        .await;
    assert_eq!(st, StatusCode::OK, "{csv}");
    assert!(
        csv.contains(&sa.to_string()) && csv.contains(&sb.to_string()),
        "the network coordinator's export: {csv}"
    );
    let req = Request::builder()
        .method("GET")
        .uri("/v1/records/series/export.csv")
        .header("authorization", format!("Bearer {coord}"))
        .body(Body::empty())
        .unwrap();
    let resp = app(w.s.clone()).oneshot(req).await.unwrap();
    let text =
        String::from_utf8_lossy(&resp.into_body().collect().await.unwrap().to_bytes()).to_string();
    assert!(
        text.contains(&sa.to_string()) && !text.contains(&sb.to_string()),
        "the site-A coordinator's export holds site A's series only: {text}"
    );
    w.done().await;
}

/// Demo lane A1, U8: participants are on the generic records edge for reads. The edge creates none and writes no
/// presence (presence comes from the join webhooks, GA6; its attendance writes are a1-4's test). Every reader gets
/// exactly their rows: site-A coordinator (site A's), tutor (every participant of the sessions they deliver, G18),
/// learner (their own), parent, remote coordinator and another agency (none), manager (every site); a filter on a
/// site-B session, the count and the export stay scoped. The staff note is internal: staff read it, a learner
/// reading their own row reads their attendance and absence reason, never the note. The attendance rules hold for
/// every writer (through the kernel).
#[tokio::test]
async fn participants_are_read_on_the_records_edge_and_attendance_rules_hold() {
    let Some(w) = world().await else { return };
    let tutor = w
        .ok(
            "POST",
            "/test/scenarios/provider_ready",
            Some(json!({ "site": w.site_a })),
        )
        .await;
    let family = w
        .ok(
            "POST",
            "/test/scenarios/family_with_child",
            Some(json!({ "site": w.site_a })),
        )
        .await;
    let (ta, child, parent) = (
        uuid(&tutor["tutor"]),
        uuid(&family["child"]),
        uuid(&family["parent"]),
    );
    let period_a = w.period_at(w.site_a).await;
    let mut b = W::series_body(
        w.site_a,
        period_a,
        (ta, child),
        None,
        "2027-01-04T16:00:00Z",
    );
    b["roster"] = json!([{ "party_id": child, "role": "beneficiary" }, { "party_id": ta, "role": "provider" }]);
    let (st, j) = w.req("POST", "/v1/series", &w.admin.clone(), Some(b)).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let occ_a = ids(&j["occurrences"]);
    let period_b = w.period_at(w.site_b).await;
    let (tb, cb) = w.people(w.site_b).await;
    let mut b = W::series_body(w.site_b, period_b, (tb, cb), None, "2027-01-04T16:00:00Z");
    b["roster"] = json!([{ "party_id": cb, "role": "beneficiary" }]);
    let (st, j) = w.req("POST", "/v1/series", &w.admin.clone(), Some(b)).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let occ_b = ids(&j["occurrences"]);
    let coord = w.coord_a.clone();
    let get = |path: String, t: String| {
        let w = &w;
        async move {
            let (st, j) = w.req("GET", &path, &t, None).await;
            assert_eq!(st, StatusCode::OK, "{path}: {j}");
            j
        }
    };
    let parts_of = |occ: Uuid, t: String| {
        get(
            format!("/v1/records/participation?f.occurrence_id={occ}"),
            t,
        )
    };
    let j = parts_of(occ_a[0], coord.clone()).await;
    assert_eq!(j["total"], json!(2), "the session's two participants: {j}");
    assert_eq!(
        j["can"]["create"],
        json!(false),
        "the edge offers no participant create: {j}"
    );
    let row = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["party_id"] == json!(child))
        .cloned()
        .expect("the child's row");
    // The coordinator's edit flag is the attendance write the edge honours (a1-4).
    assert_eq!(row["_can"]["edit"], json!(true), "{row}");
    let path = format!("/v1/records/participation/{}", row["id"].as_str().unwrap());
    // The edge writes no presence and creates no participant.
    let (st, j) = w
        .req(
            "PATCH",
            &path,
            &coord,
            Some(json!({ "joined_at": "2027-01-04T16:00:00Z", "version": 1 })),
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("field.not_updatable")
        ),
        "presence written on the edge: {j}"
    );
    let (st, j) = w
        .req(
            "POST",
            "/v1/records/participation",
            &w.admin.clone(),
            Some(json!({ "occurrence_id": occ_a[1], "site_id": w.site_a, "party_id": Uuid::now_v7(), "role": "beneficiary" })),
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("record.module_only")
        ),
        "{j}"
    );
    // The attendance rules, through the kernel (the path modules and flows take).
    let r = w
        .participation_update(
            &row["id"],
            1,
            &[("attendance", Value::Text("absent_unexcused".into()))],
        )
        .await;
    assert_eq!(
        refusal_code(&r),
        "participation.absence_reason_required",
        "an absence without its reason: {r:?}"
    );
    let r = w
        .participation_update(
            &row["id"],
            1,
            &[
                ("attendance", Value::Text("present".into())),
                ("absence_reason", Value::Text("illness".into())),
            ],
        )
        .await;
    assert_eq!(
        refusal_code(&r),
        "participation.reason_without_absence",
        "a reason without an absence: {r:?}"
    );
    let r = w
        .participation_update(
            &row["id"],
            1,
            &[
                ("attendance", Value::Text("absent_excused".into())),
                ("absence_reason", Value::Text("illness".into())),
                ("attendance_note", Value::Text("Staff only".into())),
            ],
        )
        .await;
    assert!(r.is_ok(), "an absence with its reason: {r:?}");
    // The staff note: staff read it, the learner does not; the learner reads their attendance and reason.
    let d = get(path.clone(), coord.clone()).await;
    assert_eq!(d["attendance_note"], json!("Staff only"), "{d}");
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let mine = get("/v1/records/participation".into(), tok(child)).await;
    let rows = mine["items"].as_array().unwrap();
    assert!(
        !rows.is_empty() && rows.iter().all(|r| r["party_id"] == json!(child)),
        "the learner's own rows: {mine}"
    );
    let own = rows
        .iter()
        .find(|r| r["id"] == row["id"])
        .expect("the noted row");
    assert_eq!(
        (&own["attendance"], &own["absence_reason"]),
        (&json!("absent_excused"), &json!("illness")),
        "{own}"
    );
    assert_eq!(
        own["attendance_note"],
        J::Null,
        "a learner reads the staff note: {own}"
    );
    // Each reader's rows.
    // The tutor: every participant of the sessions they deliver (G18), the child included, and nothing else.
    let tutor_rows = get("/v1/records/participation".into(), tok(ta)).await;
    let tr = tutor_rows["items"].as_array().unwrap();
    assert!(
        tr.iter().any(|r| r["party_id"] == json!(child))
            && tr
                .iter()
                .all(|r| occ_a.iter().any(|o| r["occurrence_id"] == json!(o))),
        "the tutor's sessions' participants: {tutor_rows}"
    );
    assert_eq!(tutor_rows["total"], json!(2 * occ_a.len()), "{tutor_rows}");
    assert_eq!(
        get("/v1/records/participation".into(), tok(parent)).await["total"],
        json!(0),
        "a parent"
    );
    let remote = Uuid::new_v4();
    w.db.bootstrap_member(
        w.tenant,
        ActorId(remote),
        w.site_a,
        "remote_coordinator",
        &[w.site_a],
    )
    .await;
    assert_eq!(
        get("/v1/records/participation".into(), tok(remote)).await["total"],
        json!(0),
        "a remote coordinator"
    );
    let manager = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(manager), w.site_a, "manager", &[])
        .await;
    assert_eq!(
        parts_of(occ_b[0], tok(manager)).await["total"],
        json!(1),
        "a manager reads site B"
    );
    let other = TenantId(Uuid::new_v4());
    w.db.add_tenant(other, true).await;
    let other_site = Uuid::new_v4();
    w.db.add_org(other, &[(other_site, None)]).await;
    let stranger = Uuid::new_v4();
    w.db.bootstrap_member(
        other,
        ActorId(stranger),
        other_site,
        "coordinator",
        &[other_site],
    )
    .await;
    let stok = w.s.auth.issue(other, ActorId(stranger), 3600).unwrap();
    assert_eq!(
        get("/v1/records/participation".into(), stok).await["total"],
        json!(0),
        "another agency"
    );
    // Scoped for the site-A coordinator: a site-B session finds nothing; count and export hold site A's rows only.
    assert_eq!(
        parts_of(occ_b[0], coord.clone()).await["total"],
        json!(0),
        "a site-B session"
    );
    let all_a = get("/v1/records/participation".into(), coord.clone()).await["total"].clone();
    let count = get(
        "/v1/records/participation/count?by=attendance".into(),
        coord.clone(),
    )
    .await;
    assert_eq!(count["total"], all_a, "{count}");
    assert_eq!(
        count["by"]["attendance"]["absent_excused"],
        json!(1),
        "{count}"
    );
    let req = Request::builder()
        .method("GET")
        .uri("/v1/records/participation/export.csv")
        .header("authorization", format!("Bearer {coord}"))
        .body(Body::empty())
        .unwrap();
    let resp = app(w.s.clone()).oneshot(req).await.unwrap();
    let csv =
        String::from_utf8_lossy(&resp.into_body().collect().await.unwrap().to_bytes()).to_string();
    let hidden = parts_of(occ_b[0], w.admin.clone()).await["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        csv.contains(row["id"].as_str().unwrap()) && !csv.contains(&hidden),
        "the site-A coordinator's export: {csv}"
    );
    // A site-B participant is hidden like a missing one.
    let (st_h, j_h) = w
        .req(
            "GET",
            &format!("/v1/records/participation/{hidden}"),
            &coord,
            None,
        )
        .await;
    let (st_u, j_u) = w
        .req(
            "GET",
            &format!("/v1/records/participation/{}", Uuid::now_v7()),
            &coord,
            None,
        )
        .await;
    assert_eq!(
        (st_h, &j_h),
        (st_u, &j_u),
        "hidden and unknown answer alike"
    );
    assert_eq!(st_h, StatusCode::NOT_FOUND);
    w.done().await;
}

/// KD3: D12, G51 and G60. An occurrence's back-office details go through the module's create and edit: a meeting's
/// type (on a meeting only, fixed at creation), audience, places, the reference ids and a field event's budget, whose
/// total is computed (cents: other costs plus FTE hundredths × unit cost ÷ 100). A field event and a collective
/// meeting need an organiser (each a participation with role `organiser`, its head count the participations). An
/// edit of details alone writes them, one-off or series, its slot and override untouched; never on "following" or
/// "all". The delivery mode is the pair's where there is one (another mode refused, another agency's pair unknown),
/// the creator's otherwise (in person by default); a series gives its mode to every occurrence, extensions included,
/// and keeps it.
#[tokio::test]
async fn occurrence_details_organisers_and_delivery_mode() {
    let Some(w) = world().await else { return };
    let (ta, child) = w.people(w.site_a).await;
    let (org1, org2) = w.people(w.site_a).await;
    // Each create on a day of its own (one provider and pupil: the same slot would clash).
    let day = std::cell::Cell::new(0);
    let event = |extra: J| {
        day.set(day.get() + 1);
        let d = 1 + day.get();
        let mut b = W::occ_body(
            w.site_a,
            (ta, child),
            None,
            &format!("2027-03-{d:02}T09:00:00Z"),
            &format!("2027-03-{d:02}T12:00:00Z"),
        );
        for (k, v) in extra.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    let post = |b: J| {
        let w = &w;
        async move {
            w.req("POST", "/v1/occurrences", &w.admin.clone(), Some(b))
                .await
        }
    };
    let code = |j: &J| j["code"].as_str().unwrap_or_default().to_string();
    // G51: a field event, and a collective meeting, need an organiser; an information meeting does not.
    let (st, j) = post(event(json!({ "kind": "field_event" }))).await;
    assert_eq!(
        (st, code(&j), &j["params"]["field"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "occurrence.organiser_required".into(),
            &json!("organisers")
        ),
        "a field event needs an organiser: {j}"
    );
    let (st, j) = post(event(
        json!({ "kind": "meeting", "meeting_type": "collective" }),
    ))
    .await;
    assert_eq!(code(&j), "occurrence.organiser_required", "{st} {j}");
    let info = w
        .occ_ok(event(
            json!({ "kind": "meeting", "meeting_type": "information", "audience": "guardians", "max_participants": 40 }),
        ))
        .await;
    // A meeting type is a meeting's.
    let (st, j) = post(event(json!({ "meeting_type": "welcome" }))).await;
    assert_eq!(
        (st, code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "occurrence.meeting_type_not_meeting".into()
        ),
        "a meeting type is a meeting's: {j}"
    );
    // An organiser is a member of the agency the creator sees: an unknown id and another agency's member alike.
    let stranger_agency = TenantId(Uuid::new_v4());
    w.db.add_tenant(stranger_agency, true).await;
    let elsewhere_site = Uuid::new_v4();
    w.db.add_org(stranger_agency, &[(elsewhere_site, None)])
        .await;
    let outsider = Uuid::new_v4();
    w.db.bootstrap_member(
        stranger_agency,
        ActorId(outsider),
        elsewhere_site,
        "tutor",
        &[],
    )
    .await;
    let (st_o, j_o) = post(event(
        json!({ "kind": "field_event", "organisers": [outsider] }),
    ))
    .await;
    let (st_u, j_u) = post(event(
        json!({ "kind": "field_event", "organisers": [Uuid::now_v7()] }),
    ))
    .await;
    assert_eq!(
        (st_u, code(&j_u)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "occurrence.organiser_not_a_member".into()
        ),
        "an unknown organiser: {j_u}"
    );
    assert_eq!(
        (st_o, &j_o["code"]),
        (st_u, &j_u["code"]),
        "another agency's member"
    );
    // ... and a member of this agency the creator does not see (a site-B tutor, for the site-A coordinator).
    let (tb, _) = w.people(w.site_b).await;
    let b = event(json!({ "kind": "field_event", "organisers": [tb] }));
    let (st_h, j_h) = w
        .req("POST", "/v1/occurrences", &w.coord_a.clone(), Some(b))
        .await;
    assert_eq!(
        (st_h, &j_h["code"]),
        (st_u, &j_u["code"]),
        "a member the creator does not see: {j_h}"
    );
    // Reference items of the agency (theme, event type, activity) and one of another agency.
    let item = |tenant: Uuid, kind: &str| {
        let (w, kind) = (&w, kind.to_string());
        async move {
            let id = Uuid::now_v7();
            w.db.exec(&format!(
                "INSERT INTO ref_items (tenant_id, id, kind, code, label, status)
                 VALUES ('{tenant}', '{id}', '{kind}', '{kind}-{id}', 'Item {kind}', 'active')"
            ))
            .await;
            id
        }
    };
    let (theme, etype, activity) = (
        item(w.tenant.0, "theme").await,
        item(w.tenant.0, "event_type").await,
        item(w.tenant.0, "activity").await,
    );
    // A reference of the wrong kind, and another agency's item (like an unknown one), are refused.
    let (st, j) = post(event(json!({ "theme_id": activity }))).await;
    assert_eq!(
        (st, code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "occurrence.reference_kind".into()
        ),
        "an activity as a theme: {j}"
    );
    // ... for every reference: a sport as an event type, a theme as an activity.
    let sport = item(w.tenant.0, "sport").await;
    for (field, wrong) in [("event_type_id", sport), ("activity_id", theme)] {
        let (st, j) = post(event(json!({ field: wrong }))).await;
        assert_eq!(
            (st, code(&j)),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                "occurrence.reference_kind".into()
            ),
            "a wrong kind as {field}: {j}"
        );
    }
    // An archived item is refused where it is set (sessions that had it keep it).
    for (field, kind) in [
        ("theme_id", "theme"),
        ("event_type_id", "event_type"),
        ("activity_id", "activity"),
    ] {
        let old_item = item(w.tenant.0, kind).await;
        w.db.exec(&format!(
            "UPDATE ref_items SET status = 'archived' WHERE id = '{old_item}'"
        ))
        .await;
        let (st, j) = post(event(json!({ field: old_item }))).await;
        assert_eq!(
            (st, code(&j)),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                "occurrence.reference_archived".into()
            ),
            "an archived {kind}: {j}"
        );
    }
    // On the edit too: an archived theme set there is refused, and a session whose theme was archived later keeps
    // it and still takes other edits.
    let kept = item(w.tenant.0, "theme").await;
    let themed = w
        .occ_ok(event(json!({ "kind": "meeting", "meeting_type": "collective", "organisers": [org1], "theme_id": kept })))
        .await;
    w.db.exec(&format!(
        "UPDATE ref_items SET status = 'archived' WHERE id = '{kept}'"
    ))
    .await;
    let gone = item(w.tenant.0, "theme").await;
    w.db.exec(&format!(
        "UPDATE ref_items SET status = 'archived' WHERE id = '{gone}'"
    ))
    .await;
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/occurrences/{}/edit", themed["id"].as_str().unwrap()),
            &w.admin.clone(),
            Some(json!({ "scope": "this", "theme_id": gone })),
        )
        .await;
    assert_eq!(
        (st, code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "occurrence.reference_archived".into()
        ),
        "an archived theme set on the edit: {j}"
    );
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/occurrences/{}/edit", themed["id"].as_str().unwrap()),
            &w.admin.clone(),
            Some(json!({ "scope": "this", "max_participants": 12 })),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a session keeps a theme archived later: {j}"
    );
    let foreign = item(stranger_agency.0, "theme").await;
    let (st_f, j_f) = post(event(json!({ "theme_id": foreign }))).await;
    let (st_u, j_u) = post(event(json!({ "theme_id": Uuid::now_v7() }))).await;
    assert_eq!((st_f, &j_f), (st_u, &j_u), "another agency's theme");
    assert_eq!(st_f, StatusCode::NOT_FOUND, "{j_f}");
    // D12: a field event with its budget and organisers (a duplicate counted once).
    let fe = w
        .occ_ok(event(json!({
            "kind": "field_event", "organisers": [org1, org2, org1],
            "budget_other": 10000, "staff_fte": 150, "staff_unit_cost": 20000,
            "event_type_id": etype, "activity_id": activity, "theme_id": theme,
        })))
        .await;
    let rec = |id: &J| {
        let (w, id) = (&w, id.as_str().unwrap().to_string());
        async move {
            w.ok("GET", &format!("/v1/records/occurrence/{id}"), None)
                .await
        }
    };
    let r = rec(&fe["id"]).await;
    assert_eq!(
        (&r["budget_total"], &r["staff_fte"]),
        (&json!(40000), &json!(150)),
        "10000 + 150 × 20000 ÷ 100: {r}"
    );
    assert_eq!(
        (
            &r["theme_label"],
            &r["event_type_label"],
            &r["activity_label"]
        ),
        (
            &json!("Item theme"),
            &json!("Item event_type"),
            &json!("Item activity")
        ),
        "the references' labels: {r}"
    );
    // The head count (a list's read model): its participations.
    let events = w
        .ok("GET", "/v1/records/occurrence?f.kind=field_event", None)
        .await;
    let row = events["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == fe["id"])
        .cloned()
        .unwrap_or_else(|| panic!("{events}"));
    assert_eq!(row["head_count"], json!(2), "{row}");
    // G-PCB-19: who it expects: its provider and pupil and its two organisers, each once.
    assert_eq!(
        row["expected_count"],
        json!(4),
        "G-PCB-19 expects the session's own people: {row}"
    );
    // A planned one-to-one session has no participation yet, but expects its provider and pupil.
    // (A day of its own outside March, where `event` counts its days.)
    let one = w
        .occ_ok(W::occ_body(
            w.site_a,
            (ta, child),
            None,
            "2027-04-01T09:00:00Z",
            "2027-04-01T10:00:00Z",
        ))
        .await;
    let lessons = w
        .ok("GET", "/v1/records/occurrence?f.kind=tutorial", None)
        .await;
    let row = lessons["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == one["id"])
        .cloned()
        .unwrap_or_else(|| panic!("{lessons}"));
    assert_eq!(
        (&row["head_count"], &row["expected_count"]),
        (&json!(0), &json!(2)),
        "G-PCB-19 a planned session expects its provider and pupil: {row}"
    );
    // G-PCB-6, G45: a list filters on a meeting's type, and on a session's event type and activity (a tab preset or a
    // reference picker in the filter bar).
    let listed = |q: String| {
        let w = &w;
        async move {
            let j = w
                .ok("GET", &format!("/v1/records/occurrence?{q}"), None)
                .await;
            j["items"]
                .as_array()
                .unwrap_or_else(|| panic!("{q}: {j}"))
                .iter()
                .map(|o| o["id"].clone())
                .collect::<Vec<J>>()
        }
    };
    assert_eq!(
        listed("f.meeting_type=information".into()).await,
        vec![info["id"].clone()],
        "the information meeting only"
    );
    let collective = listed("f.meeting_type=collective".into()).await;
    assert!(
        collective.contains(&themed["id"]) && !collective.contains(&info["id"]),
        "the collective meetings, not the information one: {collective:?}"
    );
    for q in [
        format!("f.event_type_id={etype}"),
        format!("f.activity_id={activity}"),
    ] {
        assert_eq!(listed(q.clone()).await, vec![fe["id"].clone()], "{q}");
    }
    let parts = w
        .ok(
            "GET",
            &format!(
                "/v1/records/participation?f.occurrence_id={}",
                fe["id"].as_str().unwrap()
            ),
            None,
        )
        .await;
    let items = parts["items"].as_array().unwrap();
    assert!(
        items.len() == 2
            && items
                .iter()
                .all(|p| p["role"] == json!("organiser") && p["provider_id"] == json!(ta)),
        "{parts}"
    );
    // Ranges and options are the kernel's (every writer).
    // Places: 1 to 100, both ends included.
    for (n, ok) in [(0, false), (1, true), (100, true), (101, false)] {
        let (st, j) = post(event(json!({ "max_participants": n }))).await;
        assert_eq!(st.is_success(), ok, "{n} places: {st} {j}");
    }
    let (st, j) = post(event(json!({ "audience": "everyone" }))).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
    // An edit of details alone, on a one-off: written as given, null clears; never with "all".
    let edit = |id: &J, body: J| {
        let (w, id) = (&w, id.as_str().unwrap().to_string());
        async move {
            w.req(
                "POST",
                &format!("/v1/occurrences/{id}/edit"),
                &w.admin.clone(),
                Some(body),
            )
            .await
        }
    };
    let (st, j) = edit(
        &info["id"],
        json!({ "scope": "this", "max_participants": 25, "audience": null }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let r = rec(&info["id"]).await;
    assert_eq!(
        (
            &r["max_participants"],
            &r["audience"],
            &r["starts_at"],
            &r["overridden"]
        ),
        (&json!(25), &J::Null, &info["starts_at"], &json!(false)),
        "{r}"
    );
    let (st, j) = edit(
        &info["id"],
        json!({ "scope": "all", "max_participants": 30 }),
    )
    .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, "series.scope_this_only".into()),
        "details are edited for this session only: {j}"
    );
    // The meeting type is fixed: the edit does not take it, and a plain write is refused.
    let (st, j) = edit(
        &info["id"],
        json!({ "scope": "this", "meeting_type": "welcome" }),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
    let r = rec(&info["id"]).await;
    let res = w
        .kernel_update(
            &info["id"],
            r["version"].as_i64().unwrap(),
            &[("meeting_type", Value::Text("welcome".into()))],
        )
        .await;
    assert_eq!(refusal_code(&res), "field.locked");
    // Details are staff's: the session's own tutor, who may edit it, may not set them (the same 403 whatever the id).
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let tutor_edit = |id: String| {
        let w = &w;
        let t = tok(ta);
        async move {
            w.req(
                "POST",
                &format!("/v1/occurrences/{id}/edit"),
                &t,
                Some(json!({ "scope": "this", "budget_other": 1 })),
            )
            .await
        }
    };
    let (st, j) = tutor_edit(info["id"].as_str().unwrap().to_string()).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "the tutor sets a budget: {j}");
    let (st_u, j_u) = tutor_edit(Uuid::now_v7().to_string()).await;
    assert_eq!(
        (st_u, &j_u),
        (st, &j),
        "unknown and known alike for the tutor"
    );
    // ... and follow the past and the state like any edit: a session long past, an archived one.
    let old = w
        .occ_ok(event(
            json!({ "kind": "meeting", "meeting_type": "information" }),
        ))
        .await;
    let archived = w
        .occ_ok(event(
            json!({ "kind": "meeting", "meeting_type": "information" }),
        ))
        .await;
    w.db.exec(&format!(
        "UPDATE occurrences SET starts_at = '2026-01-05T09:00:00Z', ends_at = '2026-01-05T10:00:00Z' WHERE id = '{}';
         UPDATE occurrences SET status = 'archived' WHERE id = '{}'",
        old["id"].as_str().unwrap(),
        archived["id"].as_str().unwrap()
    ))
    .await;
    let (st, j) = edit(
        &old["id"],
        json!({ "scope": "this", "max_participants": 5 }),
    )
    .await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::CONFLICT, "series.edit_past".into()),
        "details of a past session: {j}"
    );
    let (st, j) = edit(
        &archived["id"],
        json!({ "scope": "this", "max_participants": 5 }),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "details of an archived session: {j}"
    );
    assert_eq!(rec(&old["id"]).await["max_participants"], J::Null);
    // The head count is what its reader sees: a guardian who sees the event of their child but none of its
    // participations counts none of them.
    let fam = w
        .ok(
            "POST",
            "/test/scenarios/family_with_child",
            Some(json!({ "site": w.site_a })),
        )
        .await;
    let (kid, guardian) = (uuid(&fam["child"]), uuid(&fam["parent"]));
    let mut b = event(json!({ "kind": "field_event", "organisers": [org1] }));
    b["beneficiary_id"] = json!(kid);
    let outing = w.occ_ok(b).await;
    let head = |t: String| {
        let (w, id) = (&w, outing["id"].clone());
        async move {
            let (st, j) = w
                .req("GET", "/v1/records/occurrence?f.kind=field_event", &t, None)
                .await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|o| o["id"] == id)
                .map(|o| (o["head_count"].clone(), o["expected_count"].clone()))
                .unwrap_or_else(|| panic!("{j}"))
        }
    };
    assert_eq!(head(w.admin.clone()).await, (json!(1), json!(3)));
    // G-PCB-19: the guardian sees no participation, so expects only the people the session itself names.
    assert_eq!(
        head(tok(guardian)).await,
        (json!(0), json!(2)),
        "the guardian's counts"
    );
    // G60: without a pair, the creator's mode (in person by default).
    assert_eq!(rec(&info["id"]).await["delivery_mode"], json!("in_person"));
    let remote = w
        .occ_ok(event(
            json!({ "kind": "meeting", "meeting_type": "welcome", "delivery_mode": "remote" }),
        ))
        .await;
    assert_eq!(rec(&remote["id"]).await["delivery_mode"], json!("remote"));
    // With a pair: the pair's mode; another one refused; another agency's pair, like an unknown one, not found.
    let pair = |tenant: Uuid, site: Uuid, mode: &str| {
        let (w, mode) = (&w, mode.to_string());
        async move {
            let id = Uuid::now_v7();
            w.db.exec(&format!(
                "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, delivery_mode, provider_id,
                   beneficiary_id, starts_on, status)
                 VALUES ('{tenant}', '{id}', '{site}', 'Pair', '{}', '{mode}', '{ta}', '{child}', '2027-01-01', 'active')",
                Uuid::now_v7()
            ))
            .await;
            id
        }
    };
    let online = pair(w.tenant.0, w.site_a, "remote").await;
    let j = w.occ_ok(event(json!({ "engagement_id": online }))).await;
    let r = rec(&j["id"]).await;
    assert_eq!(
        (&r["delivery_mode"], &r["engagement_id"]),
        (&json!("remote"), &json!(online)),
        "{r}"
    );
    let (st, j) = post(event(
        json!({ "engagement_id": online, "delivery_mode": "in_person" }),
    ))
    .await;
    assert_eq!(
        (st, code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "occurrence.delivery_mode_mismatch".into()
        ),
        "the delivery mode is the pair's: {j}"
    );
    let other = TenantId(Uuid::new_v4());
    w.db.add_tenant(other, true).await;
    let elsewhere = pair(other.0, Uuid::new_v4(), "remote").await;
    let (st_o, j_o) = post(event(json!({ "engagement_id": elsewhere }))).await;
    let (st_u, j_u) = post(event(json!({ "engagement_id": Uuid::now_v7() }))).await;
    assert_eq!((st_o, &j_o), (st_u, &j_u), "another agency's pair");
    // A pair of this agency the creator does not see (a site-A pair for a site-B coordinator) answers the same.
    let coord_b = Uuid::new_v4();
    w.db.bootstrap_member(
        w.tenant,
        ActorId(coord_b),
        w.site_b,
        "coordinator",
        &[w.site_b],
    )
    .await;
    let (tb, cb) = w.people(w.site_b).await;
    let mut b = W::occ_body(
        w.site_b,
        (tb, cb),
        None,
        "2027-05-03T09:00:00Z",
        "2027-05-03T10:00:00Z",
    );
    b["engagement_id"] = json!(online);
    b["delivery_mode"] = json!("in_person");
    let (st_h, j_h) = w
        .req("POST", "/v1/occurrences", &tok(coord_b), Some(b.clone()))
        .await;
    b["engagement_id"] = json!(Uuid::now_v7());
    let (st_u, j_u) = w
        .req("POST", "/v1/occurrences", &tok(coord_b), Some(b))
        .await;
    assert_eq!(
        (st_h, &j_h),
        (st_u, &j_u),
        "a pair the creator does not see"
    );
    assert_eq!(st_h, StatusCode::NOT_FOUND, "{j_h}");
    assert_eq!(st_o, StatusCode::NOT_FOUND, "{j_o}");
    // A series of a remote pair: every occurrence is remote, an extension too, and the series keeps its mode.
    let period = w.period_at(w.site_a).await;
    let mut b = W::series_body(w.site_a, period, (ta, child), None, "2027-01-04T16:00:00Z");
    b["engagement_id"] = json!(online);
    b["until_on"] = json!("2027-01-17");
    let (st, s1) = w.req("POST", "/v1/series", &w.admin.clone(), Some(b)).await;
    assert_eq!(st, StatusCode::CREATED, "{s1}");
    let sid = s1["series"]["id"].as_str().unwrap().to_string();
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/series/{sid}/extend"),
            &w.admin.clone(),
            Some(json!({ "until_on": "2027-01-31" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let occ = w
        .ok(
            "GET",
            &format!("/v1/records/occurrence?f.series_id={sid}"),
            None,
        )
        .await;
    let rows = occ["items"].as_array().unwrap();
    assert!(
        rows.len() >= 4 && rows.iter().all(|o| o["delivery_mode"] == json!("remote")),
        "{occ}"
    );
    // G-PCA2-9b: occurrences count by site, `site_id` being a ref to org_unit (a ref's category is its id).
    let path = format!("/v1/records/occurrence/count?by=site_id&f.series_id={sid}");
    let (st, by) = w.req("GET", &path, &w.admin.clone(), None).await;
    let want = json!({ w.site_a.to_string(): rows.len() });
    assert_eq!(
        (st, &by["by"]["site_id"]),
        (StatusCode::OK, &want),
        "occurrences by site: {by}"
    );
    let srow = w
        .ok("GET", &format!("/v1/records/series/{sid}"), None)
        .await;
    assert_eq!(srow["delivery_mode"], json!("remote"), "{srow}");
    let ctx = kernel_api::RequestCtx::user(w.tenant, ActorId(w.admin_id));
    let res = kernel_api::Records::update(
        w.s.kernel.as_ref(),
        &ctx,
        "series",
        kernel_api::RecordId(Uuid::parse_str(&sid).unwrap()),
        kernel_api::Record::from([
            ("delivery_mode".to_string(), Value::Text("in_person".into())),
            (
                "version".to_string(),
                Value::Int(srow["version"].as_i64().unwrap()),
            ),
        ]),
    )
    .await
    .map(|_| json!(null));
    assert_eq!(refusal_code(&res), "field.locked");
    // A series asking another mode than its pair's is refused like a one-off.
    let mut b = W::series_body(w.site_a, period, (ta, child), None, "2027-01-05T16:00:00Z");
    b["engagement_id"] = json!(online);
    b["delivery_mode"] = json!("in_person");
    let (st, j) = w.req("POST", "/v1/series", &w.admin.clone(), Some(b)).await;
    assert_eq!(
        (st, code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "occurrence.delivery_mode_mismatch".into()
        ),
        "{j}"
    );
    w.done().await;
}

/// KD3, D12 review: organisers are participations, created with the caller's own right to create them. In a pack
/// where coordinators may create sessions but not participations, an event with organisers is refused as a whole
/// (no session left behind), and one without organisers that needs none is accepted.
#[tokio::test]
async fn organisers_need_the_right_to_create_participations() {
    let m = pack_with(&[(
        "packs/tutoring/access/policies.cedar",
        "permit (principal in Role::\"coordinator\", action in [Action::\"view\", Action::\"edit\", Action::\"create\"], resource is Participation)",
        "permit (principal in Role::\"coordinator\", action in [Action::\"view\", Action::\"edit\"], resource is Participation)",
    )]);
    let Some(w) = world_on(m).await else { return };
    let (ta, child) = w.people(w.site_a).await;
    let (org, _) = w.people(w.site_a).await;
    let mut b = W::occ_body(
        w.site_a,
        (ta, child),
        None,
        "2027-06-01T09:00:00Z",
        "2027-06-01T12:00:00Z",
    );
    b["kind"] = json!("field_event");
    b["organisers"] = json!([org]);
    let before = w.db.count(w.tenant, "occurrences").await;
    let (st, j) = w
        .req("POST", "/v1/occurrences", &w.coord_a.clone(), Some(b))
        .await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "organisers without the right: {j}"
    );
    assert_eq!(
        w.db.count(w.tenant, "occurrences").await,
        before,
        "no session left behind"
    );
    let mut b = W::occ_body(
        w.site_a,
        (ta, child),
        None,
        "2027-06-02T09:00:00Z",
        "2027-06-02T12:00:00Z",
    );
    b["kind"] = json!("meeting");
    b["meeting_type"] = json!("information");
    let (st, j) = w
        .req("POST", "/v1/occurrences", &w.coord_a.clone(), Some(b))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    w.done().await;
}

/// KD3: D14. A pair's list row counts its sessions done and planned (counts with a condition) and its reports, each
/// under the reader's own view of them: a site-A coordinator who sees the pair but not its site-B session counts one
/// fewer. A report takes its session's pair at create (a different one refused) and keeps it.
#[tokio::test]
async fn a_pair_counts_its_sessions_and_reports_as_its_reader_sees_them() {
    let Some(w) = world().await else { return };
    let (ta, child) = w.people(w.site_a).await;
    let (pair, other) = (Uuid::now_v7(), Uuid::now_v7());
    for p in [pair, other] {
        w.db.exec(&format!(
            "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, delivery_mode, provider_id,
               beneficiary_id, starts_on, status)
             VALUES ('{}', '{p}', '{}', 'Pair', '{}', 'in_person', '{ta}', '{child}', '2027-01-01', 'active')",
            w.tenant.0,
            w.site_a,
            Uuid::now_v7()
        ))
        .await;
    }
    let session = |site: Uuid, day: u32| {
        let w = &w;
        async move {
            let mut b = W::occ_body(
                site,
                (ta, child),
                None,
                &format!("2027-04-{day:02}T09:00:00Z"),
                &format!("2027-04-{day:02}T10:00:00Z"),
            );
            b["engagement_id"] = json!(pair);
            uuid(&w.occ_ok(b).await["id"])
        }
    };
    // Two sessions done (one at site A, one at site B), one planned at site A.
    let done_a = session(w.site_a, 1).await;
    let done_b = session(w.site_b, 2).await;
    let planned = session(w.site_a, 3).await;
    w.db.exec(&format!(
        "UPDATE occurrences SET status = 'done' WHERE id IN ('{done_a}', '{done_b}')"
    ))
    .await;
    // A report on each done session, drafted as the module's timer does: it takes the session's pair.
    let ctx = kernel_api::RequestCtx::user(w.tenant, ActorId(w.admin_id));
    let sys = kernel_api::RequestCtx::system(w.tenant, kernel_api::Cause::Timer);
    let k = w.s.kernel.as_ref();
    let report = |occ: Uuid, site: Uuid, engagement: Option<Uuid>| {
        let mut r = kernel_api::Record::from([
            ("occurrence_id".to_string(), Value::Uuid(occ)),
            ("site_id".to_string(), Value::Uuid(site)),
            ("author_id".to_string(), Value::Uuid(ta)),
            ("beneficiary_id".to_string(), Value::Uuid(child)),
        ]);
        r.insert(
            "engagement_id".into(),
            engagement.map_or(Value::Null, Value::Uuid),
        );
        kernel_api::Records::create(k, &sys, "reports", r)
    };
    let r = report(done_a, w.site_a, Some(other)).await;
    assert_eq!(
        refusal_code(&r.map(|_| json!(null))),
        "report.occurrence_mismatch",
        "another pair than its session's"
    );
    let made = report(done_a, w.site_a, Some(pair))
        .await
        .expect("the session's pair");
    report(done_b, w.site_b, Some(pair))
        .await
        .expect("the session's pair");
    let Some(Value::Uuid(rid)) = made.get("id").cloned() else {
        panic!("{made:?}")
    };
    let r = kernel_api::Records::update(
        k,
        &ctx,
        "reports",
        kernel_api::RecordId(rid),
        kernel_api::Record::from([
            ("engagement_id".to_string(), Value::Null),
            ("version".to_string(), Value::Int(1)),
        ]),
    )
    .await
    .map(|_| json!(null));
    assert_eq!(refusal_code(&r), "field.locked", "a report keeps its pair");
    // The counts, as each reader sees the sessions and reports.
    let counts = |t: String| {
        let w = &w;
        async move {
            let (st, j) = w.req("GET", "/v1/records/engagement", &t, None).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            let row = j["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["id"] == json!(pair))
                .cloned()
                .unwrap_or_else(|| panic!("{j}"));
            (
                row["sessions_done"].clone(),
                row["sessions_planned"].clone(),
                row["report_count"].clone(),
            )
        }
    };
    assert_eq!(
        counts(w.admin.clone()).await,
        (json!(2), json!(1), json!(2)),
        "every site"
    );
    assert_eq!(
        counts(w.coord_a.clone()).await,
        (json!(1), json!(1), json!(1)),
        "the site-A coordinator does not count the site-B session or its report"
    );
    // Still to come: from the first instant of the agency's own today on, whatever the hour; yesterday's session, never
    // held nor cancelled, is not. The list, its filter and the figure agree.
    // The world's clock stands at 2026-12-01T10:00Z: midnight in Paris is an hour before midnight in UTC.
    assert_eq!(
        w.s.kernel.clock().now(w.tenant).to_rfc3339(),
        "2026-12-01T10:00:00+00:00"
    );
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', 'tenant.time_zone', '\"Europe/Paris\"');",
        w.tenant.0,
        Uuid::new_v4()
    ))
    .await;
    for (at, n, share) in [
        ("2026-11-30T23:00:00Z", 1, "0.5000"),
        ("2026-11-30T22:59:59Z", 0, "0.0000"),
    ] {
        w.db.exec(&format!(
            "UPDATE occurrences SET starts_at = '{at}', ends_at = timestamptz '{at}' + interval '1 hour' WHERE id = '{planned}'"
        ))
        .await;
        let get = |path: &str| {
            let (w, path) = (&w, path.to_string());
            async move { w.req("GET", &path, &w.admin.clone(), None).await }
        };
        let idle = "/v1/records/engagement?f.sessions_upcoming=0";
        let (st, j) = get(idle).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!(j["total"], json!(2 - n), "STILL TO COME at {at}: {j}");
        let (_, j) = get("/v1/metrics/engagement/pairs_with_sessions_share").await;
        assert_eq!(j["value"], json!(share), "{at}: {j}");
    }
    // One under way counts too; at site B, for a reader who sees that site only. The row shows it, and it sorts.
    let set = async |status: &str, site: Uuid, at: &str| {
        w.db.exec(&format!(
            "UPDATE occurrences SET status = '{status}', site_id = '{site}', starts_at = '{at}' WHERE id = '{planned}'"
        ))
        .await;
    };
    set("in_progress", w.site_b, "2026-11-30T23:00:00Z").await;
    for (who, tok, n) in [
        ("the admin", w.admin.clone(), 1),
        ("the site-A coordinator", w.coord_a.clone(), 0),
    ] {
        let path = "/v1/records/engagement?sort=-sessions_upcoming";
        let (st, j) = w.req("GET", path, &tok, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let rows = j["items"].as_array().unwrap();
        let row = rows.iter().find(|e| e["id"] == json!(pair));
        assert_eq!(
            row.unwrap()["sessions_upcoming"],
            json!(n),
            "SESSIONS TO COME AS {who} SEES THEM"
        );
        if n == 1 {
            assert_eq!(rows[0]["id"], json!(pair), "sorted by sessions to come");
        }
    }
    set("planned", w.site_a, "2026-11-30T22:59:59Z").await;
    // A sort on a conditional count uses the same condition (counts sort; they do not filter): the pair with two
    // sessions done comes before the one with none.
    let (st, j) = w
        .req(
            "GET",
            "/v1/records/engagement?sort=-sessions_done",
            &w.admin.clone(),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let order: Vec<&J> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["id"] == json!(pair) || e["id"] == json!(other))
        .map(|e| &e["id"])
        .collect();
    assert_eq!(
        order,
        [&json!(pair), &json!(other)],
        "by sessions done: {j}"
    );
    // A guardian of the pupil counts the reports they may read: the signed one, not the draft.
    let guardian = Uuid::new_v4();
    w.db.add_guardian(w.tenant, ActorId(guardian), w.site_a, &[child])
        .await;
    let ttok = w.s.auth.issue(w.tenant, ActorId(ta), 3600).unwrap();
    let (st, j) = w
        .req("POST", &format!("/v1/reports/{rid}/sign"), &ttok, None)
        .await;
    assert!(st.is_success(), "{st} {j}");
    let gtok = w.s.auth.issue(w.tenant, ActorId(guardian), 3600).unwrap();
    assert_eq!(
        counts(gtok).await.2,
        json!(1),
        "the guardian counts the signed report only"
    );
    w.done().await;
}

/// G-PCB-17: a pair names its school for whoever reads the pair (`read: kernel` on `site_label`): its tutor reads the
/// school's name, the unit's display (in its summary), and nothing else of the unit. The label stays the stored copy the
/// kernel writes: a tutor reads the same name as an admin, not a null.
#[tokio::test]
async fn a_tutor_reads_the_school_name_of_the_pairs_they_deliver() {
    let Some(w) = world().await else { return };
    let (ta, child) = w.people(w.site_a).await;
    let pair = Uuid::now_v7();
    // As the kernel writes a pair: the label is the copy of the unit's display (its name).
    w.db.exec(&format!(
        "INSERT INTO engagements (tenant_id, id, site_id, site_label, title, service_type_id, delivery_mode,
           provider_id, beneficiary_id, starts_on, status)
         VALUES ('{t}', '{pair}', '{s}', (SELECT name FROM org_units WHERE tenant_id = '{t}' AND id = '{s}'), 'Pair',
           '{}', 'in_person', '{ta}', '{child}', '2027-01-01', 'active')",
        Uuid::now_v7(),
        t = w.tenant.0,
        s = w.site_a,
    ))
    .await;
    let school = |tok: String| {
        let w = &w;
        async move {
            let (st, j) = w.req("GET", "/v1/records/engagement", &tok, None).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["id"] == json!(pair))
                .map(|e| e["site_label"].clone())
                .unwrap_or_else(|| panic!("the pair is listed: {j}"))
        }
    };
    let name = school(w.admin.clone()).await;
    assert!(name.as_str().is_some_and(|n| !n.is_empty()), "{name}");
    let ttok = w.s.auth.issue(w.tenant, ActorId(ta), 3600).unwrap();
    assert_eq!(
        school(ttok.clone()).await,
        name,
        "G-PCB-17: THE TUTOR READS THE SCHOOL OF THEIR PAIR"
    );
    let (st, j) = w
        .req(
            "GET",
            &format!("/v1/records/org_unit/{}", w.site_a),
            &ttok,
            None,
        )
        .await;
    assert_eq!(
        (st, &j["name"], &j["kind"]),
        (StatusCode::OK, &name, &J::Null),
        "THE NAME OF THEIR SCHOOL AND NOTHING ELSE: {j}"
    );
    w.done().await;
}

/// k-session-site-label (G61): a session names its school for whoever reads the session (`read: kernel` on its
/// `site_label` lookup): its tutor reads the school's name, the unit's display, as an admin does. The tutor reads
/// nothing else of the school, though it is their own (k-own-school-name).
#[tokio::test]
async fn a_tutor_reads_the_school_name_of_the_sessions_they_deliver() {
    let Some(w) = world().await else { return };
    let (ta, child) = w.people(w.site_a).await;
    let session = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title, starts_at, ends_at)
         VALUES ('{t}', '{session}', '{s}', '{ta}', '{child}', 'planned', 'Session', now() + interval '1 day',
           now() + interval '1 day 1 hour')",
        t = w.tenant.0,
        s = w.site_a,
    ))
    .await;
    let school = |tok: String| {
        let w = &w;
        async move {
            let (st, j) = w.req("GET", "/v1/records/occurrence", &tok, None).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["id"] == json!(session))
                .map(|e| e["site_label"].clone())
                .unwrap_or_else(|| panic!("the session is listed: {j}"))
        }
    };
    let name = school(w.admin.clone()).await;
    assert!(name.as_str().is_some_and(|n| !n.is_empty()), "{name}");
    let ttok = w.s.auth.issue(w.tenant, ActorId(ta), 3600).unwrap();
    assert_eq!(
        school(ttok.clone()).await,
        name,
        "G61: THE TUTOR READS THE SCHOOL OF THEIR SESSION"
    );
    let unit = format!("/v1/records/org_unit/{}", w.site_a);
    let (st, j) = w.req("GET", &unit, &ttok, None).await;
    assert_eq!(
        (st, &j["name"], &j["kind"]),
        (StatusCode::OK, &name, &J::Null),
        "G61: THE NAME OF THEIR SCHOOL AND NOTHING ELSE: {j}"
    );
    // Another agency's unit: a session that pointed at it (written past every check) names no school to its tutor,
    // who reads their own sessions whatever the site; the lookup reads within the reader's tenant.
    let (other, unit) = (TenantId(Uuid::new_v4()), Uuid::new_v4());
    w.db.add_tenant(other, true).await;
    w.db.add_org_named(other, &[(unit, None, "Another agency's school")])
        .await;
    let foreign = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title, starts_at, ends_at)
         VALUES ('{t}', '{foreign}', '{unit}', '{ta}', '{child}', 'planned', 'Session', now() + interval '2 days',
           now() + interval '2 days 1 hour')",
        t = w.tenant.0,
    ))
    .await;
    let (st, j) = w.req("GET", "/v1/records/occurrence", &ttok, None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let row = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == json!(foreign))
        .cloned()
        .unwrap_or_else(|| panic!("the session is listed: {j}"));
    assert_eq!(
        row["site_label"],
        J::Null,
        "G61: NO SCHOOL NAME ACROSS AGENCIES: {row}"
    );
    w.done().await;
}

/// G130: a participation list names who takes part (their directory record, through their user id) and the session
/// (its title and start). The session reads under the reader's own view; the name reads for whoever reads the
/// participation (G-PCB-15, `read: kernel`: a session's provider names its pupils), the person's display only. The
/// start sorts the list.
#[tokio::test]
async fn participations_name_their_party_and_session() {
    let Some(w) = world().await else { return };
    let (t, c) = w.people(w.site_a).await;
    // Directory records linked to the two users (as the people pages write them; the admin here may not create
    // one through the edge).
    let person = |actor: Uuid, first: &str| {
        let (w, first) = (&w, first.to_string());
        async move {
            let id = Uuid::now_v7();
            let kind = if first == "Ann" { "tutor" } else { "learner" };
            w.db.exec(&format!(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id)
                 VALUES ('{}', '{id}', '{}', '{first}', 'Doe', '{kind}', '{actor}')",
                w.tenant.0, w.site_a
            ))
            .await;
            id
        }
    };
    let ann = person(t, "Ann").await;
    person(c, "Bob").await;
    let early = w
        .occ_ok(W::occ_body(
            w.site_a,
            (t, c),
            None,
            "2027-03-09T09:00:00Z",
            "2027-03-09T10:00:00Z",
        ))
        .await;
    let mut b = W::occ_body(
        w.site_a,
        (t, c),
        None,
        "2027-03-02T09:00:00Z",
        "2027-03-02T10:00:00Z",
    );
    b["title"] = json!("Physics");
    let late_first = w.occ_ok(b).await;
    // Both take part in both sessions (G57's route, as the planning page adds them).
    for o in [&early, &late_first] {
        let path = format!("/v1/occurrences/{}/participants", o["id"].as_str().unwrap());
        for (party, role) in [(t, "provider"), (c, "beneficiary")] {
            w.ok(
                "POST",
                &path,
                Some(json!({ "party_id": party, "role": role })),
            )
            .await;
        }
    }
    let rows = |tok: String, q: String| {
        let w = &w;
        async move {
            let (st, j) = w
                .req("GET", &format!("/v1/records/participation?{q}"), &tok, None)
                .await;
            assert_eq!(st, StatusCode::OK, "{q}: {j}");
            j["items"].as_array().unwrap().clone()
        }
    };
    let mine = rows(
        w.admin.clone(),
        format!("f.party_id={t}&sort=occurrence_starts_at"),
    )
    .await;
    let seen: Vec<(J, J, J)> = mine
        .iter()
        .map(|p| {
            (
                p["party_label"].clone(),
                p["occurrence_label"].clone(),
                p["occurrence_starts_at"].clone(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        vec![
            (
                json!("Ann Doe"),
                json!("Physics"),
                json!("2027-03-02T09:00:00Z")
            ),
            (
                json!("Ann Doe"),
                json!("Maths"),
                json!("2027-03-09T09:00:00Z")
            ),
        ],
        "by the session's start, with names: {mine:?}"
    );
    let one = rows(
        w.admin.clone(),
        format!("f.occurrence_id={}", uuid(&early["id"])),
    )
    .await;
    let mut names: Vec<J> = one.iter().map(|p| p["party_label"].clone()).collect();
    names.sort_by_key(|n| n.to_string());
    assert_eq!(names, vec![json!("Ann Doe"), json!("Bob Doe")], "{one:?}");
    // G-PCB-15: the session's provider reads the name of their pupil, whose directory record they may not read.
    let ttok = w.s.auth.issue(w.tenant, ActorId(t), 3600).unwrap();
    let (st, j) = w
        .req(
            "GET",
            &format!("/v1/records/individual?f.actor_id={c}"),
            &ttok,
            None,
        )
        .await;
    assert!(
        st == StatusCode::OK && j["items"].as_array().is_some_and(|a| a.is_empty()),
        "the tutor reads no directory record of the pupil: {st} {j}"
    );
    let theirs = rows(
        ttok.clone(),
        format!("f.occurrence_id={}&f.party_id={c}", uuid(&early["id"])),
    )
    .await;
    assert_eq!(
        theirs
            .iter()
            .map(|p| p["party_label"].clone())
            .collect::<Vec<_>>(),
        vec![json!("Bob Doe")],
        "the provider names the pupil of the session they deliver: {theirs:?}"
    );
    // G3, G61: a session list names its provider, its pupil and its school, each under the reader's own view: the admin
    // reads all three; the tutor, who may not read the pupil's directory record, reads the pupil's name because the
    // session names them as its tutor (`shown_to`).
    let sessions = |tok: String| {
        let (w, id) = (&w, early["id"].clone());
        async move {
            let (st, j) = w
                .req("GET", "/v1/records/occurrence?f.kind=tutorial", &tok, None)
                .await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|o| o["id"] == id)
                .cloned()
                .unwrap_or_else(|| panic!("{j}"))
        }
    };
    let row = sessions(w.admin.clone()).await;
    assert_eq!(
        (&row["provider_label"], &row["beneficiary_label"]),
        (&json!("Ann Doe"), &json!("Bob Doe")),
        "G3 a session names its provider and pupil: {row}"
    );
    let site = row["site_id"].as_str().unwrap_or_default().to_string();
    assert_eq!(
        row["site_label"],
        json!(format!("Unit {}", &site[..8])),
        "G61 a session names its school: {row}"
    );
    let row = sessions(ttok.clone()).await;
    assert_eq!(
        row["beneficiary_label"],
        json!("Bob Doe"),
        "a session names its pupil to its tutor: {row}"
    );
    // G61 reads for whoever reads the session (k-session-site-label, `read: kernel`; before, under the reader's own
    // view, kd3-11): the tutor, with no reach into the org tree, reads the school's name; so does the coordinator.
    assert_eq!(
        row["site_label"],
        json!(format!("Unit {}", &site[..8])),
        "G61 the tutor reads the school name of the session: {row}"
    );
    let row = sessions(w.coord_a.clone()).await;
    assert_eq!(
        row["site_label"],
        json!(format!("Unit {}", &site[..8])),
        "G61 the site coordinator reads the school name: {row}"
    );
    // G3: a pair (engagement) names its provider and its pupil the same way.
    let pair = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, delivery_mode, provider_id,
           beneficiary_id, starts_on, status)
         VALUES ('{}', '{pair}', '{}', 'Pair', '{}', 'in_person', '{t}', '{c}', '2027-01-01', 'active')",
        w.tenant.0,
        w.site_a,
        Uuid::now_v7()
    ))
    .await;
    let (st, j) = w
        .req("GET", "/v1/records/engagement", &w.admin.clone(), None)
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let row = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == json!(pair))
        .cloned()
        .unwrap_or_else(|| panic!("{j}"));
    assert_eq!(
        (&row["provider_label"], &row["beneficiary_label"]),
        (&json!("Ann Doe"), &json!("Bob Doe")),
        "G3 a pair names its provider and pupil: {row}"
    );
    // The same pupil (their user id) in another agency, under another name, on a record that comes first in id
    // order: read as the kernel, the name is still this agency's record, never the other's.
    let far = TenantId(Uuid::new_v4());
    w.db.add_tenant(far, true).await;
    let far_site = Uuid::new_v4();
    w.db.add_org(far, &[(far_site, None)]).await;
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id)
         VALUES ('{}', '00000000-0000-7000-8000-000000000001', '{far_site}', 'Bob', 'Far', 'learner', '{c}')",
        far.0
    ))
    .await;
    let theirs = rows(
        ttok.clone(),
        format!("f.occurrence_id={}&f.party_id={c}", uuid(&early["id"])),
    )
    .await;
    assert_eq!(
        theirs
            .iter()
            .map(|p| p["party_label"].clone())
            .collect::<Vec<_>>(),
        vec![json!("Bob Doe")],
        "the provider never reads the pupil's name from another agency: {theirs:?}"
    );
    // Rev1 #143: the lookup's own tenant clause holds without row-level security too. Planted in this test's own
    // database, as the owner: the directory's policy lets every agency's row through, so the clause alone keeps the
    // other agency's record out (a read as the kernel carries no tenant condition from the view).
    w.db.exec(
        "DROP POLICY tenant_isolation ON individuals;
         CREATE POLICY tenant_isolation ON individuals USING (true) WITH CHECK (true);",
    )
    .await;
    let theirs = rows(
        ttok.clone(),
        format!("f.occurrence_id={}&f.party_id={c}", uuid(&early["id"])),
    )
    .await;
    assert_eq!(
        theirs
            .iter()
            .map(|p| p["party_label"].clone())
            .collect::<Vec<_>>(),
        vec![json!("Bob Doe")],
        "without row-level security, the lookup's tenant clause keeps another agency's name out: {theirs:?}"
    );
    // Nor is the row found by it.
    for (words, n) in [("bob%20far", 0), ("bob%20doe", 1)] {
        let one = format!("f.occurrence_id={}&f.party_id={c}", uuid(&early["id"]));
        let theirs = rows(ttok.clone(), format!("{one}&q={words}")).await;
        assert_eq!(
            theirs.len(),
            n,
            "ANOTHER AGENCY'S NAME, {words}: {theirs:?}"
        );
    }
    w.db.exec("SELECT kernel_protect('individuals'::regclass)")
        .await;
    // A narrower reader: the site-A coordinator reads the rows, and the name of a person whose record now sits at a
    // site they do not see (the name goes with the participation), never the record itself.
    w.db.exec(&format!(
        "UPDATE individuals SET site_id = '{}' WHERE id = '{ann}'",
        w.site_b
    ))
    .await;
    let narrow = rows(
        w.coord_a.clone(),
        format!("f.occurrence_id={}&f.party_id={t}", uuid(&late_first["id"])),
    )
    .await;
    assert_eq!(narrow.len(), 1, "{narrow:?}");
    assert_eq!(
        (&narrow[0]["party_label"], &narrow[0]["occurrence_label"]),
        (&json!("Ann Doe"), &json!("Physics")),
        "the name goes with the participation: {narrow:?}"
    );
    let (st, j) = w
        .req(
            "GET",
            &format!("/v1/records/individual/{ann}"),
            &w.coord_a,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "never the record itself: {j}");
    let wide = rows(
        w.admin.clone(),
        format!("f.occurrence_id={}&f.party_id={t}", uuid(&late_first["id"])),
    )
    .await;
    assert_eq!(wide[0]["party_label"], json!("Ann Doe"), "{wide:?}");
    // G-PCL-13: a list searched by who takes part and by the session's title, each word in either, in any order; the count
    // follows. A name is searched as its reader sees it.
    let found = async |tok: &String, words: &str| {
        let path = format!("/v1/records/participation?limit=100&q={words}");
        let (st, j) = w.req("GET", &path, tok, None).await;
        assert_eq!(st, StatusCode::OK, "{words}: {j}");
        let mut got: Vec<String> = (j["items"].as_array().unwrap().iter())
            .map(|p| {
                let of = |k: &str| p[k].as_str().unwrap_or("-").to_string();
                format!("{} {}", of("party_label"), of("occurrence_label"))
            })
            .collect();
        got.sort();
        assert_eq!(j["total"], json!(got.len()), "the total of {words}: {j}");
        got
    };
    let anns = vec!["Ann Doe Maths", "Ann Doe Physics"];
    for (words, want) in [
        ("ann", anns.clone()),
        ("phys%20ANN", vec!["Ann Doe Physics"]),
        ("physics", vec!["Ann Doe Physics", "Bob Doe Physics"]),
        ("maths%20physics", vec![]),
        ("zoe", vec![]),
    ] {
        assert_eq!(found(&w.admin, words).await, want, "SEARCHED {words}");
    }
    assert_eq!(
        found(&ttok, "bob").await,
        ["Bob Doe Maths", "Bob Doe Physics"],
        "the tutor finds the pupil the row names to them"
    );
    // The site-A coordinator keeps the rows of a session now at a site they do not see: not its title, nor by it.
    w.db.exec(&format!(
        "UPDATE occurrences SET site_id = '{}' WHERE id = '{}'",
        w.site_b,
        uuid(&late_first["id"])
    ))
    .await;
    assert_eq!(
        found(&w.coord_a, "ann").await,
        ["Ann Doe -", "Ann Doe Maths"]
    );
    assert_eq!(
        found(&w.coord_a, "physics").await,
        Vec::<String>::new(),
        "FOUND by a title its reader cannot see"
    );
}

/// Demo lane A1, a1-4 and G18: attendance is recorded on the generic records edge by staff and by the session's
/// provider (a tutor, volunteers included), and by nobody else. A participation carries its session's provider (set
/// at create by the roster and by a join, checked against the session, never rewritten; the session's provider is
/// locked); the provider reads every participant of the sessions they deliver, records their attendance and reads
/// the staff note. The edge's update sets the attendance fields only: presence stays the join derivation's. Each
/// reader's row flag is the write the edge then answers.
#[tokio::test]
async fn attendance_is_recorded_on_the_edge_by_staff_and_the_session_provider() {
    let Some(w) = world().await else { return };
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let (ta, child) = w.people(w.site_a).await;
    let (t2, child2) = w.people(w.site_a).await;
    let family = w
        .ok(
            "POST",
            "/test/scenarios/family_with_child",
            Some(json!({ "site": w.site_a })),
        )
        .await;
    let parent = uuid(&family["parent"]);
    let period = w.period_at(w.site_a).await;
    let series = |t: Uuid, c: Uuid, roster: J| {
        let w = &w;
        async move {
            let mut b = W::series_body(w.site_a, period, (t, c), None, "2027-01-04T16:00:00Z");
            b["roster"] = roster;
            let (st, j) = w.req("POST", "/v1/series", &w.admin.clone(), Some(b)).await;
            assert_eq!(st, StatusCode::CREATED, "{j}");
            ids(&j["occurrences"])
        }
    };
    let occ = series(
        ta,
        child,
        json!([{ "party_id": child, "role": "beneficiary" }, { "party_id": ta, "role": "provider" }]),
    )
    .await;
    let occ2 = series(
        t2,
        child2,
        json!([{ "party_id": child2, "role": "beneficiary" }]),
    )
    .await;
    let list = |occ: Uuid, t: String| {
        let w = &w;
        async move {
            let p = format!("/v1/records/participation?f.occurrence_id={occ}");
            let (st, j) = w.req("GET", &p, &t, None).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j
        }
    };
    let row_of = |j: &J, party: Uuid| {
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["party_id"] == json!(party))
            .cloned()
            .unwrap_or_else(|| panic!("{party} in {j}"))
    };
    let coord = w.coord_a.clone();
    // Each roster row carries its session's provider.
    let staff = list(occ[0], coord.clone()).await;
    let crow = row_of(&staff, child);
    assert_eq!(
        crow["provider_id"],
        json!(ta),
        "a roster row carries its session's provider: {crow}"
    );
    let path = format!("/v1/records/participation/{}", crow["id"].as_str().unwrap());
    // The edge offers the attendance fields as its update.
    let (st, meta) = w.req("GET", "/v1/meta/participation", &coord, None).await;
    assert_eq!(st, StatusCode::OK, "{meta}");
    assert_eq!(
        meta["update_fields"],
        json!([
            "attendance",
            "absence_reason",
            "absence_reason_id",
            "attendance_note"
        ]),
        "{meta}"
    );
    let patch = |t: String, body: J| {
        let (w, path) = (&w, path.clone());
        async move { w.req("PATCH", &path, &t, Some(body)).await }
    };
    // The coordinator records the attendance.
    let (st, j) = patch(
        coord.clone(),
        json!({ "attendance": "present", "version": 1 }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["attendance"], json!("present"), "{j}");
    // The session's provider: every participant of their session, the edit flag on, and the write.
    let mine = list(occ[0], tok(ta)).await;
    assert_eq!(
        mine["total"],
        json!(2),
        "the session's provider lists every participant: {mine}"
    );
    let trow = row_of(&mine, child);
    assert_eq!(trow["_can"]["edit"], json!(true), "{trow}");
    let (st, j) = patch(
        tok(ta),
        json!({ "attendance": "absent_unexcused", "version": 2 }),
    )
    .await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("participation.absence_reason_required")
        ),
        "the rules hold on the edge: {j}"
    );
    let (st, j) = patch(
        tok(ta),
        json!({ "attendance": "absent_excused", "absence_reason": "illness", "attendance_note": "Called the family", "version": 2 }),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "the provider records the attendance: {j}"
    );
    assert_eq!(
        j["attendance_note"],
        json!("Called the family"),
        "the provider reads the staff note on their session: {j}"
    );
    // Presence, who takes part, the session and its provider are not the edge's to write, for anyone.
    for (field, value) in [
        ("joined_at", json!("2027-01-04T16:00:00Z")),
        ("left_at", json!("2027-01-04T17:00:00Z")),
        ("provider_id", json!(t2)),
        ("party_id", json!(t2)),
        ("occurrence_id", json!(occ2[0])),
    ] {
        for t in [coord.clone(), tok(ta)] {
            let (st, j) = patch(t, json!({ field: value, "version": 3 })).await;
            assert_eq!(
                (st, &j["code"], &j["params"]["field"]),
                (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    &json!("field.not_updatable"),
                    &json!(field)
                ),
                "{field} on the edge: {j}"
            );
        }
    }
    // Another tutor's session: none of its participants, and a write there answers like an unknown record.
    assert_eq!(list(occ2[0], tok(ta)).await["total"], json!(0));
    assert_eq!(list(occ[0], tok(t2)).await["total"], json!(0));
    let other = row_of(&list(occ2[0], tok(t2)).await, child2);
    let (st_o, j_o) = w
        .req(
            "PATCH",
            &format!(
                "/v1/records/participation/{}",
                other["id"].as_str().unwrap()
            ),
            &tok(ta),
            Some(json!({ "attendance": "present", "version": 1 })),
        )
        .await;
    let (st_u, j_u) = w
        .req(
            "PATCH",
            &format!("/v1/records/participation/{}", Uuid::now_v7()),
            &tok(ta),
            Some(json!({ "attendance": "present", "version": 1 })),
        )
        .await;
    assert_eq!((st_o, &j_o), (st_u, &j_u), "another tutor's participant");
    assert_eq!(st_o, StatusCode::NOT_FOUND);
    // The learner sees their own row, flag off, and may not write it; a parent sees nothing.
    let lrow = row_of(&list(occ[0], tok(child)).await, child);
    assert_eq!(lrow["_can"]["edit"], json!(false), "{lrow}");
    let (st, j) = patch(tok(child), json!({ "attendance": "present", "version": 3 })).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "the learner's own row: {j}");
    let (st, j) = patch(
        tok(parent),
        json!({ "attendance": "present", "version": 3 }),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "a parent: {j}");
    let d = w.ok("GET", &path, None).await;
    assert_eq!(
        (&d["attendance"], &d["version"]),
        (&json!("absent_excused"), &json!(3)),
        "refused writes change nothing: {d}"
    );
    // Presence still comes from joins: the join derivation updates the roster row, and a join of a party with no
    // row creates one carrying the session's provider, which that provider then reads.
    w.ok(
        "POST",
        "/test/webhooks/joined",
        Some(json!({ "occurrence_id": occ[0], "party_id": child, "at": "2027-01-04T16:01:00Z" })),
    )
    .await;
    assert!(w.ok("GET", &path, None).await["joined_at"].is_string());
    w.ok(
        "POST",
        "/test/webhooks/joined",
        Some(json!({ "occurrence_id": occ2[0], "party_id": t2, "at": "2027-01-04T16:02:00Z" })),
    )
    .await;
    let theirs = list(occ2[0], tok(t2)).await;
    assert_eq!(theirs["total"], json!(2), "{theirs}");
    assert_eq!(
        row_of(&theirs, t2)["provider_id"],
        json!(t2),
        "a row created by a join carries the session's provider: {theirs}"
    );
    // Through the kernel: a participation names its session's provider or none, and keeps it; the session keeps
    // its provider.
    let ctx = kernel_api::RequestCtx::user(w.tenant, ActorId(w.admin_id));
    let k = w.s.kernel.as_ref();
    let create = |provider: Uuid| {
        kernel_api::Records::create(
            k,
            &ctx,
            "participations",
            kernel_api::Record::from([
                ("occurrence_id".to_string(), Value::Uuid(occ[1])),
                ("site_id".to_string(), Value::Uuid(w.site_a)),
                ("party_id".to_string(), Value::Uuid(parent)),
                ("role".to_string(), Value::Text("observer".into())),
                ("provider_id".to_string(), Value::Uuid(provider)),
            ]),
        )
    };
    let r = create(t2).await;
    assert_eq!(
        refusal_code(&r.map(|_| json!(null))),
        "participation.provider_not_the_session"
    );
    let made = create(ta).await.expect("the session's provider");
    let Some(Value::Uuid(made_id)) = made.get("id").cloned() else {
        panic!("{made:?}")
    };
    let r = kernel_api::Records::update(
        k,
        &ctx,
        "participations",
        kernel_api::RecordId(made_id),
        kernel_api::Record::from([
            ("provider_id".to_string(), Value::Uuid(t2)),
            ("version".to_string(), Value::Int(1)),
        ]),
    )
    .await;
    assert_eq!(refusal_code(&r.map(|_| json!(null))), "field.not_updatable");
    let o = w
        .ok("GET", &format!("/v1/records/occurrence/{}", occ[2]), None)
        .await;
    let r = kernel_api::Records::update(
        k,
        &ctx,
        "occurrences",
        kernel_api::RecordId(occ[2]),
        kernel_api::Record::from([
            ("provider_id".to_string(), Value::Uuid(t2)),
            (
                "version".to_string(),
                Value::Int(o["version"].as_i64().unwrap()),
            ),
        ]),
    )
    .await;
    assert_eq!(refusal_code(&r.map(|_| json!(null))), "field.locked");
    w.done().await;
}

impl W {
    /// The network coordinator's write of `fields` on a participation through the kernel.
    async fn participation_update(
        &self,
        id: &J,
        version: i64,
        fields: &[(&str, Value)],
    ) -> Result<J, kernel_api::PortError> {
        let mut rec: kernel_api::Record = fields
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        rec.insert("version".into(), Value::Int(version));
        let ctx = kernel_api::RequestCtx::user(self.tenant, ActorId(self.admin_id));
        kernel_api::Records::update(
            self.s.kernel.as_ref(),
            &ctx,
            "participations",
            kernel_api::RecordId(uuid(id)),
            rec,
        )
        .await
        .map(|_| json!(null))
    }
}

/// The events of a level are found among the others, those planned for several levels too.
#[tokio::test]
async fn sessions_are_filtered_by_level() {
    let Some(w) = world().await else { return };
    let who = w.people(w.site_a).await;
    let mut levels = vec![];
    for _ in 0..2 {
        let id = Uuid::now_v7();
        w.db.exec(&format!(
            "INSERT INTO ref_items (tenant_id, id, kind, code, label, status)
             VALUES ('{}', '{id}', 'level', '{id}', 'Level', 'active')",
            w.tenant.0
        ))
        .await;
        levels.push(id);
    }
    let mut made = vec![];
    for (day, of) in [(2, json!(levels)), (3, json!([levels[1]])), (4, J::Null)] {
        let (from, to) = (
            format!("2027-03-{day:02}T09:00:00Z"),
            format!("2027-03-{day:02}T12:00:00Z"),
        );
        let mut b = W::occ_body(w.site_a, who, None, &from, &to);
        b["kind"] = json!("field_event");
        b["organisers"] = json!([who.0]);
        if !of.is_null() {
            b["level_ids"] = of;
        }
        made.push(w.occ_ok(b).await["id"].clone());
    }
    let found = async |level: Uuid| {
        let f = format!(
            "%7B%22field%22:%22level_ids%22,%22op%22:%22contains_any%22,%22values%22:[%22{level}%22]%7D"
        );
        let path = format!("/v1/records/occurrence?limit=50&sort=starts_at&filter={f}");
        let (st, j) = w.req("GET", &path, &w.admin, None).await;
        assert!(st.is_success(), "THE SESSIONS OF A LEVEL: {j}");
        let all = j["items"].as_array().unwrap().iter();
        all.map(|o| o["id"].clone()).collect::<Vec<_>>()
    };
    assert_eq!(found(levels[0]).await, made[..1]);
    assert_eq!(found(levels[1]).await, made[..2]);
    assert!(found(Uuid::now_v7()).await.is_empty());
}

/// The summaries list names the school and the activity of each event, and follows the event when somebody changes its
/// activity, who may have no right on the summary (a remote coordinator on a remote event).
#[tokio::test]
async fn a_summary_names_its_events_school_and_activity() {
    let Some(w) = world().await else { return };
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let who = w.people(w.site_a).await;
    let remote = Uuid::new_v4();
    w.db.bootstrap_member(
        w.tenant,
        ActorId(remote),
        w.site_a,
        "remote_coordinator",
        &[w.site_a],
    )
    .await;
    let activity = |name: &str| {
        let (w, name, id) = (&w, name.to_string(), Uuid::now_v7());
        async move {
            w.db.exec(&format!(
                "INSERT INTO ref_items (tenant_id, id, kind, code, label, status)
                 VALUES ('{}', '{id}', 'activity', '{id}', '{name}', 'active')",
                w.tenant.0
            ))
            .await;
            id
        }
    };
    let (chess, robots) = (activity("Chess").await, activity("Robots").await);
    let mut b = W::occ_body(
        w.site_a,
        who,
        None,
        "2027-03-02T09:00:00Z",
        "2027-03-02T12:00:00Z",
    );
    b["kind"] = json!("field_event");
    b["organisers"] = json!([who.0]);
    b["delivery_mode"] = json!("remote");
    b["activity_id"] = json!(chess);
    let ev = w.occ_ok(b).await;
    let id = ev["id"].as_str().unwrap();
    w.ok(
        "POST",
        "/test/clock",
        Some(json!({ "set": "2027-03-02T09:05:00Z" })),
    )
    .await;
    w.ok("POST", "/test/timers/run", None).await;
    let summary = async || {
        let path = format!("/v1/records/event_summary?f.occurrence_id={id}");
        let j = w.ok("GET", &path, None).await;
        assert_eq!(j["items"].as_array().unwrap().len(), 1, "{j}");
        j["items"][0].clone()
    };
    let s = summary().await;
    let school = w
        .ok("GET", &format!("/v1/records/org_unit/{}", w.site_a), None)
        .await;
    assert_eq!(
        (&s["site_label"], &s["activity_label"]),
        (&school["name"], &json!("Chess")),
        "THE SUMMARY NAMES ITS SCHOOL AND ACTIVITY: {s}"
    );
    let one = format!("/v1/records/event_summary/{}", s["id"].as_str().unwrap());
    let (st, _) = w.req("GET", &one, &tok(remote), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "they read no summary");
    // The route asks more of whoever sets an activity; the event's own rights let them change the record.
    let theirs = RequestCtx::user(w.tenant, ActorId(remote));
    let at = RecordId(Uuid::parse_str(id).unwrap());
    let now = w.s.kernel.get(&theirs, "occurrences", at).await.unwrap();
    let to = Record::from([
        ("activity_id".to_string(), Value::Uuid(robots)),
        ("version".to_string(), now["version"].clone()),
    ]);
    let done = w.s.kernel.update(&theirs, "occurrences", at, to).await;
    done.unwrap_or_else(|e| panic!("THE REMOTE COORDINATOR'S CHANGE: {e:?}"));
    let s = summary().await;
    assert_eq!(
        (&s["activity_id"], &s["activity_label"]),
        (&json!(robots), &json!("Robots")),
        "THE SUMMARY FOLLOWS THE EVENT: {s}"
    );
    let by_hand = json!({ "activity_id": chess, "version": s["version"] });
    let (st, j) = w.req("PATCH", &one, &w.admin, Some(by_hand)).await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("record.module_only")
        ),
        "THE ACTIVITY SET BY HAND: {j}"
    );
}

/// G46 (RULE-SYN-001..003): a field event's summary opens, empty, when the event starts, and an event that never
/// started has none. Its provider and staff in scope write it through its commands only: `fill_in` keeps the first
/// writer and time, `rewrite` changes the text and keeps them, a blank text is refused. Another tutor, the family
/// and a coordinator of another site read it like an unknown id, and so does another agency's manager.
#[tokio::test]
async fn a_field_event_opens_its_summary_when_it_starts_and_keeps_its_first_writer() {
    let Some(w) = world().await else { return };
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let (ta, child) = w.people(w.site_a).await;
    let (other_ta, _) = w.people(w.site_a).await;
    let (org, _) = w.people(w.site_a).await;
    let coord_b = Uuid::new_v4();
    w.db.bootstrap_member(
        w.tenant,
        ActorId(coord_b),
        w.site_b,
        "coordinator",
        &[w.site_b],
    )
    .await;
    let event = |start: &str, end: &str| {
        let mut b = W::occ_body(w.site_a, (ta, child), None, start, end);
        b["kind"] = json!("field_event");
        b["organisers"] = json!([org]);
        b
    };
    let ev = w
        .occ_ok(event("2027-03-02T09:00:00Z", "2027-03-02T12:00:00Z"))
        .await;
    let skipped = w
        .occ_ok(event("2027-03-03T09:00:00Z", "2027-03-03T12:00:00Z"))
        .await;
    let clock = |t: &'static str| {
        let w = &w;
        async move {
            w.ok("POST", "/test/clock", Some(json!({ "set": t }))).await;
            w.ok("POST", "/test/timers/run", None).await;
        }
    };
    let summaries = |occ: &J, who: Uuid| {
        let (w, t) = (&w, tok(who));
        let path = format!(
            "/v1/records/event_summary?f.occurrence_id={}",
            occ["id"].as_str().unwrap()
        );
        async move {
            let (st, j) = w.req("GET", &path, &t, None).await;
            assert_eq!(st, StatusCode::OK, "{path}: {j}");
            j["items"].as_array().unwrap().clone()
        }
    };
    let command = |id: &J, name: &str, who: Uuid, text: &str| {
        let (w, t) = (&w, tok(who));
        let path = format!("/v1/records/event_summary/{}/{name}", id.as_str().unwrap());
        let body = json!({ "inputs": { "text": text } });
        async move { w.req("POST", &path, &t, Some(body)).await }
    };
    let read = |id: &J, who: Uuid| {
        let (w, t) = (&w, tok(who));
        let path = format!("/v1/records/event_summary/{}", id.as_str().unwrap());
        async move { w.req("GET", &path, &t, None).await }
    };
    // Before the event starts: no summary.
    assert!(summaries(&ev, w.admin_id).await.is_empty(), "not started");
    // It starts: one empty summary with the event's title, opened once however often the status is derived.
    clock("2027-03-02T09:05:00Z").await;
    w.ok("POST", "/test/timers/run", None).await;
    let got = summaries(&ev, w.admin_id).await;
    assert_eq!(got.len(), 1, "one summary once the event starts: {got:?}");
    let s = got[0].clone();
    assert_eq!(
        (
            &s["status"],
            &s["text"],
            &s["filled_by"],
            &s["occurrence_title"]
        ),
        (&json!("to_fill"), &J::Null, &J::Null, &ev["title"]),
        "{s}"
    );
    // The second event goes straight from planned to done: it was never under way, so it has no summary.
    clock("2027-03-03T13:00:00Z").await;
    assert_eq!(
        w.ok(
            "GET",
            &format!("/v1/records/occurrence/{}", skipped["id"].as_str().unwrap()),
            None
        )
        .await["status"],
        json!("done")
    );
    assert!(
        summaries(&skipped, w.admin_id).await.is_empty(),
        "event summary of an event that never started"
    );
    // Nobody creates or writes one by hand: no create, no generic update of the text.
    let (st, j) = w
        .req(
            "POST",
            "/v1/records/event_summary",
            &w.admin.clone(),
            Some(json!({ "occurrence_id": skipped["id"], "site_id": w.site_a, "provider_id": ta })),
        )
        .await;
    assert!(!st.is_success(), "created by hand: {st} {j}");
    assert!(
        summaries(&skipped, w.admin_id).await.is_empty(),
        "still none"
    );
    let path = format!("/v1/records/event_summary/{}", s["id"].as_str().unwrap());
    let (st, j) = w
        .req(
            "PATCH",
            &path,
            &tok(ta),
            Some(json!({ "text": "by hand", "version": s["version"] })),
        )
        .await;
    assert!(!st.is_success(), "a generic write of the text: {st} {j}");
    // Another tutor, the family and another site's coordinator read it like an unknown id, and cannot fill it.
    let unknown = read(&json!(Uuid::now_v7().to_string()), w.admin_id).await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND, "{unknown:?}");
    for (who, name) in [
        (other_ta, "another tutor"),
        (child, "the family"),
        (coord_b, "another site's coordinator"),
    ] {
        assert_eq!(
            read(&s["id"], who).await,
            unknown,
            "event summary read out of scope by {name}"
        );
        assert!(
            summaries(&ev, who).await.is_empty(),
            "event summary listed out of scope by {name}"
        );
        let (st, j) = command(&s["id"], "fill_in", who, "Not mine").await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "event summary filled out of scope by {name}: {j}"
        );
    }
    // Another agency: a manager there (the same role that reads it here, the control) reads, lists and fills our
    // summary like an unknown id; only the tenant tells them apart.
    let our_manager = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(our_manager), w.site_a, "manager", &[])
        .await;
    let (st, j) = read(&s["id"], our_manager).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "control: a manager of our agency reads it: {j}"
    );
    let other = TenantId(Uuid::new_v4());
    w.db.add_tenant(other, true).await;
    let other_site = Uuid::new_v4();
    w.db.add_org(other, &[(other_site, None)]).await;
    let stranger = Uuid::new_v4();
    w.db.bootstrap_member(other, ActorId(stranger), other_site, "manager", &[])
        .await;
    let stok = w.s.auth.issue(other, ActorId(stranger), 3600).unwrap();
    let one = format!("/v1/records/event_summary/{}", s["id"].as_str().unwrap());
    let (st, j) = w.req("GET", &one, &stok, None).await;
    assert_eq!(
        (st, &j),
        (unknown.0, &unknown.1),
        "event summary read by another agency's manager"
    );
    let (st, j) = w
        .req("GET", "/v1/records/event_summary?limit=200", &stok, None)
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        j["items"],
        json!([]),
        "event summary listed by another agency's manager"
    );
    let (st, j) = w
        .req(
            "POST",
            &format!("{one}/fill_in"),
            &stok,
            Some(json!({ "inputs": { "text": "Not ours" } })),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::NOT_FOUND,
        "event summary filled by another agency's manager: {j}"
    );
    // A blank text is refused: a summary is filled exactly when its text is not blank.
    let (st, j) = command(&s["id"], "fill_in", ta, "   ").await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("command.input_required")
        ),
        "a blank summary: {j}"
    );
    // The event's provider fills it: first writer and time kept.
    let (st, j) = command(&s["id"], "fill_in", ta, "The visit went well").await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, first) = read(&s["id"], ta).await;
    assert_eq!(
        (&first["status"], &first["text"], &first["filled_by"]),
        (
            &json!("filled"),
            &json!("The visit went well"),
            &json!(ta.to_string())
        ),
        "{first}"
    );
    assert!(first["filled_at"].is_string(), "{first}");
    // Filled once: a second fill is refused. A coordinator of the site rewrites the text later; the first writer
    // and time stay.
    let (st, _) = command(&s["id"], "fill_in", w.coord_a_id, "Again").await;
    assert!(!st.is_success(), "filled twice");
    clock("2027-03-04T10:00:00Z").await;
    let (st, j) = command(
        &s["id"],
        "rewrite",
        w.coord_a_id,
        "The visit went very well",
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, after) = read(&s["id"], w.coord_a_id).await;
    assert_eq!(
        (&after["text"], &after["filled_by"], &after["filled_at"]),
        (
            &json!("The visit went very well"),
            &first["filled_by"],
            &first["filled_at"]
        ),
        "event summary keeps its first writer: {after}"
    );
    let (st, j) = command(&s["id"], "rewrite", ta, " ").await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("command.input_required")
        ),
        "blanked later: {j}"
    );
    w.done().await;
}

/// Review of kernel#56 (SHOULD): a command whose `from` lists no state can never run, so a command cascade to it
/// touches nothing. With a pack (in memory, this test only) whose joint move also cascades to such a command on the
/// children, the joint move still succeeds and moves its children as before.
#[tokio::test]
async fn a_cascade_to_a_command_that_never_runs_touches_nothing() {
    let m = pack_with(&[
        (
            "packs/tutoring/blueprints/occurrence.yaml",
            "\ncascades:\n",
            "\ncascades:\n  - { relation: children, command: move, run: hold }\n",
        ),
        (
            "packs/tutoring/blueprints/occurrence.yaml",
            "\ncommands:\n",
            "\ncommands:\n  hold: { label: command.occurrence.cancel, from: [], to: planned, by: [user] }\n",
        ),
        (
            "packs/tutoring/modules/scheduling.yaml",
            "commands: [occurrence.cancel, occurrence.move,",
            "commands: [occurrence.cancel, occurrence.move, occurrence.hold,",
        ),
    ]);
    let Some(w) = world_on(m).await else { return };
    let (parent, kids) = w
        .joint_with(
            &[w.site_a, w.site_a],
            ("2026-12-09T16:00:00Z", "2026-12-09T17:00:00Z"),
        )
        .await;
    let (st, j) = w
        .req(
            "POST",
            &format!(
                "/v1/commands/occurrences/{}/move",
                parent["id"].as_str().unwrap()
            ),
            &w.admin.clone(),
            Some(mv("2026-12-10T16:00:00Z", "2026-12-10T17:00:00Z")),
        )
        .await;
    assert!(
        st.is_success(),
        "a cascade to a command that can never run refused the joint move: {st} {j}"
    );
    for k in &kids {
        let o = w.get(&k["id"]).await;
        assert_eq!(o["starts_at"], json!("2026-12-10T16:00:00Z"), "{o}");
    }
    w.done().await;
}

/// G-PCB-5: the preview of `occurrences.create` reports, before saving, each person's declared availability for the
/// slot (available, unavailable, unknown); a clash with another session still refuses the preview as it refuses the
/// save. Windows are read under the caller's own view and in the caller's agency: one the caller may not read counts
/// as not declared.
#[tokio::test]
async fn the_create_preview_reports_each_persons_availability() {
    let Some(w) = world().await else { return };
    let (ta, child) = w.people(w.site_a).await;
    // Tuesday 2 March 2027, 16:00 to 17:00 UTC.
    let body = W::occ_body(
        w.site_a,
        (ta, child),
        None,
        "2027-03-02T16:00:00Z",
        "2027-03-02T17:00:00Z",
    );
    let window = |site: Uuid,
                  party: Uuid,
                  kind: &str,
                  weekday: Option<&str>,
                  from: i64,
                  to: i64| {
        let w = &w;
        let weekday = weekday.map_or("NULL".to_string(), |d| format!("'{d}'"));
        let kind = kind.to_string();
        async move {
            w.db.exec(&format!(
                "INSERT INTO availabilities (tenant_id, id, site_id, party_id, kind, weekday, start_minute, end_minute,
                   valid_from, valid_until, time_zone, status)
                 VALUES ('{}', '{}', '{site}', '{party}', '{kind}', {weekday}, {from}, {to}, '2027-01-01',
                   '2027-06-30', 'UTC', 'active')",
                w.tenant.0,
                Uuid::now_v7()
            ))
            .await;
        }
    };
    let preview = |tok: String, b: J| {
        let w = &w;
        async move {
            w.req("POST", "/v1/occurrences?dry_run=true", &tok, Some(b))
                .await
        }
    };
    let checks = |tok: String| {
        let b = body.clone();
        async move {
            let (st, j) = preview(tok, b).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            assert_eq!(j["dry_run"], json!(true), "{j}");
            j["checks"].clone()
        }
    };
    let state = |c: &J, who: &str| c[who]["state"].clone();
    // Nothing declared: unknown for both.
    let c = checks(w.admin.clone()).await;
    assert_eq!(
        (state(&c, "provider_id"), state(&c, "beneficiary_id")),
        (json!("unknown"), json!("unknown")),
        "nothing declared: {c}"
    );
    // The tutor's Tuesday window covers the slot; the pupil's covers only part of it.
    window(w.site_a, ta, "available", Some("tue"), 15 * 60, 18 * 60).await;
    window(
        w.site_a,
        child,
        "available",
        Some("tue"),
        16 * 60 + 30,
        18 * 60,
    )
    .await;
    let c = checks(w.admin.clone()).await;
    assert_eq!(
        (state(&c, "provider_id"), state(&c, "beneficiary_id")),
        (json!("available"), json!("unavailable")),
        "declared windows: {c}"
    );
    // Another agency's exception for the same actor (actor ids are shared across agencies) covering the slot: ours
    // still reads the tutor available; the same exception in our agency (below) reads unavailable, the control.
    let other = TenantId(Uuid::new_v4());
    w.db.add_tenant(other, true).await;
    let other_site = Uuid::new_v4();
    w.db.add_org(other, &[(other_site, None)]).await;
    w.db.exec(&format!(
        "INSERT INTO availabilities (tenant_id, id, site_id, party_id, kind, weekday, start_minute, end_minute,
           valid_from, valid_until, time_zone, status)
         VALUES ('{}', '{}', '{other_site}', '{ta}', 'unavailable', NULL, 0, 0, '2027-01-01', '2027-06-30', 'UTC',
           'active')",
        other.0,
        Uuid::now_v7()
    ))
    .await;
    let c = checks(w.admin.clone()).await;
    assert_eq!(
        state(&c, "provider_id"),
        json!("available"),
        "availability read in our agency only: {c}"
    );
    // An exception of the tutor's at a site the site-A coordinator does not see: the admin (who sees both sites)
    // reads the tutor unavailable, the coordinator still reads the window they see only.
    window(w.site_b, ta, "unavailable", None, 0, 0).await;
    let c = checks(w.admin.clone()).await;
    assert_eq!(
        state(&c, "provider_id"),
        json!("unavailable"),
        "an exception: {c}"
    );
    let c = checks(w.coord_a.clone()).await;
    assert_eq!(
        state(&c, "provider_id"),
        json!("available"),
        "availability read under the caller's own view: {c}"
    );
    // Nothing was saved by the previews; a session in the same slot then makes the tutor busy: the preview is
    // refused as the save is.
    let mut other = W::occ_body(
        w.site_a,
        (ta, w.people(w.site_a).await.1),
        None,
        "2027-03-02T16:30:00Z",
        "2027-03-02T17:30:00Z",
    );
    other["title"] = json!("Physics");
    w.occ_ok(other).await;
    let (st, j) = preview(w.admin.clone(), body.clone()).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::CONFLICT, &json!("occurrence.conflict")),
        "a busy tutor blocks: {j}"
    );
    w.done().await;
}

/// G-PCB-5: the create preview also checks the room's capacity against the people expected (its places when it has
/// a cap, else its one beneficiary), and a slot's proposals, best first, name their tutor under the reader's view, so
/// they serve as a picker of tutors.
#[tokio::test]
async fn the_create_preview_checks_the_room_and_proposals_name_their_tutor() {
    let Some(w) = world().await else { return };
    let (ta, child) = w.people(w.site_a).await;
    let room = w.room(w.site_a, "Room 1").await;
    // Tuesday 2 March 2027, 16:00 to 17:00 UTC.
    let mut body = W::occ_body(
        w.site_a,
        (ta, child),
        Some(room),
        "2027-03-02T16:00:00Z",
        "2027-03-02T17:00:00Z",
    );
    let room_check = |b: J| {
        let w = &w;
        async move {
            let (st, j) = w
                .req("POST", "/v1/occurrences?dry_run=true", &w.admin, Some(b))
                .await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["checks"]["classroom_id"].clone()
        }
    };
    // The room holds 1: one beneficiary fits, a session with 3 places does not; no room, no check.
    assert_eq!(
        room_check(body.clone()).await,
        json!({ "seats": 1, "expected": 1, "fits": true }),
        "one beneficiary in a room for one"
    );
    body["max_participants"] = json!(3);
    assert_eq!(
        room_check(body.clone()).await,
        json!({ "seats": 1, "expected": 3, "fits": false }),
        "room capacity checked before saving"
    );
    body["classroom_id"] = J::Null;
    assert_eq!(room_check(body).await, J::Null, "no room, no room check");
    // The slot's proposals as a picker of tutors: best score first, each naming its tutor.
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id)
         VALUES ('{}', '{}', '{}', 'Ann', 'Doe', 'tutor', '{ta}')",
        w.tenant.0,
        Uuid::now_v7(),
        w.site_a
    ))
    .await;
    let service = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO service_types (tenant_id, id, name, status) VALUES ('{}', '{service}', 'Tutoring', 'active')",
        w.tenant.0
    ))
    .await;
    for (score, weekday) in [(5, "tue"), (9, "wed")] {
        w.db.exec(&format!(
            "INSERT INTO proposals (tenant_id, id, site_id, title, service_type_id, delivery_mode, provider_id,
               beneficiary_id, weekday, start_minute, end_minute, starts_on, score, reasons, expires_at, status)
             VALUES ('{}', '{}', '{}', 'Maths', '{service}', 'in_person', '{ta}', '{child}', '{weekday}', 960, 1020,
               '2027-03-02', {score}, '[]', '2027-04-01T00:00:00Z', 'proposed')",
            w.tenant.0,
            Uuid::now_v7(),
            w.site_a
        ))
        .await;
    }
    let j = w
        .ok(
            "GET",
            &format!(
                "/v1/records/proposal?f.beneficiary_id={child}&f.status=proposed&f.weekday=tue&f.start_minute=960&sort=-score"
            ),
            None,
        )
        .await;
    let picked: Vec<(J, J)> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["provider_id"].clone(), p["provider_label"].clone()))
        .collect();
    assert_eq!(
        picked,
        vec![(json!(ta.to_string()), json!("Ann Doe"))],
        "the slot's proposals name their tutor: {j}"
    );
    w.done().await;
}

/// G57: a coordinator adds a participant to a planned session (`POST /v1/occurrences/{id}/participants`): the row is
/// listed with the session's participants and has its history. Refused: a role that is not a participation role, a
/// party the writer does not see (an unknown id, a member of another site, another agency's person alike), a session
/// that is no longer planned (cancelled), and a party already there. A session the writer does not see answers as an
/// unknown one, whatever the body; the session's tutor and its learner add nobody.
#[tokio::test]
async fn a_coordinator_adds_a_participant_to_a_planned_session() {
    let Some(w) = world().await else { return };
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let (ta, child) = w.people(w.site_a).await;
    let (organiser, _) = w.people(w.site_a).await;
    let (site_b_tutor, _) = w.people(w.site_b).await;
    let o = w
        .occ_ok(W::occ_body(
            w.site_a,
            (ta, child),
            None,
            "2027-02-01T16:00:00Z",
            "2027-02-01T17:00:00Z",
        ))
        .await;
    let ob = w
        .occ_ok(W::occ_body(
            w.site_b,
            (site_b_tutor, child),
            None,
            "2027-02-03T16:00:00Z",
            "2027-02-03T17:00:00Z",
        ))
        .await;
    let add = |occ: &J, t: String, body: J| {
        let path = format!("/v1/occurrences/{}/participants", occ.as_str().unwrap());
        let w = &w;
        async move { w.req("POST", &path, &t, Some(body)).await }
    };
    let code = |j: &J| j["code"].as_str().unwrap_or_default().to_string();
    let listed = |occ: &J| {
        let path = format!(
            "/v1/records/participation?f.occurrence_id={}",
            occ.as_str().unwrap()
        );
        let w = &w;
        async move {
            w.ok("GET", &path, None).await["items"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        }
    };
    let before = listed(&o["id"]).await.len();
    // A preview writes nothing.
    let (st, j) = w
        .req(
            "POST",
            &format!(
                "/v1/occurrences/{}/participants?dry_run=true",
                o["id"].as_str().unwrap()
            ),
            &w.admin.clone(),
            Some(json!({ "party_id": organiser, "role": "organiser" })),
        )
        .await;
    assert_eq!((st, &j["dry_run"]), (StatusCode::OK, &json!(true)), "{j}");
    assert_eq!(
        listed(&o["id"]).await.len(),
        before,
        "a preview added a participant"
    );
    // The coordinator of the site adds an organiser: the row is the session's, with its history.
    let (st, j) = add(
        &o["id"],
        w.coord_a.clone(),
        json!({ "party_id": organiser, "role": "organiser" }),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "the coordinator adds a participant: {j}"
    );
    let rows = listed(&o["id"]).await;
    assert_eq!(rows.len(), before + 1, "{rows:?}");
    let row = rows
        .iter()
        .find(|r| r["party_id"] == json!(organiser))
        .expect("the added row");
    assert_eq!(
        (&row["role"], &row["provider_id"]),
        (&json!("organiser"), &json!(ta)),
        "{row}"
    );
    let trail = w
        .ok(
            "GET",
            &format!("/v1/history/participation/{}", row["id"].as_str().unwrap()),
            None,
        )
        .await;
    assert!(
        !trail["items"].as_array().unwrap().is_empty(),
        "the added participant has no history: {trail}"
    );
    // Twice: the store keeps one participation per party and session.
    let (st, j) = add(
        &o["id"],
        w.coord_a.clone(),
        json!({ "party_id": organiser, "role": "organiser" }),
    )
    .await;
    assert!(st.is_client_error(), "a party added twice: {st} {j}");
    assert_eq!(
        listed(&o["id"]).await.len(),
        before + 1,
        "a party added twice is listed twice"
    );
    // A role that is not a participation role.
    let (st, j) = add(
        &o["id"],
        w.coord_a.clone(),
        json!({ "party_id": organiser, "role": "admin" }),
    )
    .await;
    assert_eq!(
        (st, code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "occurrence.participant_role".into()
        ),
        "an unknown role: {j}"
    );
    // A party the writer does not see: an unknown id, a member of another site, another agency's person alike.
    let (st_u, j_u) = add(
        &o["id"],
        w.coord_a.clone(),
        json!({ "party_id": Uuid::now_v7(), "role": "beneficiary" }),
    )
    .await;
    assert_eq!(
        (st_u, code(&j_u)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "occurrence.participant_not_a_member".into()
        ),
        "a party nobody sees is not a member: {j_u}"
    );
    let (st_b, j_b) = add(
        &o["id"],
        w.coord_a.clone(),
        json!({ "party_id": site_b_tutor, "role": "beneficiary" }),
    )
    .await;
    assert_eq!(
        (st_b, &j_b),
        (st_u, &j_u),
        "a member of another site the writer does not see"
    );
    let elsewhere = TenantId(Uuid::new_v4());
    w.db.add_tenant(elsewhere, true).await;
    let site = Uuid::new_v4();
    w.db.add_org(elsewhere, &[(site, None)]).await;
    let outsider = Uuid::new_v4();
    w.db.bootstrap_member(elsewhere, ActorId(outsider), site, "tutor", &[])
        .await;
    let (st_x, j_x) = add(
        &o["id"],
        w.coord_a.clone(),
        json!({ "party_id": outsider, "role": "beneficiary" }),
    )
    .await;
    assert_eq!((st_x, &j_x), (st_u, &j_u), "another agency's person");
    // A session the writer does not see: as an unknown session, whatever the body says.
    let (st_s, j_s) = add(
        &ob["id"],
        w.coord_a.clone(),
        json!({ "party_id": organiser, "role": "organiser" }),
    )
    .await;
    let (st_n, j_n) = add(
        &json!(Uuid::now_v7().to_string()),
        w.coord_a.clone(),
        json!({ "party_id": organiser, "role": "organiser" }),
    )
    .await;
    assert_eq!(st_n, StatusCode::NOT_FOUND, "{j_n}");
    assert_eq!(
        (st_s, &j_s),
        (st_n, &j_n),
        "another site's session is reached"
    );
    let (st_sx, j_sx) = add(
        &ob["id"],
        w.coord_a.clone(),
        json!({ "party_id": Uuid::now_v7(), "role": "organiser" }),
    )
    .await;
    assert_eq!(
        (st_sx, &j_sx),
        (st_n, &j_n),
        "another site's session with an unknown party tells about the party"
    );
    // The session's tutor and its learner add nobody, not even a party they see (themselves): Cedar refuses the
    // create, after the session and the party checks held.
    for (who, what) in [(ta, "the session's tutor"), (child, "the learner")] {
        let (st, j) = add(
            &o["id"],
            tok(who),
            json!({ "party_id": who, "role": "organiser" }),
        )
        .await;
        assert_eq!(
            (st, code(&j)),
            (StatusCode::FORBIDDEN, "access.forbidden".into()),
            "{what} adds themselves as a participant: {j}"
        );
    }
    assert_eq!(
        listed(&o["id"]).await.len(),
        before + 1,
        "a refused add wrote a participant"
    );
    // Cancelled: no longer open.
    let (st, j) = w
        .req(
            "POST",
            &format!(
                "/v1/commands/occurrences/{}/cancel",
                o["id"].as_str().unwrap()
            ),
            &w.admin.clone(),
            Some(json!({ "inputs": { "reason": "site_closed" } })),
        )
        .await;
    assert!(st.is_success(), "{j}");
    let (other, _) = w.people(w.site_a).await;
    let (st, j) = add(
        &o["id"],
        w.coord_a.clone(),
        json!({ "party_id": other, "role": "organiser" }),
    )
    .await;
    assert_eq!(
        (st, code(&j), &j["params"]["status"]),
        (
            StatusCode::CONFLICT,
            "occurrence.not_open".into(),
            &json!("cancelled")
        ),
        "a cancelled session takes a participant: {j}"
    );
}

/// Row k-video-join-who: besides the session's participants, an organiser (who may not even see the session), a
/// guardian of its pupil, and staff in scope on a meeting join; a guardian of another child, staff of another site and
/// staff on a session that is not a meeting answer as unknown, inside the window and before it.
#[tokio::test]
async fn join_link_for_organisers_guardians_and_staff_on_meetings() {
    let Some(w) = world().await else { return };
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let (ta, _) = w.people(w.site_a).await;
    let (organiser, _) = w.people(w.site_a).await;
    let family = |site: Uuid| {
        let w = &w;
        async move {
            let f = w
                .ok(
                    "POST",
                    "/test/scenarios/family_with_child",
                    Some(json!({ "site": site })),
                )
                .await;
            (uuid(&f["parent"]), uuid(&f["child"]))
        }
    };
    let (parent, child) = family(w.site_a).await;
    let (other_parent, other_child) = family(w.site_a).await;
    // An organiser who is also a guardian of the session's pupil, and acts for them.
    let (organising_parent, _) = family(w.site_a).await;
    w.db.add_guardian(w.tenant, ActorId(organising_parent), w.site_a, &[child])
        .await;
    // A tutor with a participation of another role than an organiser's.
    let (bystander, _) = w.people(w.site_a).await;
    // A coordinator of the site who is also a guardian, of another child: sees the session, may not join it.
    let coord_guardian = Uuid::new_v4();
    w.db.bootstrap_member(
        w.tenant,
        ActorId(coord_guardian),
        w.site_a,
        "coordinator",
        &[w.site_a],
    )
    .await;
    w.db.add_guardian(w.tenant, ActorId(coord_guardian), w.site_a, &[other_child])
        .await;
    let coord_b = Uuid::new_v4();
    w.db.bootstrap_member(
        w.tenant,
        ActorId(coord_b),
        w.site_b,
        "coordinator",
        &[w.site_b],
    )
    .await;
    let url = "https://video.example.test/room-who";
    let with_room = |id: Uuid| {
        let w = &w;
        async move {
            let r: kernel_api::Record = [
                ("id".to_string(), Value::Uuid(Uuid::now_v7())),
                ("occurrence_id".to_string(), Value::Uuid(id)),
                ("room_id".to_string(), Value::Text("room-who".into())),
                ("join_url".to_string(), Value::Text(url.into())),
            ]
            .into_iter()
            .collect();
            let flow = kernel_api::RequestCtx::system(w.tenant, kernel_api::Cause::Flow);
            kernel_api::Records::create(w.s.kernel.as_ref(), &flow, "occurrence_rooms", r)
                .await
                .expect("a room opened by a video adapter");
        }
    };
    let mut body = W::occ_body(
        w.site_a,
        (ta, child),
        None,
        "2027-03-01T16:00:00Z",
        "2027-03-01T17:00:00Z",
    );
    body["organisers"] = json!([organiser, organising_parent]);
    let tutorial = uuid(&w.occ_ok(body).await["id"]);
    with_room(tutorial).await;
    w.ok(
        "POST",
        &format!("/v1/occurrences/{tutorial}/participants"),
        Some(json!({ "party_id": bystander, "role": "beneficiary" })),
    )
    .await;
    let mut body = W::occ_body(
        w.site_a,
        (ta, child),
        None,
        "2027-03-02T16:00:00Z",
        "2027-03-02T17:00:00Z",
    );
    body["kind"] = json!("meeting");
    let meeting = uuid(&w.occ_ok(body).await["id"]);
    with_room(meeting).await;
    let join = |id: Uuid, who: Uuid| {
        let path = format!("/v1/occurrences/{id}/join");
        let w = &w;
        let t = tok(who);
        async move { w.req("GET", &path, &t, None).await }
    };
    let at = |t: &'static str| {
        let w = &w;
        async move { w.ok("POST", "/test/clock", Some(json!({ "set": t }))).await }
    };
    let unknown = join(Uuid::now_v7(), parent).await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND, "{unknown:?}");
    // The organiser of another tutor's session sees it by taking part, but not a field event: there, the link comes from
    // their participation alone.
    let mut body = W::occ_body(
        w.site_a,
        (ta, child),
        None,
        "2027-03-03T16:00:00Z",
        "2027-03-03T17:00:00Z",
    );
    body["kind"] = json!("field_event");
    body["organisers"] = json!([organiser]);
    let event = uuid(&w.occ_ok(body).await["id"]);
    with_room(event).await;
    for (id, want) in [(tutorial, StatusCode::OK), (event, StatusCode::NOT_FOUND)] {
        let path = format!("/v1/occurrences/{id}");
        let (seen, _) = w.req("GET", &path, &tok(organiser), None).await;
        assert_eq!(seen, want, "the organiser reads {id}");
    }
    let (st, j) = join(event, organiser).await;
    assert_eq!(st, StatusCode::OK, "no link without the right to read: {j}");

    at("2027-03-01T15:49:00Z").await;
    // Only the organisers of a meeting come in before the others.
    let (_, early) = join(tutorial, organiser).await;
    assert!(
        early["join_url"].is_null(),
        "AN ORGANISER COMES IN EARLY TO A TUTORIAL: {early}"
    );
    for (who, what) in [(organiser, "ORGANISER"), (parent, "GUARDIAN")] {
        assert_eq!(
            join(tutorial, who).await,
            (
                StatusCode::OK,
                json!({ "opens_at": "2027-03-01T15:50:00Z" })
            ),
            "OPENING NOT TOLD TO THE {what}"
        );
    }
    assert_eq!(
        join(tutorial, other_parent).await,
        unknown,
        "A GUARDIAN OF ANOTHER CHILD IS TOLD WHEN"
    );

    at("2027-03-01T15:50:00Z").await;
    for (who, what) in [(organiser, "ORGANISER"), (parent, "GUARDIAN")] {
        let (st, j) = join(tutorial, who).await;
        assert_eq!(st, StatusCode::OK, "{what} DOES NOT JOIN: {j}");
        assert_eq!(j["join_url"], json!(url), "{j}");
    }
    assert_eq!(
        join(tutorial, other_parent).await,
        unknown,
        "A GUARDIAN OF ANOTHER CHILD JOINS"
    );
    assert_eq!(
        join(tutorial, bystander).await,
        unknown,
        "A PARTICIPATION THAT IS NOT AN ORGANISER'S OPENS THE CALL"
    );
    // An organiser acting for someone they may act for (here, a child they are a guardian of) joins as themself ...
    let (st, j) = w
        .get_for(
            &format!("/v1/occurrences/{tutorial}/join"),
            &tok(organising_parent),
            child,
        )
        .await;
    assert_eq!(
        (st, &j["join_url"]),
        (StatusCode::OK, &json!(url)),
        "AN ORGANISER ACTING FOR SOMEONE IS NOT THEMSELF: {j}"
    );
    // ... and acting for someone they may not act for (a pupil of another family) is refused, as on every route.
    let (_, stranger_child) = family(w.site_a).await;
    let (st, j) = w
        .get_for(
            &format!("/v1/occurrences/{tutorial}/join"),
            &tok(organiser),
            stranger_child,
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("auth.acting_for_not_allowed")),
        "A JOIN ACTING FOR SOMEONE NOT ONE'S OWN IS NOT REFUSED: {j}"
    );
    // Staff see the tutorial, but join meetings only.
    assert_eq!(
        join(tutorial, w.coord_a_id).await,
        unknown,
        "STAFF JOIN A TUTORIAL"
    );
    assert_eq!(
        join(tutorial, coord_guardian).await,
        unknown,
        "A GUARDIAN OF ANOTHER CHILD WHO SEES THE SESSION JOINS"
    );

    at("2027-03-02T15:50:00Z").await;
    let (st, j) = join(meeting, w.coord_a_id).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "STAFF IN SCOPE DO NOT JOIN A MEETING: {j}"
    );
    assert_eq!(j["join_url"], json!(url), "{j}");
    assert_eq!(
        join(meeting, coord_b).await,
        unknown,
        "STAFF OF ANOTHER SITE JOIN"
    );
    // Staff join only with a role `video.staff` lists: someone who sees the meeting without one does not.
    let none =
        w.s.derivation()
            .unwrap()
            .join_link(
                &kernel_api::RequestCtx::user(w.tenant, ActorId(w.coord_a_id)),
                kernel_api::RecordId(meeting),
                None,
                &mod_occurrences::join::Joiner::default(),
            )
            .await;
    assert_eq!(
        none,
        Err(kernel_api::PortError::NotFound),
        "A VIEWER WITHOUT A STAFF ROLE JOINS"
    );
    // Staff acting for a tutor (a delegation) who does not see the meeting: the checks run under their own view.
    kernel_api::Records::create(
        w.s.kernel.as_ref(),
        &kernel_api::RequestCtx::user(w.tenant, ActorId(w.coord_a_id)),
        "delegations",
        kernel_api::Record::from([
            ("actor_id".into(), Value::Uuid(w.coord_a_id)),
            ("subject_id".into(), Value::Uuid(bystander)),
            ("org_unit_id".into(), Value::Uuid(w.site_a)),
        ]),
    )
    .await
    .expect("a coordinator acts for a tutor of their site");
    let (st, j) = w
        .get_for(
            &format!("/v1/occurrences/{meeting}/join"),
            &tok(w.coord_a_id),
            bystander,
        )
        .await;
    assert_eq!(
        (st, &j["join_url"]),
        (StatusCode::OK, &json!(url)),
        "STAFF ACTING FOR SOMEONE DO NOT JOIN AS THEMSELF: {j}"
    );
    assert_eq!(
        join(meeting, other_parent).await,
        unknown,
        "A GUARDIAN OF ANOTHER CHILD JOINS A MEETING"
    );
}

/// G11: a session's join link (`GET /v1/occurrences/{id}/join`) is the room's link, answered to a participant inside
/// the join window (10 minutes before the start to 15 after the end, the declared defaults) while the session is not
/// cancelled; a non-participant, a time outside the window, a cancelled session and a session without a room all
/// get what an unknown session gets. No other read carries the link (a room record of its own, which only the flow
/// principal may see): not the module's routes, the generic ones, the export or the history.
#[tokio::test]
async fn join_link_only_for_a_participant_inside_the_window() {
    let Some(w) = world().await else { return };
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let (ta, child) = w.people(w.site_a).await;
    let (other_ta, _) = w.people(w.site_a).await;
    let url = "https://video.example.test/room-1";
    let with_room = |o: &J| {
        let o = o.clone();
        let w = &w;
        async move {
            // As the module stores it: a room record of its own, created as the flow principal.
            let room = |join_url: &str| -> kernel_api::Record {
                [
                    ("id".to_string(), Value::Uuid(Uuid::now_v7())),
                    ("occurrence_id".to_string(), Value::Uuid(uuid(&o["id"]))),
                    ("room_id".to_string(), Value::Text("room-1".into())),
                    ("join_url".to_string(), Value::Text(join_url.into())),
                ]
                .into_iter()
                .collect()
            };
            let flow = kernel_api::RequestCtx::system(w.tenant, kernel_api::Cause::Flow);
            kernel_api::Records::create(w.s.kernel.as_ref(), &flow, "occurrence_rooms", room(url))
                .await
                .expect("a room opened by a video adapter");
            // No person may create one: the admin is refused.
            let admin = kernel_api::RequestCtx::user(w.tenant, ActorId(w.admin_id));
            let other = kernel_api::Records::create(
                w.s.kernel.as_ref(),
                &admin,
                "occurrence_rooms",
                room("https://video.example.test/other"),
            )
            .await;
            assert!(other.is_err(), "a person creates a room record: {other:?}");
            // Nor puts a link in the occurrence's readable `data`: it has no `video` any more.
            let data = w
                .kernel_update(
                    &o["id"],
                    o["version"].as_i64().unwrap(),
                    &[(
                        "data",
                        Value::Json(json!({ "video": { "room_id": "x", "join_url": url } })),
                    )],
                )
                .await;
            assert_eq!(
                refusal_code(&data),
                "field.schema_mismatch",
                "the occurrence's data takes a video room: {data:?}"
            );
        }
    };
    let o = w
        .occ_ok(W::occ_body(
            w.site_a,
            (ta, child),
            None,
            "2027-02-01T16:00:00Z",
            "2027-02-01T17:00:00Z",
        ))
        .await;
    with_room(&o).await;
    let bare = w
        .occ_ok(W::occ_body(
            w.site_a,
            (ta, child),
            None,
            "2027-02-02T16:00:00Z",
            "2027-02-02T17:00:00Z",
        ))
        .await;
    let join = |id: &J, who: Uuid| {
        let path = format!("/v1/occurrences/{}/join", id.as_str().unwrap());
        let w = &w;
        let t = tok(who);
        async move { w.req("GET", &path, &t, None).await }
    };
    let at = |t: &'static str| {
        let w = &w;
        async move { w.ok("POST", "/test/clock", Some(json!({ "set": t }))).await }
    };
    let unknown = join(&json!(Uuid::now_v7().to_string()), ta).await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND, "{unknown:?}");
    // Before the window opens: only when it opens, to a person who may join (row k-video-join-who), so the page
    // counts down; as unknown to anyone else. After it closes: as unknown.
    at("2027-02-01T15:49:00Z").await;
    assert_eq!(
        join(&o["id"], ta).await,
        (
            StatusCode::OK,
            json!({ "opens_at": "2027-02-01T15:50:00Z" })
        ),
        "before the window"
    );
    assert_eq!(
        join(&o["id"], other_ta).await,
        unknown,
        "before the window, not a participant"
    );
    at("2027-02-01T17:16:00Z").await;
    assert_eq!(join(&o["id"], child).await, unknown, "after the window");
    // Inside it: the provider and the learner get the room's link; another tutor and the admin (who sees the
    // session) do not.
    at("2027-02-01T15:50:00Z").await;
    for who in [ta, child] {
        let (st, j) = join(&o["id"], who).await;
        assert_eq!(
            st,
            StatusCode::OK,
            "a participant inside the window gets the link: {j}"
        );
        assert_eq!(j["join_url"], json!(url), "{j}");
        assert_eq!(j["closes_at"], json!("2027-02-01T17:15:00Z"), "{j}");
    }
    assert_eq!(join(&o["id"], other_ta).await, unknown, "not a participant");
    assert_eq!(
        join(&o["id"], w.admin_id).await,
        unknown,
        "a viewer, not a participant"
    );
    // No person reads a room record, even through the kernel (there is no route to it): only the flow principal.
    for who in [w.admin_id, ta, child] {
        let ctx = kernel_api::RequestCtx::user(w.tenant, ActorId(who));
        let rooms = kernel_api::Records::list(
            w.s.kernel.as_ref(),
            &ctx,
            "occurrence_rooms",
            Default::default(),
        )
        .await;
        assert!(
            rooms.as_ref().map_or(true, |v| v.is_empty()),
            "a person reads a room record: {rooms:?}"
        );
    }
    let flow = kernel_api::RequestCtx::system(w.tenant, kernel_api::Cause::Flow);
    let rooms = kernel_api::Records::list(
        w.s.kernel.as_ref(),
        &flow,
        "occurrence_rooms",
        Default::default(),
    )
    .await;
    let rooms = rooms.expect("the flow principal lists the rooms");
    assert_eq!(rooms.len(), 1, "the flow principal reads the room");
    let room_id = match rooms[0].get("id") {
        Some(kernel_api::Value::Uuid(id)) => kernel_api::RecordId(*id),
        other => panic!("a room id: {other:?}"),
    };
    // No other system principal reads a room either (the timer has a blanket view of tenant records): by list or by id.
    for cause in [kernel_api::Cause::Timer, kernel_api::Cause::Webhook] {
        let ctx = kernel_api::RequestCtx::system(w.tenant, cause);
        let listed = kernel_api::Records::list(
            w.s.kernel.as_ref(),
            &ctx,
            "occurrence_rooms",
            Default::default(),
        )
        .await;
        assert!(
            listed.as_ref().map_or(true, |v| v.is_empty()),
            "a system principal other than the flow lists room records: {cause:?} {listed:?}"
        );
        let got =
            kernel_api::Records::get(w.s.kernel.as_ref(), &ctx, "occurrence_rooms", room_id).await;
        assert!(
            got.is_err(),
            "a system principal other than the flow reads a room record: {cause:?} {got:?}"
        );
    }
    // No other read carries the link, whoever reads it, inside the window or not: the module's list and detail, the
    // generic one, list, search and export, and the history. Only the join route is a door.
    let id = o["id"].as_str().unwrap().to_string();
    let reads = [
        "/v1/occurrences".to_string(),
        format!("/v1/occurrences/{id}"),
        "/v1/records/occurrence".to_string(),
        "/v1/records/occurrence?q=room".to_string(),
        format!("/v1/records/occurrence/{id}"),
        "/v1/records/occurrence/export.csv".to_string(),
        format!("/v1/history/occurrence/{id}"),
        // the room record has no generic API at all
        "/v1/records/occurrence_room".to_string(),
        "/v1/records/occurrence_room/export.csv".to_string(),
        format!("/v1/records/occurrence_room/{}", room_id.0),
        format!("/v1/history/occurrence_room/{}", room_id.0),
    ];
    for when in ["2027-01-01T00:00:00Z", "2027-02-01T16:30:00Z"] {
        at(when).await;
        for who in [w.admin_id, ta, child, other_ta] {
            for path in &reads {
                let (st, body) = w.text_as(path, &tok(who)).await;
                assert!(
                    !body.contains(url) && !body.contains("room-1"),
                    "GET {path} as {who} at {when} ({st}) carries the room link: {body}"
                );
            }
        }
    }
    // A probe that can fail: the admin's generic read does answer the session.
    let (st, body) = w
        .text_as(&format!("/v1/records/occurrence/{id}"), &w.admin.clone())
        .await;
    assert!(st.is_success() && body.contains(&id), "{st} {body}");
    // A session without a room offers no join (no demo join page in tests).
    at("2027-02-02T16:30:00Z").await;
    assert_eq!(join(&bare["id"], ta).await, unknown, "no room");
    // A cancelled session: as unknown, even inside the window (it is cancelled before its start only).
    at("2027-02-01T15:55:00Z").await;
    assert_eq!(join(&o["id"], child).await.0, StatusCode::OK);
    let (st, j) = w
        .req(
            "POST",
            &format!(
                "/v1/commands/occurrences/{}/cancel",
                o["id"].as_str().unwrap()
            ),
            &w.admin.clone(),
            Some(json!({ "inputs": { "reason": "site_closed" } })),
        )
        .await;
    assert!(st.is_success(), "{j}");
    assert_eq!(join(&o["id"], child).await, unknown, "cancelled");
}

/// G-PCB-4: a session's teaching context (programme, levels, subjects, specialties, class) is chosen when it is
/// planned, one-off or series, and shown on it with the names of its references. A series gives its own to every
/// occurrence it generates. Each reference is of its own kind: a theme given as a subject is refused as unknown.
#[tokio::test]
async fn a_session_and_a_series_carry_their_teaching_context() {
    let Some(w) = world().await else { return };
    let (t, c) = w.people(w.site_a).await;
    let item = |kind: &str| {
        let (w, kind) = (&w, kind.to_string());
        async move {
            let id = Uuid::now_v7();
            w.db.exec(&format!(
                "INSERT INTO ref_items (tenant_id, id, kind, code, label, status)
                 VALUES ('{}', '{id}', '{kind}', '{kind}-{id}', 'Item {kind}', 'active')",
                w.tenant.0
            ))
            .await;
            id
        }
    };
    let (level, subject, specialty, theme) = (
        item("level").await,
        item("subject").await,
        item("specialty").await,
        item("theme").await,
    );
    let prog = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO programmes (tenant_id, id, label, status) VALUES ('{}', '{prog}', 'Programme A', 'active')",
        w.tenant.0
    ))
    .await;
    let context = |b: &mut J| {
        b["programme_id"] = json!(prog);
        b["level_ids"] = json!([level]);
        b["subject_ids"] = json!([subject]);
        b["specialty_ids"] = json!([specialty]);
        b["class_name"] = json!("4th B");
    };
    let mut b = W::occ_body(
        w.site_a,
        (t, c),
        None,
        "2027-03-02T09:00:00Z",
        "2027-03-02T10:00:00Z",
    );
    context(&mut b);
    let o = w.occ_ok(b).await;
    let named = |id: Uuid, label: &str| json!([{ "id": id, "label": label }]);
    let r = w
        .ok(
            "GET",
            &format!("/v1/records/occurrence/{}", uuid(&o["id"])),
            None,
        )
        .await;
    assert_eq!(
        (
            &r["programme_id"],
            &r["level_ids"],
            &r["subject_ids"],
            &r["specialty_ids"],
            &r["class_name"]
        ),
        (
            &json!(prog),
            &json!([level]),
            &json!([subject]),
            &json!([specialty]),
            &json!("4th B")
        ),
        "the context as planned: {r}"
    );
    // The programme's name, on its list row (a lookup under the reader's own view of programmes).
    let listed = w
        .ok(
            "GET",
            "/v1/records/occurrence?f.kind=tutorial&limit=200",
            None,
        )
        .await;
    let row = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == o["id"])
        .cloned()
        .unwrap_or_else(|| panic!("the session is listed: {listed}"));
    assert_eq!(row["programme_label"], json!("Programme A"), "{row}");
    // Limited to the tutors, it has no name for the coordinator any more (the site's coordinator: the admin is a
    // manager too, `admin.roles`, and managers see every programme).
    let limit = |roles: &str| {
        let sql = format!("UPDATE programmes SET roles = {roles} WHERE id = '{prog}'");
        let w = &w;
        async move { w.db.exec(&sql).await }
    };
    limit("'[\"tutor\"]'").await;
    let path = "/v1/records/occurrence?f.kind=tutorial&limit=200";
    let (st, listed) = w.req("GET", path, &w.coord_a.clone(), None).await;
    assert!(st.is_success(), "{st} {listed}");
    let text = listed.to_string();
    assert!(
        text.contains(&o["id"].to_string()) && !text.contains("Programme A"),
        "a session names a programme its reader does not see: {text}"
    );
    limit("NULL").await;
    // A reference of another kind is refused, and nothing is stored.
    let mut bad = W::occ_body(
        w.site_a,
        (t, c),
        None,
        "2027-03-03T09:00:00Z",
        "2027-03-03T10:00:00Z",
    );
    bad["subject_ids"] = json!([theme]);
    let (st, j) = w
        .req("POST", "/v1/occurrences", &w.admin.clone(), Some(bad))
        .await;
    assert_eq!(
        (st, &j["code"], &j["params"]["field"]),
        (
            StatusCode::NOT_FOUND,
            &json!("field.ref_not_found"),
            &json!("subject_ids")
        ),
        "a theme as a subject reads as no such subject: {j}"
    );
    // ... as does another agency's subject.
    let elsewhere = TenantId(Uuid::new_v4());
    w.db.add_tenant(elsewhere, true).await;
    let foreign = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO ref_items (tenant_id, id, kind, code, label, status)
         VALUES ('{}', '{foreign}', 'subject', 'subject-x', 'Their subject', 'active')",
        elsewhere.0
    ))
    .await;
    let mut theirs = W::occ_body(
        w.site_a,
        (t, c),
        None,
        "2027-03-04T09:00:00Z",
        "2027-03-04T10:00:00Z",
    );
    theirs["subject_ids"] = json!([foreign]);
    let (st_f, j_f) = w
        .req("POST", "/v1/occurrences", &w.admin.clone(), Some(theirs))
        .await;
    assert_eq!((st_f, &j_f), (st, &j), "another agency's subject");
    // ... and an id of no item at all.
    let probe = |field: &'static str, value: J, day: u32| {
        let w = &w;
        let mut b = W::occ_body(
            w.site_a,
            (t, c),
            None,
            &format!("2027-03-{day:02}T09:00:00Z"),
            &format!("2027-03-{day:02}T10:00:00Z"),
        );
        b[field] = value;
        async move {
            let (st, j) = w
                .req("POST", "/v1/occurrences", &w.admin.clone(), Some(b))
                .await;
            (st, j["code"].clone(), j["params"]["field"].clone())
        }
    };
    let none = |field: &str| {
        (
            StatusCode::NOT_FOUND,
            json!("field.ref_not_found"),
            json!(field),
        )
    };
    assert_eq!(
        probe("subject_ids", json!([Uuid::now_v7()]), 5).await,
        none("subject_ids"),
        "an unknown subject reads as no such subject"
    );
    // A programme: an unknown id and another agency's read alike, as no such programme.
    let their_prog = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO programmes (tenant_id, id, label, status) VALUES ('{}', '{their_prog}', 'Theirs', 'active')",
        elsewhere.0
    ))
    .await;
    assert_eq!(
        probe("programme_id", json!(Uuid::now_v7()), 6).await,
        none("programme_id"),
        "an unknown programme on a session reads as no such programme"
    );
    assert_eq!(
        probe("programme_id", json!(their_prog), 7).await,
        none("programme_id"),
        "another agency's programme on a session"
    );
    // A series is held to the same references: a theme as a level, an unknown programme.
    let period = w.period().await;
    let series_probe = |field: &'static str, value: J| {
        let w = &w;
        let mut b = W::series_body(w.site_a, period, (t, c), None, "2027-01-04T16:00:00Z");
        b[field] = value;
        async move {
            let (st, j) = w.req("POST", "/v1/series", &w.admin.clone(), Some(b)).await;
            (st, j["code"].clone(), j["params"]["field"].clone())
        }
    };
    assert_eq!(
        series_probe("level_ids", json!([theme])).await,
        none("level_ids"),
        "a theme as a series level, refused with its sessions"
    );
    assert_eq!(
        series_probe("programme_id", json!(Uuid::now_v7())).await,
        none("programme_id"),
        "an unknown programme on a series, refused with its sessions"
    );
    assert_eq!(
        series_probe("programme_id", json!(their_prog)).await,
        none("programme_id"),
        "another agency's programme on a series"
    );
    // The module takes no other key as a series' context, whoever calls it: a generated field stays the series'.
    let ctx = kernel_api::RequestCtx::user(w.tenant, ActorId(w.admin_id));
    let refused =
        w.s.planner()
            .unwrap()
            .create(
                &ctx,
                mod_occurrences::series::NewSeries {
                    site_id: w.site_a,
                    provider_id: t,
                    beneficiary_id: Some(c),
                    period_id: period,
                    title: "Maths".into(),
                    starts_at: "2027-01-04T16:00:00Z".parse().unwrap(),
                    time_zone: Some("Europe/Paris".into()),
                    rrule: "FREQ=WEEKLY;BYDAY=MO".into(),
                    duration_minutes: 60,
                    options: mod_occurrences::series::SeriesOptions {
                        until_on: Some("2027-01-31".parse().unwrap()),
                        context: [("site_id".to_string(), Value::Uuid(w.site_b))]
                            .into_iter()
                            .collect(),
                        ..Default::default()
                    },
                },
            )
            .await;
    match refused {
        Err(kernel_api::PortError::Invalid(r)) => assert_eq!(
            (
                r.code.as_str(),
                r.params.get("field").and_then(|v| v.as_str())
            ),
            ("field.unknown", Some("site_id")),
            "a series context outside the teaching fields is refused: {r:?}"
        ),
        other => panic!("a series context outside the teaching fields is refused: {other:?}"),
    }
    // A series: stored on it, and given to each occurrence it generates.
    let mut s = W::series_body(w.site_a, period, (t, c), None, "2027-01-04T16:00:00Z");
    context(&mut s);
    let (st, j) = w.req("POST", "/v1/series", &w.admin.clone(), Some(s)).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let sid = uuid(&j["series"]["id"]);
    let series = w
        .ok("GET", &format!("/v1/records/series/{sid}"), None)
        .await;
    assert_eq!(
        (&series["subject_ids"], &series["class_name"]),
        (&json!([subject]), &json!("4th B")),
        "{series}"
    );
    // The series row itself is held to its own references (a write of it alone, through the kernel port the
    // module writes with): a theme as a level, an unknown programme.
    let port = w.s.kernel.as_ref();
    let rewrite = |field: &'static str, value: Value| async move {
        let r = kernel_api::Records::get(port, &ctx, "series", kernel_api::RecordId(sid))
            .await
            .expect("the series");
        let set = [
            (field.to_string(), value),
            ("version".to_string(), r["version"].clone()),
        ]
        .into_iter()
        .collect();
        match kernel_api::Records::update(port, &ctx, "series", kernel_api::RecordId(sid), set)
            .await
        {
            Ok(_) => "stored".to_string(),
            Err(e) => format!("{e:?}"),
        }
    };
    let refused = rewrite("level_ids", Value::Json(json!([theme]))).await;
    assert!(
        refused.contains("field.ref_not_found") && refused.contains("level_ids"),
        "a theme as a series level reads as no such level: {refused}"
    );
    let refused = rewrite("programme_id", Value::Uuid(Uuid::now_v7())).await;
    assert!(
        refused.contains("field.ref_not_found") && refused.contains("programme_id"),
        "an unknown programme on a series reads as no such programme: {refused}"
    );
    let occs = w
        .ok(
            "GET",
            &format!("/v1/records/occurrence?f.series_id={sid}"),
            None,
        )
        .await;
    let items = occs["items"].as_array().unwrap();
    assert_eq!(items.len(), 4, "{occs}");
    for o in items {
        assert_eq!(
            (
                &o["programme_id"],
                &o["level_ids"],
                &o["subject_ids"],
                &o["specialty_ids"],
                &o["class_name"]
            ),
            (
                &json!(prog),
                &json!([level]),
                &json!([subject]),
                &json!([specialty]),
                &json!("4th B")
            ),
            "every generated occurrence: {o}"
        );
        // The names, on list rows (the reader's own view of reference items).
        assert_eq!(
            (
                &o["programme_label"],
                &o["level_labels"],
                &o["subject_labels"],
                &o["specialty_labels"]
            ),
            (
                &json!("Programme A"),
                &named(level, "Item level"),
                &named(subject, "Item subject"),
                &named(specialty, "Item specialty")
            ),
            "the context's names: {o}"
        );
    }
}

/// k-retired-items-refused: a retired level, subject or specialty is chosen for no new series and no session planned by
/// hand. A series that had it keeps it: its extension, the sessions it generates and the series split from it go on.
#[tokio::test]
async fn a_retired_item_is_refused_to_new_plans_and_kept_by_a_running_series() {
    let Some(w) = world().await else { return };
    let (t, c) = w.people(w.site_a).await;
    let mut items = vec![];
    for (kind, field) in [
        ("level", "level_ids"),
        ("subject", "subject_ids"),
        ("specialty", "specialty_ids"),
    ] {
        let id = Uuid::now_v7();
        w.db.exec(&format!(
            "INSERT INTO ref_items (tenant_id, id, kind, code, label, status)
             VALUES ('{}', '{id}', '{kind}', '{kind}-old', 'Old {kind}', 'active')",
            w.tenant.0
        ))
        .await;
        items.push((field, id));
    }
    let admin = w.admin.clone();
    let period = w.period().await;
    let mut b = W::series_body(w.site_a, period, (t, c), None, "2027-01-04T16:00:00Z");
    b["until_on"] = json!("2027-01-20");
    for (field, id) in &items {
        b[*field] = json!([id]);
    }
    let (st, j) = w.req("POST", "/v1/series", &admin, Some(b)).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let sid = uuid(&j["series"]["id"]);
    let first = ids(&j["occurrences"]);
    assert_eq!(first.len(), 3, "{j}");
    w.db.exec("UPDATE ref_items SET status = 'archived' WHERE code LIKE '%-old'")
        .await;

    // Refused to a session planned by hand and to a new series, like an item nobody has.
    for (field, id) in &items {
        let mut one = W::occ_body(
            w.site_a,
            (t, c),
            None,
            "2027-03-02T09:00:00Z",
            "2027-03-02T10:00:00Z",
        );
        one[*field] = json!([id]);
        let mut many = W::series_body(w.site_a, period, (t, c), None, "2027-02-02T16:00:00Z");
        many["until_on"] = json!("2027-02-28");
        many[*field] = json!([id]);
        for (path, b) in [("/v1/occurrences", one), ("/v1/series", many)] {
            let (st, j) = w.req("POST", path, &admin, Some(b)).await;
            assert_eq!(
                (st, &j["code"], &j["params"]["field"]),
                (
                    StatusCode::NOT_FOUND,
                    &json!("field.ref_not_found"),
                    &json!(field)
                ),
                "a retired item is planned with on {path}: {j}"
            );
        }
    }

    // The running series goes on with its own: extended, then split by a change from its second session on.
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/series/{sid}/extend"),
            &admin,
            Some(json!({ "until_on": "2027-01-31" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "a retired item stops its series: {j}");
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/occurrences/{}/edit?dry_run=false", first[1]),
            &admin,
            Some(json!({ "scope": "following", "local_time": "18:00:00",
                         "move_inputs": { "reason": "schedule_change" } })),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a retired item keeps its series whole: {j}"
    );
    let split = uuid(&w.get(&json!(first[1])).await["series_id"]);
    assert_ne!(split, sid, "the change split the series");
    let mut sessions = 0;
    for series in [sid, split] {
        let path = format!("/v1/records/occurrence?f.series_id={series}");
        let all = w.ok("GET", &path, None).await;
        for o in all["items"].as_array().unwrap() {
            sessions += 1;
            for (field, id) in &items {
                assert_eq!(
                    o[*field],
                    json!([id]),
                    "a session lost its series' item: {o}"
                );
            }
        }
    }
    assert_eq!(sessions, 4, "the sessions of the series and of its split");

    // Generated or not, a row takes no other retired item later on.
    let other = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO ref_items (tenant_id, id, kind, code, label, status)
         VALUES ('{}', '{other}', 'level', 'level-other', 'Other level', 'archived')",
        w.tenant.0
    ))
    .await;
    let ctx = kernel_api::RequestCtx::user(w.tenant, ActorId(w.admin_id));
    let port = w.s.kernel.as_ref();
    for (table, id) in [("series", split), ("occurrences", first[1])] {
        let id = kernel_api::RecordId(id);
        let r = kernel_api::Records::get(port, &ctx, table, id)
            .await
            .unwrap();
        let set = [
            ("level_ids".to_string(), Value::Json(json!([other]))),
            ("version".to_string(), r["version"].clone()),
        ]
        .into_iter()
        .collect();
        let got = kernel_api::Records::update(port, &ctx, table, id, set).await;
        assert!(
            format!("{got:?}").contains("field.ref_not_found"),
            "a generated row takes a retired item later: {table} {got:?}"
        );
    }
    w.done().await;
}

/// k-participant-view-session: whoever takes part in a session or a meeting sees it, on the list and by its id: a pupil
/// and a tutor on its roster, a referent who observes. Each is one of two people alike in everything but the roster:
/// the other one sees nothing, nor does a person of another agency with the same id. Seeing is all: no edit, no other
/// participant's row, no name. A field event stays closed to them (its budget), and an archived session hidden.
#[tokio::test]
async fn whoever_takes_part_in_a_session_sees_it() {
    let Some(w) = world().await else { return };
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let (ta, child) = w.people(w.site_a).await;
    let mut people = vec![];
    for _ in 0..2 {
        let (tutor, pupil) = w.people(w.site_a).await;
        let referent = Uuid::new_v4();
        w.db.bootstrap_member(w.tenant, ActorId(referent), w.site_a, "referent", &[])
            .await;
        people.push([("learner", pupil), ("tutor", tutor), ("referent", referent)]);
    }
    let (on, off) = (people[0], people[1]);
    let (lead, _) = w.people(w.site_a).await;
    let create = |day: u8, extra: J| {
        let mut b = W::occ_body(
            w.site_a,
            (ta, child),
            None,
            &format!("2027-02-0{day}T16:00:00Z"),
            &format!("2027-02-0{day}T17:00:00Z"),
        );
        for (k, v) in extra.as_object().unwrap() {
            b[k] = v.clone();
        }
        let w = &w;
        async move {
            let o = w.occ_ok(b).await;
            for (role, who) in on {
                let as_ = if role == "learner" {
                    "beneficiary"
                } else {
                    "organiser"
                };
                w.ok(
                    "POST",
                    &format!("/v1/occurrences/{}/participants", uuid(&o["id"])),
                    Some(json!({ "party_id": who, "role": as_ })),
                )
                .await;
            }
            uuid(&o["id"])
        }
    };
    let group = create(1, json!({})).await;
    let meeting = create(
        2,
        json!({ "kind": "meeting", "meeting_type": "information" }),
    )
    .await;
    let outing = create(
        3,
        json!({ "kind": "field_event", "organisers": [lead], "budget_other": 5000 }),
    )
    .await;
    let alone = uuid(
        &w.occ_ok(W::occ_body(
            w.site_a,
            (ta, child),
            None,
            "2027-02-04T16:00:00Z",
            "2027-02-04T17:00:00Z",
        ))
        .await["id"],
    );
    let list = |t: String| {
        let w = &w;
        async move {
            let (st, j) = w.req("GET", "/v1/records/occurrence", &t, None).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            let seen: BTreeSet<Uuid> = ids(&j["items"]).into_iter().collect();
            assert_eq!(
                j["total"],
                json!(seen.len()),
                "the count follows the rows: {j}"
            );
            seen
        }
    };
    let one = |id: Uuid, t: String| {
        let w = &w;
        async move {
            w.req("GET", &format!("/v1/records/occurrence/{id}"), &t, None)
                .await
        }
    };
    for (role, who) in off {
        assert!(
            list(tok(who)).await.is_empty(),
            "a {role} who is not on it lists a session"
        );
        let (st, _) = one(group, tok(who)).await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "a {role} who is not on it opens it"
        );
    }
    for (role, who) in on {
        let (st, j) = one(outing, tok(who)).await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "a {role} on a field event opens it, budget and all: {j}"
        );
        assert_eq!(
            list(tok(who)).await,
            BTreeSet::from([group, meeting]),
            "a {role} on the roster lists the sessions they are on"
        );
        for id in [group, meeting] {
            let (st, j) = one(id, tok(who)).await;
            assert_eq!(st, StatusCode::OK, "a {role} on the roster opens it: {j}");
            assert_eq!(
                j["_can"]["edit"],
                json!(false),
                "a {role} edits nothing: {j}"
            );
            assert_eq!(
                (&j["beneficiary_label"], &j["provider_label"]),
                (&J::Null, &J::Null),
                "a {role} reads another person's name: {j}"
            );
        }
        let (st, _) = one(alone, tok(who)).await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "a {role} opens a session they are not on"
        );
        let (st, j) = w
            .req(
                "GET",
                &format!("/v1/records/participation?f.occurrence_id={group}"),
                &tok(who),
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert!(
            j["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|p| p["party_id"] == json!(who)),
            "a {role} reads another participant's row: {j}"
        );
        let (st, j) = w
            .req(
                "POST",
                &format!("/v1/occurrences/{group}/cancel"),
                &tok(who),
                Some(json!({ "reason": "other" })),
            )
            .await;
        assert!(
            st.is_client_error(),
            "a {role} cancels the session: {st} {j}"
        );
    }
    // The same people in another agency: their participation here gives nothing there.
    let other = TenantId(Uuid::new_v4());
    w.db.add_tenant(other, true).await;
    let site = Uuid::new_v4();
    w.db.add_org(other, &[(site, None)]).await;
    for (role, who) in on {
        w.db.bootstrap_member(other, ActorId(who), site, role, &[])
            .await;
        let t = w.s.auth.issue(other, ActorId(who), 3600).unwrap();
        assert!(
            list(t.clone()).await.is_empty(),
            "another agency's {role} lists it"
        );
        let (st, _) = one(group, t).await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "another agency's {role} opens it"
        );
    }
    // Archived: hidden from them, as from its own pupil.
    w.db.exec(&format!(
        "UPDATE occurrences SET status = 'archived' WHERE id = '{group}'"
    ))
    .await;
    for (role, who) in on {
        assert_eq!(
            list(tok(who)).await,
            BTreeSet::from([meeting]),
            "a {role} sees an archived session"
        );
    }
    w.done().await;
}

/// Row k-call-whiteboard: a session's board (`/v1/occurrences/{id}/board`) is read under the join rules inside the
/// window and answers as an unknown session to anyone else (a guardian of another child, staff of another site), and
/// before the window. The animator (the provider) draws, clears and chooses who else draws; the pupil draws only once
/// let, and the person let must take part in the session; a stroke off the square, of an odd length or of an unknown
/// colour is refused. With the pack's defaults the board is kept after the call for whoever sees the session; the
/// second agency (`board_for_everyone_not_kept_and_bounded`) sets other values.
#[tokio::test]
async fn board_drawn_by_the_animator_and_the_one_they_let() {
    let Some(w) = world().await else { return };
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let (ta, _) = w.people(w.site_a).await;
    let family = |site: Uuid| {
        let w = &w;
        async move {
            let f = w
                .ok(
                    "POST",
                    "/test/scenarios/family_with_child",
                    Some(json!({ "site": site })),
                )
                .await;
            (uuid(&f["parent"]), uuid(&f["child"]))
        }
    };
    let (parent, child) = family(w.site_a).await;
    let (other_parent, other_child) = family(w.site_a).await;
    let coord_b = Uuid::new_v4();
    w.db.bootstrap_member(
        w.tenant,
        ActorId(coord_b),
        w.site_b,
        "coordinator",
        &[w.site_b],
    )
    .await;
    let body = W::occ_body(
        w.site_a,
        (ta, child),
        None,
        "2027-03-01T16:00:00Z",
        "2027-03-01T17:00:00Z",
    );
    let tutorial = uuid(&w.occ_ok(body).await["id"]);
    board_room(&w, tutorial).await;
    let get = |who: Uuid| {
        let w = &w;
        let t = tok(who);
        let p = format!("/v1/occurrences/{tutorial}/board");
        async move { w.req("GET", &p, &t, None).await }
    };
    let post = |who: Uuid, what: &str, body: J| {
        let w = &w;
        let t = tok(who);
        let p = format!("/v1/occurrences/{tutorial}/board/{what}");
        async move { w.req("POST", &p, &t, Some(body)).await }
    };
    let line = json!({ "color": 1, "width": 2, "points": [0, 0, 5000, 5000, 10000, 10000] });
    let at = |t: &'static str| {
        let w = &w;
        async move { w.ok("POST", "/test/clock", Some(json!({ "set": t }))).await }
    };
    let unknown = w
        .req(
            "GET",
            &format!("/v1/occurrences/{}/board", Uuid::now_v7()),
            &tok(ta),
            None,
        )
        .await;
    assert_eq!(
        unknown.0,
        StatusCode::NOT_FOUND,
        "A SESSION ONE MAY NOT JOIN HAS A BOARD: {unknown:?}"
    );

    at("2027-03-01T15:49:00Z").await;
    assert_eq!(
        get(ta).await,
        unknown,
        "THE BOARD IS READ BEFORE THE WINDOW"
    );
    assert_eq!(
        post(ta, "strokes", line.clone()).await,
        unknown,
        "THE BOARD IS DRAWN ON BEFORE THE WINDOW"
    );

    at("2027-03-01T15:50:00Z").await;
    let (st, j) = get(ta).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        (&j["strokes"], &j["animator"], &j["may_draw"], &j["drawers"]),
        (
            &json!([]),
            &json!(true),
            &json!(true),
            &json!("animator_and_one")
        ),
        "THE ANIMATOR DOES NOT RUN THE BOARD: {j}"
    );
    let (st, j) = get(child).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        (&j["animator"], &j["may_draw"]),
        (&json!(false), &json!(false)),
        "A PUPIL MAY DRAW UNASKED: {j}"
    );
    for (who, what) in [
        (other_parent, "A GUARDIAN OF ANOTHER CHILD"),
        (coord_b, "STAFF OF ANOTHER SITE"),
    ] {
        assert_eq!(get(who).await, unknown, "{what} READS THE BOARD");
        assert_eq!(
            post(who, "strokes", line.clone()).await,
            unknown,
            "{what} DRAWS ON THE BOARD"
        );
    }
    let refused = |r: (StatusCode, J)| (r.0, r.1["code"].as_str().map(str::to_string));
    let not_allowed = (StatusCode::FORBIDDEN, Some("board.not_allowed".to_string()));
    assert_eq!(
        refused(post(child, "strokes", line.clone()).await),
        not_allowed,
        "A PUPIL DRAWS UNASKED"
    );
    assert_eq!(
        refused(post(child, "clear", json!({})).await),
        not_allowed,
        "A PUPIL CLEARS THE BOARD"
    );
    assert_eq!(
        refused(post(child, "drawer", json!({ "party_id": child })).await),
        not_allowed,
        "A PUPIL LETS THEMSELF DRAW"
    );
    assert_eq!(
        refused(post(ta, "drawer", json!({ "party_id": other_child })).await),
        (
            StatusCode::CONFLICT,
            Some("presence.not_a_participant".to_string())
        ),
        "SOMEONE OUTSIDE THE SESSION IS LET DRAW"
    );
    let (st, j) = post(ta, "strokes", line.clone()).await;
    assert_eq!(st, StatusCode::OK, "THE ANIMATOR DOES NOT DRAW: {j}");
    let (st, j) = post(ta, "drawer", json!({ "party_id": child })).await;
    assert_eq!((st, &j["drawer"]), (StatusCode::OK, &json!(child)), "{j}");
    let (st, j) = post(child, "strokes", line.clone()).await;
    assert_eq!(st, StatusCode::OK, "THE PUPIL LET DRAW DOES NOT: {j}");
    assert_eq!(
        j["strokes"]
            .as_array()
            .map(|a| a.iter().map(|s| s["by"].clone()).collect::<Vec<_>>()),
        Some(vec![json!(ta), json!(child)]),
        "{j}"
    );
    assert_eq!(
        refused(post(parent, "strokes", line.clone()).await),
        not_allowed,
        "SOMEONE NOT LET DRAWS BESIDE THE ONE LET"
    );
    for (bad, what) in [
        (
            json!({ "color": 1, "width": 2, "points": [0, 0, 10] }),
            "AN ODD STROKE",
        ),
        (
            json!({ "color": 1, "width": 2, "points": [0, 0, 10001, 0] }),
            "A STROKE OFF THE BOARD",
        ),
        (
            json!({ "color": 8, "width": 2, "points": [0, 0, 10, 10] }),
            "AN UNKNOWN COLOUR",
        ),
    ] {
        assert_eq!(
            refused(post(child, "strokes", bad).await),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("board.stroke_invalid".to_string())
            ),
            "{what} IS DRAWN"
        );
    }
    let (st, _) = post(ta, "drawer", json!({ "party_id": null })).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        refused(post(child, "strokes", line.clone()).await),
        not_allowed,
        "A PUPIL NO LONGER LET STILL DRAWS"
    );
    let (st, j) = get(parent).await;
    assert_eq!(
        (st, j["strokes"].as_array().map(Vec::len)),
        (StatusCode::OK, Some(2)),
        "A GUARDIAN WHO JOINS DOES NOT SEE THE BOARD: {j}"
    );
    let (st, j) = post(ta, "clear", json!({})).await;
    assert_eq!((st, &j["strokes"]), (StatusCode::OK, &json!([])), "{j}");
    let (st, _) = post(ta, "strokes", line.clone()).await;
    assert_eq!(st, StatusCode::OK);

    // After the window: kept (the pack's default), for whoever sees the session; nobody draws any more.
    at("2027-03-01T17:16:00Z").await;
    let (st, j) = get(ta).await;
    assert_eq!(
        (
            st,
            &j["after_call"],
            &j["may_draw"],
            j["strokes"].as_array().map(Vec::len)
        ),
        (StatusCode::OK, &json!(true), &json!(false), Some(1)),
        "A KEPT BOARD IS NOT KEPT: {j}"
    );
    assert_eq!(
        post(ta, "strokes", line.clone()).await,
        unknown,
        "THE BOARD IS DRAWN ON AFTER THE CALL"
    );
    assert_eq!(
        get(other_parent).await,
        unknown,
        "A KEPT BOARD IS READ BY SOMEONE WHO DOES NOT SEE THE SESSION"
    );
    w.done().await;
}

/// Row k-call-controls: a hand is raised in the session's call (`/v1/occurrences/{id}/hand`) under the join rules inside
/// the window (anyone else: an unknown session). A person raises and lowers their own hand only; the animator lowers
/// anyone's. An agency that gives `raise_hand` to the tutor only (`video.controls.raise_hand`) refuses the pupil's.
#[tokio::test]
async fn hands_raised_by_the_people_the_agency_lets() {
    for (m, pupil_raises) in [
        (None, true),
        (
            Some(pack_with(&[(
                "packs/tutoring/config.yaml",
                "video.controls.raise_hand: [provider, beneficiary, organiser, guardian, staff]",
                "video.controls.raise_hand: [provider]",
            )])),
            false,
        ),
    ] {
        let w = match m {
            None => world().await,
            Some(m) => world_on(m).await,
        };
        let Some(w) = w else { return };
        let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
        let (ta, _) = w.people(w.site_a).await;
        let family = |site: Uuid| {
            let w = &w;
            async move {
                let f = w
                    .ok(
                        "POST",
                        "/test/scenarios/family_with_child",
                        Some(json!({ "site": site })),
                    )
                    .await;
                (uuid(&f["parent"]), uuid(&f["child"]))
            }
        };
        let (_, child) = family(w.site_a).await;
        let (other_parent, _) = family(w.site_a).await;
        let body = W::occ_body(
            w.site_a,
            (ta, child),
            None,
            "2027-03-01T16:00:00Z",
            "2027-03-01T17:00:00Z",
        );
        let tutorial = uuid(&w.occ_ok(body).await["id"]);
        board_room(&w, tutorial).await;
        let hand = |who: Uuid, body: J| {
            let w = &w;
            let t = tok(who);
            let p = format!("/v1/occurrences/{tutorial}/hand");
            async move { w.req("POST", &p, &t, Some(body)).await }
        };
        let refused = |r: (StatusCode, J)| (r.0, r.1["code"].as_str().map(str::to_string));
        let off = (StatusCode::FORBIDDEN, Some("call.control_off".to_string()));
        w.ok(
            "POST",
            "/test/clock",
            Some(json!({ "set": "2027-03-01T15:00:00Z" })),
        )
        .await;
        assert_eq!(
            hand(ta, json!({ "up": true })).await.0,
            StatusCode::NOT_FOUND,
            "A HAND IS RAISED BEFORE THE WINDOW"
        );
        w.ok(
            "POST",
            "/test/clock",
            Some(json!({ "set": "2027-03-01T16:00:00Z" })),
        )
        .await;
        assert_eq!(
            hand(other_parent, json!({ "up": true })).await.0,
            StatusCode::NOT_FOUND,
            "SOMEONE WHO MAY NOT JOIN RAISES A HAND"
        );
        let (st, j) = hand(ta, json!({ "up": true })).await;
        assert_eq!((st, &j["hands"]), (StatusCode::OK, &json!([ta])), "{j}");
        let first = j["version"].as_i64().expect("a version with the hands");
        if !pupil_raises {
            assert_eq!(
                refused(hand(child, json!({ "up": true })).await),
                off,
                "A PUPIL RAISES A HAND THE AGENCY TURNED OFF FOR THEM"
            );
            w.done().await;
            continue;
        }
        let (st, j) = hand(child, json!({ "up": true })).await;
        assert_eq!(
            (st, &j["hands"]),
            (StatusCode::OK, &json!([ta, child])),
            "A PUPIL DOES NOT RAISE A HAND: {j}"
        );
        // each list comes with the version it was written at, so a page drops a list older than one it has shown
        let second = j["version"].as_i64().unwrap();
        assert!(
            second > first,
            "A NEWER LIST OF HANDS HAS NO NEWER VERSION: {first} then {second}"
        );
        // a hand raised again (an answer lost, the page asks again) keeps its place, and nothing is written
        let (st, j) = hand(ta, json!({ "up": true })).await;
        assert_eq!(
            (st, &j["hands"], j["version"].as_i64()),
            (StatusCode::OK, &json!([ta, child]), Some(second)),
            "A HAND RAISED AGAIN MOVES TO THE END: {j}"
        );
        assert_eq!(
            refused(hand(child, json!({ "up": false, "party_id": ta })).await),
            off,
            "A PUPIL LOWERS ANOTHER'S HAND"
        );
        assert_eq!(
            refused(hand(ta, json!({ "up": true, "party_id": child })).await),
            off,
            "SOMEONE RAISES ANOTHER'S HAND"
        );
        let (st, j) = hand(ta, json!({ "up": false, "party_id": child })).await;
        assert_eq!(
            (st, &j["hands"]),
            (StatusCode::OK, &json!([ta])),
            "THE ANIMATOR DOES NOT LOWER A PUPIL'S HAND: {j}"
        );
        let (st, j) = hand(ta, json!({ "up": false })).await;
        assert_eq!((st, &j["hands"]), (StatusCode::OK, &json!([])), "{j}");
        w.done().await;
    }
}

/// A room for `id` with a link that is no LiveKit room (nothing is relayed): the board routes take a session with a
/// room, like the join route.
async fn board_room(w: &W, id: Uuid) {
    let r: kernel_api::Record = [
        ("id".to_string(), Value::Uuid(Uuid::now_v7())),
        ("occurrence_id".to_string(), Value::Uuid(id)),
        ("room_id".to_string(), Value::Text("room-board".into())),
        (
            "join_url".to_string(),
            Value::Text("https://video.example.test/room-board".into()),
        ),
    ]
    .into_iter()
    .collect();
    let flow = kernel_api::RequestCtx::system(w.tenant, kernel_api::Cause::Flow);
    kernel_api::Records::create(w.s.kernel.as_ref(), &flow, "occurrence_rooms", r)
        .await
        .expect("a room opened by a video adapter");
}

/// Row k-call-whiteboard, a second agency with other settings: everyone in the call draws (so nobody is let), at most
/// 10 strokes, and the board is not kept: after the window it answers as unknown and its strokes are gone. A third,
/// with the board off, has none.
#[tokio::test]
async fn board_for_everyone_not_kept_and_bounded() {
    let m = pack_with_config(
        "video.board.drawers: everyone\n  video.board.keep: false\n  video.board.max_strokes: 10",
    );
    let Some(w) = world_on(m).await else { return };
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let (ta, _) = w.people(w.site_a).await;
    let f = w
        .ok(
            "POST",
            "/test/scenarios/family_with_child",
            Some(json!({ "site": w.site_a })),
        )
        .await;
    let child = uuid(&f["child"]);
    let body = W::occ_body(
        w.site_a,
        (ta, child),
        None,
        "2027-03-01T16:00:00Z",
        "2027-03-01T17:00:00Z",
    );
    let tutorial = uuid(&w.occ_ok(body).await["id"]);
    board_room(&w, tutorial).await;
    // an earlier session where only a hand was raised: its board has no strokes, and loses the hand after the call
    let body = W::occ_body(
        w.site_a,
        (ta, child),
        None,
        "2027-03-01T14:00:00Z",
        "2027-03-01T15:00:00Z",
    );
    let quiet = uuid(&w.occ_ok(body).await["id"]);
    board_room(&w, quiet).await;
    w.ok(
        "POST",
        "/test/clock",
        Some(json!({ "set": "2027-03-01T14:00:00Z" })),
    )
    .await;
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/occurrences/{quiet}/hand"),
            &tok(child),
            Some(json!({ "up": true })),
        )
        .await;
    assert_eq!((st, &j["hands"]), (StatusCode::OK, &json!([child])), "{j}");
    let post = |who: Uuid, what: &str, body: J| {
        let w = &w;
        let t = tok(who);
        let p = format!("/v1/occurrences/{tutorial}/board/{what}");
        async move { w.req("POST", &p, &t, Some(body)).await }
    };
    let line = json!({ "color": 0, "width": 0, "points": [0, 0, 10, 10] });
    w.ok(
        "POST",
        "/test/clock",
        Some(json!({ "set": "2027-03-01T16:00:00Z" })),
    )
    .await;
    for n in 0..10 {
        let who = if n % 2 == 0 { ta } else { child };
        let (st, j) = post(who, "strokes", line.clone()).await;
        assert_eq!(st, StatusCode::OK, "EVERYONE DOES NOT DRAW ({n}): {j}");
    }
    let (st, j) = post(child, "strokes", line.clone()).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::CONFLICT, Some("board.full")),
        "A FULL BOARD TAKES ANOTHER STROKE: {j}"
    );
    let (st, j) = post(ta, "drawer", json!({ "party_id": child })).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("board.not_allowed")),
        "ONE IS LET DRAW WHEN EVERYONE DRAWS: {j}"
    );
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/occurrences/{tutorial}/hand"),
            &tok(child),
            Some(json!({ "up": true })),
        )
        .await;
    assert_eq!((st, &j["hands"]), (StatusCode::OK, &json!([child])), "{j}");
    w.ok(
        "POST",
        "/test/clock",
        Some(json!({ "set": "2027-03-01T17:16:00Z" })),
    )
    .await;
    let (st, j) = w
        .req(
            "GET",
            &format!("/v1/occurrences/{tutorial}/board"),
            &tok(ta),
            None,
        )
        .await;
    assert_eq!(
        st,
        StatusCode::NOT_FOUND,
        "A BOARD NOT KEPT IS READ AFTER THE CALL: {j}"
    );
    let (st, _) = w
        .req(
            "GET",
            &format!("/v1/occurrences/{quiet}/board"),
            &tok(ta),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let flow = kernel_api::RequestCtx::system(w.tenant, kernel_api::Cause::Flow);
    let kept = kernel_api::Records::list(
        w.s.kernel.as_ref(),
        &flow,
        "occurrence_boards",
        kernel_api::ListQuery::default(),
    )
    .await
    .unwrap();
    assert_eq!(
        kept.iter()
            .map(|b| b.get("strokes").cloned())
            .collect::<Vec<_>>(),
        vec![Some(Value::Json(json!([]))); 2],
        "A BOARD NOT KEPT KEEPS ITS STROKES AFTER THE CALL"
    );
    let hands_on = |o: Uuid| {
        kept.iter()
            .find(|b| b.get("occurrence_id") == Some(&Value::Uuid(o)))
            .and_then(|b| b.get("hands").cloned())
    };
    assert_eq!(
        hands_on(tutorial),
        Some(Value::Json(json!([]))),
        "A BOARD NOT KEPT KEEPS WHO HAD A HAND UP AFTER THE CALL"
    );
    assert_eq!(
        hands_on(quiet),
        Some(Value::Json(json!([]))),
        "A BOARD WITH ONLY A HAND UP KEEPS IT AFTER THE CALL"
    );
    w.done().await;

    let off = pack_with_config("video.board.enabled: false");
    let Some(w) = world_on(off).await else { return };
    let (ta, _) = w.people(w.site_a).await;
    let child = uuid(
        &w.ok(
            "POST",
            "/test/scenarios/family_with_child",
            Some(json!({ "site": w.site_a })),
        )
        .await["child"],
    );
    let body = W::occ_body(
        w.site_a,
        (ta, child),
        None,
        "2027-03-01T16:00:00Z",
        "2027-03-01T17:00:00Z",
    );
    let tutorial = uuid(&w.occ_ok(body).await["id"]);
    board_room(&w, tutorial).await;
    w.ok(
        "POST",
        "/test/clock",
        Some(json!({ "set": "2027-03-01T16:00:00Z" })),
    )
    .await;
    let t = w.s.auth.issue(w.tenant, ActorId(ta), 3600).unwrap();
    let (st, j) = w
        .req(
            "GET",
            &format!("/v1/occurrences/{tutorial}/board"),
            &t,
            None,
        )
        .await;
    assert_eq!(
        st,
        StatusCode::NOT_FOUND,
        "A BOARD SWITCHED OFF IS READ: {j}"
    );
    w.done().await;
}

/// k-collective-plan: a collective meeting and a field event are planned with several organisers and no pupil, any
/// other session names its pupil. Its people read it as before, nobody else does, and the pack's messages to the pupil
/// have nobody to go to: no job fails, planned, reminded, under way, over or cancelled.
#[tokio::test]
async fn a_meeting_and_an_event_are_planned_with_no_pupil() {
    let Some(w) = world().await else { return };
    let (lead, child) = w.people(w.site_a).await;
    let (org1, org2) = (w.people(w.site_a).await.0, w.people(w.site_a).await.0);
    let theme = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO ref_items (tenant_id, id, kind, code, label, status) VALUES ('{}', '{theme}', 'theme', 'news', 'News', 'active')",
        w.tenant.0
    ))
    .await;
    let body = |day: u8, by: Uuid, more: J| {
        let (from, to) = (
            format!("2027-02-{day:02}T16:00:00Z"),
            format!("2027-02-{day:02}T17:00:00Z"),
        );
        let mut b = W::occ_body(w.site_a, (by, child), None, &from, &to);
        b.as_object_mut().unwrap().remove("beneficiary_id");
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    let tok = |a: Uuid| w.s.auth.issue(w.tenant, ActorId(a), 3600).unwrap();
    let post = async |t: &str, path: &str, b: J| w.req("POST", path, t, Some(b)).await;
    let collective = json!({ "kind": "meeting", "meeting_type": "collective", "audience": "tutors", "theme_id": theme,
        "organisers": [org1, org2] });
    // The preview says there is no pupil to check, and keeps nothing.
    let (st, j) = post(
        &w.admin,
        "/v1/occurrences?dry_run=true",
        body(1, lead, collective.clone()),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["checks"]["beneficiary_id"], J::Null, "{j}");
    // Whoever may not plan is refused, naming themselves as its organiser or not.
    for who in [org1, child] {
        let mut own = collective.clone();
        own["organisers"] = json!([who]);
        let (st, j) = post(&tok(who), "/v1/occurrences", body(1, lead, own)).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "someone who may not plan: {j}");
    }
    let meeting = w.occ_ok(body(1, lead, collective.clone())).await;
    // Another one at that time, by other people: nobody is not a person who is busy.
    let (lead2, _) = w.people(w.site_a).await;
    let event = w
        .occ_ok(body(
            1,
            lead2,
            json!({ "kind": "field_event", "organisers": [lead2] }),
        ))
        .await;
    for (o, people) in [(&meeting, 3), (&event, 1)] {
        assert_eq!(o["beneficiary_id"], J::Null, "{o}");
        let path = format!("/v1/records/occurrence/{}", uuid(&o["id"]));
        let row = w.ok("GET", &path, None).await;
        assert_eq!(row["expected_count"], json!(people), "{row}");
        assert_eq!(row["beneficiary_label"], J::Null, "{row}");
    }
    // Any other session is for someone.
    for kind in ["tutorial", "joint"] {
        let (st, j) = post(
            &w.admin,
            "/v1/occurrences",
            body(2, lead, json!({ "kind": kind })),
        )
        .await;
        assert_eq!(
            (st, j["code"].as_str().unwrap_or_default()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                "occurrence.beneficiary_required"
            ),
            "a session for nobody: {kind}"
        );
    }
    // An organiser reads the meeting; a pupil who is not on it does not, in the list or alone.
    let one = format!("/v1/records/occurrence/{}", uuid(&meeting["id"]));
    for (who, sees) in [(org1, true), (child, false)] {
        let (st, _) = w.req("GET", &one, &tok(who), None).await;
        assert_eq!(st == StatusCode::OK, sees, "who reads a meeting");
        let (st, j) = w
            .req("GET", "/v1/records/occurrence", &tok(who), None)
            .await;
        assert_eq!((st, &j["total"]), (StatusCode::OK, &json!(i32::from(sees))));
    }
    // A pupil who joins it reads it, and gives no feedback on it: feedback is the pupil's a session was for.
    let on = json!({ "party_id": child, "role": "beneficiary" });
    let path = format!("/v1/occurrences/{}/participants", uuid(&meeting["id"]));
    w.ok("POST", &path, Some(on)).await;
    assert_eq!(
        w.req("GET", &one, &tok(child), None).await.0,
        StatusCode::OK
    );
    let (st, j) = post(
        &tok(child),
        "/v1/records/session_feedback",
        json!({ "occurrence_id": meeting["id"] }),
    )
    .await;
    assert_eq!(
        (st, &j["code"], &j["params"]["field"]),
        (
            StatusCode::CONFLICT,
            &json!("record.constraint"),
            &json!("beneficiary_id")
        ),
        "feedback on a meeting: {j}"
    );
    // Staff find it by who it is for and by its theme.
    for by in ["audience=tutors".to_string(), format!("theme_id={theme}")] {
        let j = w
            .ok("GET", &format!("/v1/records/occurrence?f.{by}"), None)
            .await;
        assert_eq!(ids(&j["items"]), [uuid(&meeting["id"])], "{by}");
    }
    let mut here = collective.clone();
    here["delivery_mode"] = json!("in_person");
    let held = w.occ_ok(body(4, lead2, here)).await;
    let off = w.occ_ok(body(3, lead, collective)).await;
    let cancel = format!("/v1/commands/occurrences/{}/cancel", uuid(&off["id"]));
    let why = json!({ "inputs": { "reason": "site_closed" } });
    w.ok("POST", &cancel, Some(why)).await;
    for at in [
        "2027-01-31T17:30:00Z",
        "2027-02-01T16:20:00Z",
        "2027-02-01T18:00:00Z",
    ] {
        w.ok("POST", "/test/clock", Some(json!({ "set": at })))
            .await;
        let j = w.ok("POST", "/test/timers/run", None).await;
        assert_eq!(
            (&j["jobs"]["dead"], &j["jobs"]["retried"]),
            (&json!(0), &json!(0)),
            "a message to nobody fails at {at}: {j}"
        );
    }
    // Held in person, with an organiser there: it settles, and has no report, which is about a pupil.
    let held = uuid(&held["id"]);
    let run = async |at: &str| {
        w.ok("POST", "/test/clock", Some(json!({ "set": at })))
            .await;
        w.ok("POST", "/test/timers/run", None).await
    };
    run("2027-02-04T16:30:00Z").await;
    let path = format!("/v1/records/participation?f.occurrence_id={held}&f.party_id={org1}");
    let row = w.ok("GET", &path, None).await["items"][0].clone();
    let path = format!("/v1/records/participation/{}", uuid(&row["id"]));
    let there = json!({ "attendance": "present", "version": row["version"] });
    w.ok("PATCH", &path, Some(there)).await;
    let j = run("2027-02-04T23:30:00Z").await;
    let row = w
        .ok("GET", &format!("/v1/records/occurrence/{held}"), None)
        .await;
    assert_eq!(
        (&row["status"], &row["has_report"], &j["jobs"]["retried"]),
        (&json!("done"), &J::Null, &json!(0)),
        "a meeting that was held settles: {j}"
    );
    w.done().await;
}
