//! Periodic service-commitment reports opened for a site in one go (G54, `POST /v1/period-reports`): a coordinator
//! of the site opens one `to_enter` report per person serving there for a period, a second run opens none (the
//! existing ones are counted as skipped), a preview writes nothing, and the batch is the caller's own: a coordinator
//! of another site, another agency and a site unknown to the caller get one answer (404), a tutor opens nothing, and
//! a batch larger than the configured maximum is refused whole. Every refusal follows the positive case on the same
//! data.
#![cfg(feature = "testkit")]

use std::collections::{BTreeMap, BTreeSet};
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

const PATH: &str = "/v1/period-reports";

/// `tutor`, `tutor2` and `coord_self` (who also manages the site) serve at site A, `tutor_b` at site B; `parent` is
/// a guardian at site A (no tutor membership); `coord_a` and `coord_b` manage their sites; `manager` the network;
/// `remote` is a remote coordinator of the network, who reads the sites but may not open reports; `other` manages
/// another agency.
const PEOPLE: [&str; 10] = [
    "manager",
    "coord_a",
    "coord_self",
    "coord_b",
    "tutor",
    "tutor2",
    "tutor_b",
    "parent",
    "remote",
    "other",
];

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    site_a: Uuid,
    site_b: Uuid,
    other_site: Uuid,
    tok: BTreeMap<&'static str, String>,
    id: BTreeMap<&'static str, Uuid>,
}

/// The world, with `report.period_batch_max` set on the platform when `max` is given.
async fn world(max: Option<i64>) -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site_a, site_b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[
            (net, None, "Network"),
            (site_a, Some(net), "North site"),
            (site_b, Some(net), "South site"),
        ],
    )
    .await;
    let id: BTreeMap<&'static str, Uuid> = PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    let members: [(&str, Uuid, &str, Vec<Uuid>); 10] = [
        ("manager", net, "manager", vec![]),
        ("coord_a", site_a, "coordinator", vec![site_a]),
        ("coord_self", site_a, "coordinator", vec![site_a]),
        ("coord_self", site_a, "tutor", vec![]),
        ("coord_b", site_b, "coordinator", vec![site_b]),
        ("tutor", site_a, "tutor", vec![]),
        ("tutor2", site_a, "tutor", vec![]),
        ("tutor_b", site_b, "tutor", vec![]),
        ("parent", site_a, "parent", vec![]),
        ("remote", net, "remote_coordinator", vec![net]),
    ];
    for (who, unit, role, scope) in &members {
        db.bootstrap_member(tenant, ActorId(id[who]), *unit, role, scope)
            .await;
    }
    let other_tenant = TenantId(Uuid::new_v4());
    db.add_tenant(other_tenant, true).await;
    let other_site = Uuid::new_v4();
    db.add_org(other_tenant, &[(other_site, None)]).await;
    db.bootstrap_member(
        other_tenant,
        ActorId(id["other"]),
        other_site,
        "manager",
        &[],
    )
    .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let mut kernel = db.kernel(clock.clone()).with_manifest(man);
    if let Some(n) = max {
        kernel = kernel
            .with_platform_setting("report.period_batch_max", json!(n))
            .unwrap();
    }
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
        let t = if who == "other" { other_tenant } else { tenant };
        tok.insert(who, s.auth.issue(t, ActorId(id[who]), 3600).unwrap());
    }
    Some(W {
        s,
        db,
        tenant,
        site_a,
        site_b,
        other_site,
        tok,
        id,
    })
}

impl W {
    /// `POST /v1/period-reports{q}` as `who` for `site` over the period starting `starts` (and ending `ends`).
    async fn batch(
        &self,
        who: &str,
        q: &str,
        site: Uuid,
        starts: &str,
        ends: &str,
    ) -> (StatusCode, J) {
        let body = json!({ "site_id": site, "period_starts_on": starts, "period_ends_on": ends });
        let req = Request::builder()
            .method("POST")
            .uri(format!("{PATH}{q}"))
            .header("authorization", format!("Bearer {}", self.tok[who]))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    /// The March batch at `site` as `who`.
    async fn march(&self, who: &str, site: Uuid) -> (StatusCode, J) {
        self.batch(who, "", site, "2026-03-01", "2026-03-31").await
    }

    /// The people a batch's answer opened reports for.
    fn people(&self, j: &J) -> BTreeSet<Uuid> {
        j["items"]
            .as_array()
            .unwrap_or_else(|| panic!("no items: {j}"))
            .iter()
            .map(|r| r["person_id"].as_str().unwrap().parse().unwrap())
            .collect()
    }

    /// The people of a batch's answer, none when it opened nothing or was refused.
    fn people_or_none(&self, j: &J) -> BTreeSet<Uuid> {
        if j["items"].is_array() {
            self.people(j)
        } else {
            BTreeSet::new()
        }
    }

    fn ids(&self, who: &[&str]) -> BTreeSet<Uuid> {
        who.iter().map(|w| self.id[w]).collect()
    }

    /// How many reports the tenant stores, read past every policy.
    async fn stored(&self) -> i64 {
        self.db.count(self.tenant, "vsc_reports").await
    }

    /// Stored reports about `person` for the period starting `starts`.
    async fn stored_for(&self, person: &str, starts: &str) -> i64 {
        self.db
            .scalar(&format!(
                "SELECT count(*)::int8 FROM vsc_reports WHERE tenant_id = '{}' AND person_id = '{}' \
                 AND period_starts_on = '{starts}'",
                self.tenant.0, self.id[person]
            ))
            .await
    }
}

/// G54: a coordinator of the site opens one `to_enter` report per person serving there (not a guardian, not someone
/// serving at another site), for the period asked; a second run opens none and counts them as skipped; a new period
/// opens a new set; a report opened by hand before the batch is skipped, not doubled.
#[tokio::test]
async fn a_site_coordinator_opens_each_serving_persons_report_once() {
    let Some(w) = world(None).await else { return };
    let (st, j) = w.march("coord_a", w.site_a).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(
        w.people(&j),
        w.ids(&["tutor", "tutor2", "coord_self"]),
        "a batch opens a report for each person serving at the site: {j}"
    );
    for r in j["items"].as_array().unwrap() {
        assert_eq!(r["status"], "to_enter", "{r}");
        assert_eq!(r["site_id"], json!(w.site_a), "{r}");
        assert_eq!(r["period_starts_on"], "2026-03-01", "{r}");
        assert_eq!(r["period_ends_on"], "2026-03-31", "{r}");
    }
    assert_eq!(j["skipped"], 0, "{j}");
    assert_eq!(w.stored().await, 3, "the batch stores what it answers");

    // Run again: nothing new, every person counted as already having theirs.
    let (st, j) = w.march("coord_a", w.site_a).await;
    assert_eq!(
        (st, w.people_or_none(&j), j["skipped"].clone()),
        (StatusCode::CREATED, BTreeSet::new(), json!(3)),
        "a second batch for the same period opens no report twice: {j}"
    );
    // Another coordinator of the same site runs it too: still one report per person.
    let (st, j) = w.march("coord_self", w.site_a).await;
    assert_eq!(
        (st, j["skipped"].clone()),
        (StatusCode::CREATED, json!(3)),
        "{j}"
    );
    for p in ["tutor", "tutor2", "coord_self"] {
        assert_eq!(
            w.stored_for(p, "2026-03-01").await,
            1,
            "{p}: one March report"
        );
    }

    // A new period is a new set.
    let (st, j) = w
        .batch("coord_a", "", w.site_a, "2026-04-01", "2026-04-30")
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(w.people(&j).len(), 3, "{j}");
    assert_eq!(w.stored().await, 6);

    // A report opened by hand before the batch is skipped, the others opened.
    let (st, j) = {
        let body = json!({
            "person_id": w.id["tutor"], "site_id": w.site_a,
            "period_starts_on": "2026-05-01", "period_ends_on": "2026-05-31",
        });
        let req = Request::builder()
            .method("POST")
            .uri("/v1/records/vsc_report")
            .header("authorization", format!("Bearer {}", w.tok["coord_a"]))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app(w.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let b = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice::<J>(&b).unwrap_or(J::Null))
    };
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let (st, j) = w
        .batch("coord_a", "", w.site_a, "2026-05-01", "2026-05-31")
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(
        (w.people(&j), j["skipped"].clone()),
        (w.ids(&["tutor2", "coord_self"]), json!(1)),
        "a report opened by hand is skipped: {j}"
    );
    assert_eq!(w.stored_for("tutor", "2026-05-01").await, 1);

    // Site B's batch opens site B's people only.
    let (st, j) = w.march("coord_b", w.site_b).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(w.people(&j), w.ids(&["tutor_b"]), "{j}");
}

/// G54: the batch is the caller's. A coordinator of another site, another agency and anyone asking for an unknown
/// site get the same 404 and open nothing; a tutor, who may not open reports, opens nothing; a remote coordinator,
/// who reads the site but may not create reports, gets 403 and opens nothing; a period that ends
/// before it starts is refused whole.
#[tokio::test]
async fn a_batch_outside_the_callers_scope_opens_nothing() {
    let Some(w) = world(None).await else { return };
    // The positive case on the same data first: the coordinator of site A may.
    let (st, j) = w
        .batch(
            "coord_a",
            "?dry_run=true",
            w.site_a,
            "2026-03-01",
            "2026-03-31",
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(w.people(&j).len(), 3, "{j}");

    let unknown = w.march("coord_b", Uuid::new_v4()).await;
    let other_site = w.march("coord_b", w.site_a).await;
    assert_eq!(
        (other_site.0, &other_site.1),
        (StatusCode::NOT_FOUND, &unknown.1),
        "a coordinator of another site reads the site like an unknown one: {unknown:?}"
    );
    assert_eq!(unknown.0, StatusCode::NOT_FOUND, "{}", unknown.1);
    let other_agency = w.march("other", w.site_a).await;
    assert_eq!(
        other_agency.0,
        StatusCode::NOT_FOUND,
        "another agency: {}",
        other_agency.1
    );
    let (st, j) = w.march("other", w.other_site).await;
    assert_eq!(
        (st, w.people(&j)),
        (StatusCode::CREATED, BTreeSet::new()),
        "another agency's own site has no one of ours: {j}"
    );
    let (st, j) = w.march("tutor", w.site_a).await;
    assert!(
        st.is_client_error(),
        "a tutor may not open the site's reports: {st} {j}"
    );
    // A remote coordinator reads the site, so the batch reaches the check on each report it would create.
    let (st, j) = w.march("remote", w.site_a).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("access.forbidden")),
        "a reader of the site who may not create reports is refused: {j}"
    );
    let (st, j) = w
        .batch("coord_a", "", w.site_a, "2026-03-31", "2026-03-01")
        .await;
    assert!(
        st.is_client_error(),
        "a period ending before it starts: {st} {j}"
    );
    assert_eq!(w.stored().await, 0, "no refused batch stored a report");
}

/// G54: a preview answers what the batch would open, with every check, and stores nothing; the real run then opens
/// the same reports.
#[tokio::test]
async fn a_previewed_batch_stores_nothing() {
    let Some(w) = world(None).await else { return };
    let (st, j) = w
        .batch(
            "manager",
            "?dry_run=true",
            w.site_a,
            "2026-03-01",
            "2026-03-31",
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(j["dry_run"], true, "{j}");
    let previewed = w.people(&j);
    assert_eq!(previewed, w.ids(&["tutor", "tutor2", "coord_self"]), "{j}");
    assert_eq!(w.stored().await, 0, "a preview stores no report");
    let (st, j) = w.march("manager", w.site_a).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(
        w.people(&j),
        previewed,
        "the run opens what the preview showed"
    );
    assert_eq!(w.stored().await, 3);
}

/// G54: a site with more serving people than `report.period_batch_max` is refused whole (409
/// `report_period.too_many`, naming the maximum), never cut short; at the maximum it runs.
#[tokio::test]
async fn a_batch_past_the_maximum_is_refused_whole() {
    let Some(w) = world(Some(2)).await else {
        return;
    };
    let (st, j) = w.march("coord_b", w.site_b).await;
    assert_eq!(st, StatusCode::CREATED, "under the maximum: {j}");
    let (st, j) = w.march("coord_a", w.site_a).await;
    assert_eq!(
        (st, j["code"].clone()),
        (StatusCode::CONFLICT, json!("report_period.too_many")),
        "a batch past the maximum is refused whole: {j}"
    );
    assert_eq!(
        w.stored_for("tutor", "2026-03-01").await,
        0,
        "a batch past the maximum opens no report"
    );
}
