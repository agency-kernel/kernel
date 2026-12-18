//! G-PCA-7: a list read by a set of record ids (`{"field": "id", "op": "in", "values": [..]}`), over HTTP on a real
//! database, not mocked. chart@1 names its top categories this way (spikes/s4-ui/web/src/blocks/chart/hooks.ts), on
//! entities whose list declares no `id` filter. The read runs under the reader's own view, as any list read: an id
//! the reader cannot see (another site for a coordinator, another agency, an id nobody holds) just drops out, and the
//! answer is the same as for an unknown id.
#![cfg(feature = "testkit")]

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

struct W {
    s: Shared,
    net: Uuid,
    site: Uuid,
    site_b: Uuid,
    other_site: Uuid,
    manager: String,
    /// A coordinator of `site` only: sees the people of `site`, not those of `site_b`.
    coordinator: String,
    other_manager: String,
    db: TestDb,
}

async fn world() -> Option<W> {
    let man = manifest::tutoring();
    let db = TestDb::new().await?;
    let (tenant, other) = (TenantId(Uuid::new_v4()), TenantId(Uuid::new_v4()));
    let (net, site, site_b, other_site) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let (m, co, om) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    db.add_org(
        tenant,
        &[(net, None), (site, Some(net)), (site_b, Some(net))],
    )
    .await;
    db.bootstrap_member(tenant, ActorId(m), net, "manager", &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(co), site, "coordinator", &[site])
        .await;
    db.add_tenant(other, true).await;
    db.add_org(other, &[(other_site, None)]).await;
    db.bootstrap_member(other, ActorId(om), other_site, "manager", &[])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let kernel = Arc::new(
        server::edge::widest_rates(man)
            .into_iter()
            .fold(db.kernel_on(clock.clone(), man), |k, (key, v)| {
                k.with_platform_setting(key, v).unwrap()
            }),
    );
    let s = Arc::new(AppState {
        kernel,
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let manager = s.auth.issue(tenant, ActorId(m), 3600).unwrap();
    let coordinator = s.auth.issue(tenant, ActorId(co), 3600).unwrap();
    let other_manager = s.auth.issue(other, ActorId(om), 3600).unwrap();
    Some(W {
        s,
        net,
        site,
        site_b,
        other_site,
        manager,
        coordinator,
        other_manager,
        db,
    })
}

impl W {
    async fn call(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (StatusCode, J) {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"));
        if body.is_some() {
            req = req.header("content-type", "application/json");
        }
        let req = req
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        let res = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }
    /// A person of `site`, made by `tok`; its id.
    async fn person(&self, tok: &str, site: Uuid, last: &str) -> Uuid {
        let (st, j) = self
            .call(
                "POST",
                "/v1/records/individual",
                tok,
                Some(json!({ "site_id": site, "first_name": "Tia", "last_name": last, "kind": "tutor" })),
            )
            .await;
        assert_eq!(st, StatusCode::CREATED, "{last}: {j}");
        j["id"].as_str().unwrap().parse().unwrap()
    }
    /// The answer to `tok`'s list read of `entity` with `filter`.
    async fn read(&self, tok: &str, entity: &str, filter: &J) -> (StatusCode, J) {
        let q = urlencode(&filter.to_string());
        self.call(
            "GET",
            &format!("/v1/records/{entity}?filter={q}&limit=50"),
            tok,
            None,
        )
        .await
    }
    /// Column `col` of each row `tok` reads of `entity` by the ids `ids`, sorted.
    async fn by_ids(&self, tok: &str, entity: &str, ids: &[Uuid], col: &str) -> Vec<String> {
        let f = json!({ "field": "id", "op": "in", "values": ids });
        let (st, j) = self.read(tok, entity, &f).await;
        assert_eq!(st, StatusCode::OK, "ID SET READ refused: {entity} {f}: {j}");
        let mut out: Vec<String> = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r[col].as_str().unwrap().to_string())
            .collect();
        out.sort();
        out
    }
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The chart's own read: the org units of a set of ids, with their names. `org_unit` declares no `id` filter.
#[tokio::test]
async fn org_units_are_read_by_a_set_of_ids() {
    let Some(w) = world().await else { return };
    let ids = |v: &[Uuid]| v.iter().map(Uuid::to_string).collect::<Vec<_>>();
    let mut want = ids(&[w.site, w.site_b]);
    want.sort();
    assert_eq!(
        w.by_ids(
            &w.manager,
            "org_unit",
            &[w.site, w.site_b, w.other_site, Uuid::new_v4()],
            "id"
        )
        .await,
        want,
        "another agency's unit and an id nobody holds drop out"
    );
    assert_eq!(
        w.by_ids(
            &w.other_manager,
            "org_unit",
            &[w.site, w.site_b, w.net],
            "id"
        )
        .await,
        Vec::<String>::new(),
        "no unit of another agency, by its id"
    );
    assert_eq!(
        w.by_ids(&w.other_manager, "org_unit", &[w.other_site], "id")
            .await,
        ids(&[w.other_site])
    );
}

/// Under the reader's view: a coordinator of one site reads, by id, only the people of that site; the manager of the
/// network reads both; another agency's manager reads none. The answer for a person the reader cannot see is the
/// answer for an id nobody holds (no leak by count).
#[tokio::test]
async fn people_are_read_by_id_under_the_readers_view() {
    let Some(w) = world().await else { return };
    let ana = w.person(&w.manager, w.site, "Ana").await;
    let bo = w.person(&w.manager, w.site_b, "Bo").await;
    let cy = w.person(&w.other_manager, w.other_site, "Cy").await;
    let all = [ana, bo, cy, Uuid::new_v4()];
    assert_eq!(
        w.by_ids(&w.manager, "individual", &all, "last_name").await,
        ["Ana", "Bo"]
    );
    assert_eq!(
        w.by_ids(&w.coordinator, "individual", &all, "last_name")
            .await,
        ["Ana"],
        "a person of another site drops out"
    );
    assert_eq!(
        w.by_ids(&w.coordinator, "individual", &[bo], "last_name")
            .await,
        w.by_ids(&w.coordinator, "individual", &[Uuid::new_v4()], "last_name")
            .await,
        "an unseen person reads as an unknown id"
    );
    assert_eq!(
        w.by_ids(&w.other_manager, "individual", &all, "last_name")
            .await,
        ["Cy"]
    );
}

/// Only `in`, of ids: anything else on `id` is refused as before, and the declared value limit holds.
#[tokio::test]
async fn the_id_filter_takes_a_set_of_ids_only() {
    let Some(w) = world().await else { return };
    let code = |j: &J| j["code"].as_str().map(str::to_string);
    for (f, want) in [
        (
            json!({"field": "id", "op": "eq", "value": w.site}),
            "filter.bad_operator",
        ),
        (
            json!({"field": "id", "op": "not_in", "values": [w.site]}),
            "filter.bad_operator",
        ),
        (
            json!({"field": "id", "op": "in", "values": ["not-an-id"]}),
            "filter.bad_value",
        ),
        (
            json!({"field": "id", "op": "in", "values": vec![Uuid::nil(); 1000]}),
            "filter.too_many_values",
        ),
    ] {
        let (st, j) = w.read(&w.manager, "org_unit", &f).await;
        assert_eq!(
            (st, code(&j).as_deref()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(want)),
            "ID FILTER OPERATOR: {f}: {j}"
        );
    }
}

/// A shared saved view never hands its reader the id of a record they cannot see (docs/filters.md), on the entity's
/// own id as on a reference: the manager's view names Bo (site B) and Ana (site A); shared with the coordinator role
/// (set by the owner database here: sharing itself is tested elsewhere), the site-A coordinator gets Ana and a
/// reason, and Bo's id appears nowhere in the answer. The owner keeps both.
#[tokio::test]
async fn a_shared_view_drops_the_ids_its_reader_cannot_see() {
    let Some(w) = world().await else { return };
    let ana = w.person(&w.manager, w.site, "Ana").await;
    let bo = w.person(&w.manager, w.site_b, "Bo").await;
    let (st, v) = w
        .call(
            "POST",
            "/v1/views/individual",
            &w.manager,
            Some(json!({ "name": "Both", "definition": {"filter":
                {"field": "id", "op": "in", "values": [bo, ana]}}})),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    w.db.exec(&format!(
        "UPDATE saved_views SET role = 'coordinator' WHERE id = '{}'",
        v["id"].as_str().unwrap()
    ))
    .await;
    let (st, own) = w
        .call("GET", "/v1/views/individual", &w.manager, None)
        .await;
    assert_eq!(st, StatusCode::OK, "{own}");
    assert!(
        own.to_string().contains(&bo.to_string()),
        "the owner, who sees Bo, keeps the id: {own}"
    );
    let (st, cv) = w
        .call("GET", "/v1/views/individual", &w.coordinator, None)
        .await;
    assert_eq!(st, StatusCode::OK, "{cv}");
    assert!(
        !cv.to_string().contains(&bo.to_string()),
        "ID VIEW HIDES: a shared view gave its reader the id of a person they cannot see: {cv}"
    );
    let view = &cv["items"][0];
    assert_eq!(
        view["definition"]["filter"],
        json!({"field": "id", "op": "in", "values": [ana]}),
        "the visible id is kept"
    );
    assert_eq!(
        (
            view["degraded"][0]["code"].as_str(),
            view["degraded"][0]["params"]["count"].as_i64()
        ),
        (Some("view.value_hidden"), Some(1)),
        "the reader is told one value was hidden: {view}"
    );
}
