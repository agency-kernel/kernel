//! Distinct people per site (G-PCA2-7): a count of sessions can count the distinct values of one field instead of
//! rows (`distinct=beneficiary_id`, with `by=site_id`): the pupils and the tutors met at each school. The count runs
//! under the reader's own view and the request's filters like every count, in the total too; the field must be one
//! the list may filter on, as for `by`.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use serde_json::Value as J;
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    net: Uuid,
    site_a: Uuid,
    site_b: Uuid,
    manager: String,
    coord_a: String,
    remote: String,
    other_manager: String,
}

async fn world() -> Option<W> {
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
    let (m, c, rc) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.bootstrap_member(tenant, ActorId(m), net, "manager", &[])
        .await;
    db.bootstrap_member(tenant, ActorId(c), site_a, "coordinator", &[site_a])
        .await;
    db.bootstrap_member(tenant, ActorId(rc), net, "remote_coordinator", &[net])
        .await;
    let other = TenantId(Uuid::new_v4());
    db.add_tenant(other, true).await;
    let (other_site, om) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(other, &[(other_site, None)]).await;
    db.bootstrap_member(other, ActorId(om), other_site, "manager", &[])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let kernel = Arc::new(server::edge::widest_rates(man).into_iter().fold(
        db.kernel(clock.clone()).with_manifest(man),
        |k, (key, v)| k.with_platform_setting(key, v).unwrap(),
    ));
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
    let tok = |t: TenantId, a: Uuid| s.auth.issue(t, ActorId(a), 3600).unwrap();
    let (manager, coord_a, remote, other_manager) = (
        tok(tenant, m),
        tok(tenant, c),
        tok(tenant, rc),
        tok(other, om),
    );
    Some(W {
        s,
        db,
        tenant,
        net,
        site_a,
        site_b,
        manager,
        coord_a,
        remote,
        other_manager,
    })
}

impl W {
    async fn call(&self, path: &str, tok: &str) -> (StatusCode, J) {
        let req = Request::builder()
            .method("GET")
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .body(Body::empty())
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    /// One session at `site` in `status` and `mode`, for `pupil` with `tutor`, written straight to the table.
    async fn session(&self, site: Uuid, status: &str, mode: &str, pupil: Uuid, tutor: Uuid) {
        self.db
            .exec(&format!(
                "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, delivery_mode, \
                 title, starts_at, ends_at) VALUES ('{}', '{}', '{site}', '{tutor}', '{pupil}', '{status}', '{mode}', \
                 'Session', now(), now() + interval '1 hour');",
                self.tenant.0,
                Uuid::new_v4(),
            ))
            .await;
    }

    /// `(total, by site_id)` of a count request, asserting it answered.
    async fn counts(&self, tok: &str, q: &str) -> (i64, J) {
        let (st, j) = self
            .call(&format!("/v1/records/occurrence/count{q}"), tok)
            .await;
        assert_eq!(st, StatusCode::OK, "{q}: {j}");
        (j["total"].as_i64().unwrap(), j["by"]["site_id"].clone())
    }
}

/// G-PCA2-7: per site, the distinct pupils and tutors of its sessions; a pupil seen twice at a site counts once there,
/// and once in the total even when seen at both sites. Filters narrow the sessions counted; the reader's view narrows
/// them too (the site coordinator counts their site only, the remote coordinator only remote sessions); another
/// agency counts none of ours.
#[tokio::test]
async fn sessions_count_distinct_people_per_site_under_the_readers_view() {
    let Some(w) = world().await else { return };
    let (p1, p2, p3) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let (t1, t2) = (Uuid::new_v4(), Uuid::new_v4());
    // North: p1 twice with t1 (in person), p2 with t1 (remote), p3 with t2 (planned). South: p1 and p3 with t2 (remote).
    w.session(w.site_a, "done", "in_person", p1, t1).await;
    w.session(w.site_a, "done", "in_person", p1, t1).await;
    w.session(w.site_a, "done", "remote", p2, t1).await;
    w.session(w.site_a, "planned", "in_person", p3, t2).await;
    w.session(w.site_b, "done", "remote", p1, t2).await;
    w.session(w.site_b, "done", "remote", p3, t2).await;

    let a = w.site_a.to_string();
    let b = w.site_b.to_string();
    // rows first: the same request without `distinct` counts sessions
    let (rows, by_rows) = w.counts(&w.manager, "?by=site_id").await;
    assert_eq!(
        (rows, by_rows[&a].as_i64(), by_rows[&b].as_i64()),
        (6, Some(4), Some(2)),
        "sessions per site"
    );
    // distinct pupils: North p1, p2, p3; South p1, p3; three pupils in all
    let (total, by) = w
        .counts(&w.manager, "?by=site_id&distinct=beneficiary_id")
        .await;
    assert_eq!(
        (total, by[&a].as_i64(), by[&b].as_i64()),
        (3, Some(3), Some(2)),
        "G-PCA2-7: distinct pupils per site and in all"
    );
    assert!(
        by.get(w.net.to_string()).is_none(),
        "no session is held at the network unit"
    );
    // distinct tutors: North t1, t2; South t2
    let (total, by) = w
        .counts(&w.manager, "?by=site_id&distinct=provider_id")
        .await;
    assert_eq!(
        (total, by[&a].as_i64(), by[&b].as_i64()),
        (2, Some(2), Some(1)),
        "distinct tutors per site"
    );
    // the request's filters narrow the sessions counted: done sessions only (p3 at North was planned)
    let (total, by) = w
        .counts(
            &w.manager,
            "?by=site_id&distinct=beneficiary_id&f.status=done",
        )
        .await;
    assert_eq!(
        (total, by[&a].as_i64(), by[&b].as_i64()),
        (3, Some(2), Some(2)),
        "filters apply to a distinct count"
    );
    // the site coordinator counts the sessions they may read: North only
    let (total, by) = w
        .counts(&w.coord_a, "?by=site_id&distinct=beneficiary_id")
        .await;
    assert_eq!(
        (total, by[&a].as_i64(), by.get(&b)),
        (3, Some(3), None),
        "the site coordinator's view"
    );
    // the remote coordinator reads remote sessions only: p2 at North, p1 and p3 at South
    let (total, by) = w
        .counts(&w.remote, "?by=site_id&distinct=beneficiary_id")
        .await;
    assert_eq!(
        (total, by[&a].as_i64(), by[&b].as_i64()),
        (3, Some(1), Some(2)),
        "the remote coordinator's view"
    );
    // another agency counts nothing of ours
    let (total, by) = w
        .counts(&w.other_manager, "?by=site_id&distinct=beneficiary_id")
        .await;
    assert_eq!(
        (total, by.as_object().map(|m| m.len())),
        (0, Some(0)),
        "another agency's count"
    );
}

/// G-PCA2-7: the distinct field follows the rule of `by`: a field the list may filter on; any other (here the
/// session's title, a text field not filterable) is refused before any read, as is an unknown one.
#[tokio::test]
async fn a_distinct_count_takes_only_a_filterable_field() {
    let Some(w) = world().await else { return };
    for (q, code) in [
        ("?distinct=title", "list.not_filterable"),
        ("?by=site_id&distinct=title", "list.not_filterable"),
        ("?distinct=no_such_field", "list.not_filterable"),
    ] {
        let (st, j) = w
            .call(&format!("/v1/records/occurrence/count{q}"), &w.manager)
            .await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code)),
            "G-PCA2-7: a distinct field the list does not filter on is refused ({q}): {j}"
        );
    }
}
