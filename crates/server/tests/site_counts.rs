//! Sessions done per site (G52): a read-model count on `org_unit` of the done sessions held at the unit, counted
//! under the reader's own view of the sessions (a narrower reader counts only what they may read), sortable and
//! filterable through the records edge, so a list ranked by it is the sites' ranking.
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

    /// The units a reader lists for `q`, in order, each with its count of done sessions.
    async fn ranking(&self, tok: &str, q: &str) -> Vec<(Uuid, i64)> {
        let (st, j) = self.call(&format!("/v1/records/org_unit{q}"), tok).await;
        assert_eq!(st, StatusCode::OK, "{q}: {j}");
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                (
                    r["id"].as_str().unwrap().parse().unwrap(),
                    r["sessions_done"].as_i64().unwrap_or(-1),
                )
            })
            .collect()
    }

    /// The count a reader sees on one unit (-1: the unit is not in their list).
    async fn count(&self, tok: &str, unit: Uuid) -> i64 {
        self.ranking(tok, "?limit=100")
            .await
            .into_iter()
            .find(|(u, _)| *u == unit)
            .map_or(-1, |(_, n)| n)
    }

    /// Sessions at `site` in `status` and `mode`, written straight to the table (the count reads the table).
    async fn sessions(&self, site: Uuid, status: &str, mode: &str, n: usize) {
        let mut sql = String::new();
        for _ in 0..n {
            sql.push_str(&format!(
                "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, delivery_mode, \
                 title, starts_at, ends_at) VALUES ('{}', '{}', '{site}', '{}', '{}', '{status}', '{mode}', 'Session', \
                 now(), now() + interval '1 hour');",
                self.tenant.0,
                Uuid::new_v4(),
                Uuid::new_v4(),
                Uuid::new_v4()
            ));
        }
        self.db.exec(&sql).await;
    }
}

/// G52: each unit counts the done sessions held at it (planned, cancelled and archived ones do not count), under
/// the reader's own view: the manager counts every session, the site coordinator lists only the units they manage,
/// the remote coordinator lists every unit but counts only the remote sessions they may read, another agency counts
/// none of ours. Sorted by the count through the edge, the sites come out ranked; the count filters too.
#[tokio::test]
async fn sites_count_their_done_sessions_under_the_readers_view() {
    let Some(w) = world().await else { return };
    // North: 3 done in person, 1 done remote, 2 planned, 1 cancelled. South: 2 done in person, 3 done remote,
    // 1 archived (done before it was archived: never counted as done).
    w.sessions(w.site_a, "done", "in_person", 3).await;
    w.sessions(w.site_a, "done", "remote", 1).await;
    w.sessions(w.site_a, "planned", "in_person", 2).await;
    w.sessions(w.site_a, "cancelled", "in_person", 1).await;
    w.sessions(w.site_b, "done", "in_person", 2).await;
    w.sessions(w.site_b, "done", "remote", 3).await;
    w.sessions(w.site_b, "archived", "remote", 1).await;

    // Each site counts the sessions held at it (`site_id`): both sites count some, the network unit none.
    let (a, b, n) = (
        w.count(&w.manager, w.site_a).await,
        w.count(&w.manager, w.site_b).await,
        w.count(&w.manager, w.net).await,
    );
    assert!(
        a > 0 && b > 0 && n == 0,
        "sessions are counted at the site they are held at: {a} {b} {n}"
    );
    // Only done sessions count: North holds 7 sessions, 4 of them done; South 6, 5 done (one archived).
    assert_eq!((a, b), (4, 5), "only done sessions count at a site");
    // The manager reads every session: the totals, and nothing at the network unit itself.
    for (unit, n) in [(w.site_a, 4), (w.site_b, 5), (w.net, 0)] {
        assert_eq!(
            w.count(&w.manager, unit).await,
            n,
            "the manager's count of {unit}"
        );
    }
    // The site coordinator lists the unit they manage, with its full count, and not the other site at all.
    assert_eq!(
        w.count(&w.coord_a, w.site_a).await,
        4,
        "the site coordinator's count"
    );
    assert_eq!(
        w.count(&w.coord_a, w.site_b).await,
        -1,
        "the other site is outside the coordinator's reach"
    );
    // The remote coordinator lists every unit but reads remote sessions only: a narrower count of the same units.
    assert_eq!(
        (
            w.count(&w.remote, w.site_a).await,
            w.count(&w.remote, w.site_b).await
        ),
        (1, 3),
        "the remote coordinator's counts (in-person sessions are not theirs to read)"
    );
    // Another agency counts none of ours, and lists none of our units.
    let other = w.ranking(&w.other_manager, "?limit=100").await;
    assert!(
        other
            .iter()
            .all(|(u, n)| ![w.net, w.site_a, w.site_b].contains(u) && *n == 0),
        "another agency: {other:?}"
    );

    // Ranked by the count through the edge, most sessions first, each reader by their own count.
    assert_eq!(
        w.ranking(&w.manager, "?sort=-sessions_done&limit=100")
            .await,
        vec![(w.site_b, 5), (w.site_a, 4), (w.net, 0)],
        "the manager's ranking"
    );
    assert_eq!(
        w.ranking(&w.remote, "?sort=-sessions_done&limit=100").await,
        vec![(w.site_b, 3), (w.site_a, 1), (w.net, 0)],
        "the remote coordinator's ranking"
    );
    assert_eq!(
        w.ranking(&w.manager, "?sort=sessions_done&limit=1").await,
        vec![(w.net, 0)],
        "ascending: the unit with none first"
    );
    // Filtered by the count, under the reader's view: the same filter finds different sites for different readers.
    let exactly = |tok: &'static str, n: i64| {
        let w = &w;
        async move {
            let tok = match tok {
                "manager" => &w.manager,
                _ => &w.remote,
            };
            w.ranking(tok, &format!("?f.sessions_done={n}")).await
        }
    };
    assert_eq!(
        (exactly("manager", 4).await, exactly("remote", 4).await),
        (vec![(w.site_a, 4)], vec![]),
        "a count filter under the reader's view (four)"
    );
    assert_eq!(
        (exactly("manager", 3).await, exactly("remote", 3).await),
        (vec![], vec![(w.site_b, 3)]),
        "a count filter under the reader's view (three)"
    );
}
