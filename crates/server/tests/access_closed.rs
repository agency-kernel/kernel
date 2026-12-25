//! k-access-end over HTTP without the identity provider (the dev token): the kernel refuses a closed person on every
//! call by itself, not only at sign-in, so no route or token path reaches past it.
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
use server::{AppState, DevAuth, app};
use tower::ServiceExt;

#[tokio::test]
async fn the_kernel_refuses_a_closed_person_on_every_call() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let man = manifest::tutoring();
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let site = Uuid::new_v4();
    db.add_org_named(tenant, &[(site, None, "North site")])
        .await;
    let (parent, child) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_guardian(tenant, ActorId(parent), site, &[child])
        .await;
    let (me, kid) = (Uuid::new_v4(), Uuid::new_v4());
    db.exec(&format!(
        "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role) VALUES \
         ('{t}', '{}', '{child}', '{site}', 'learner');
         INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, status) VALUES \
         ('{t}', '{kid}', '{site}', 'Lea', 'Martin', 'learner', '{child}', 'active'), \
         ('{t}', '{me}', '{site}', 'Ana', 'Martin', 'guardian', '{parent}', 'suspended');",
        Uuid::now_v7(),
        t = tenant.0
    ))
    .await;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone()).with_manifest(man)),
        channels: Arc::new(CaptureChannels::new()),
        clock: clock.clone(),
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock: Arc::new(testkit::ControlledClock::new(clock)),
    });
    let tok = s.auth.issue(tenant, ActorId(parent), 3600).unwrap();
    let get = |path: String| {
        let (s, tok) = (s.clone(), tok.clone());
        async move {
            let req = Request::builder()
                .uri(path)
                .header("authorization", format!("Bearer {tok}"))
                .body(Body::empty())
                .unwrap();
            let resp = app(s).oneshot(req).await.unwrap();
            let st = resp.status();
            let b = resp.into_body().collect().await.unwrap().to_bytes();
            (
                st,
                serde_json::from_slice::<J>(&b).unwrap_or(J::Null)["code"].clone(),
            )
        }
    };
    let closed = (StatusCode::FORBIDDEN, J::from("identity.access_closed"));
    assert_eq!(
        get(format!("/v1/records/individual/{kid}")).await,
        closed,
        "a suspended guardian reads no child, whatever the token path"
    );
    assert_eq!(get("/v1/records/individual".into()).await, closed);
    db.exec(&format!(
        "UPDATE individuals SET status = 'active' WHERE tenant_id = '{}' AND id = '{me}'",
        tenant.0
    ))
    .await;
    assert_eq!(
        get(format!("/v1/records/individual/{kid}")).await.0,
        StatusCode::OK,
        "reactivated, the guardian reads their child again"
    );
}

/// k-access-end, narrow (B): a closed record takes away the roles of its own kind only. A tutor who is also a parent,
/// once their tutor record is suspended, keeps the parent role (their child) and loses the tutor one (their own
/// availability); with their guardian record closed too, no role is left.
#[tokio::test]
async fn a_closed_record_takes_its_own_kinds_roles_only() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let man = manifest::tutoring();
    let tenant = TenantId(Uuid::new_v4());
    let t = tenant.0;
    db.add_tenant(tenant, true).await;
    let site = Uuid::new_v4();
    db.add_org_named(tenant, &[(site, None, "North site")])
        .await;
    let (me, child) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_guardian(tenant, ActorId(me), site, &[child]).await;
    let (kid, as_tutor, as_guardian) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.exec(&format!(
        "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role) VALUES \
         ('{t}', '{}', '{child}', '{site}', 'learner'), ('{t}', '{}', '{me}', '{site}', 'tutor');
         INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, status) VALUES \
         ('{t}', '{kid}', '{site}', 'Lea', 'Martin', 'learner', '{child}', 'active'), \
         ('{t}', '{as_tutor}', '{site}', 'Ana', 'Martin', 'tutor', '{me}', 'active'), \
         ('{t}', '{as_guardian}', '{site}', 'Ana', 'Martin', 'guardian', '{me}', 'active');
         INSERT INTO availabilities (tenant_id, id, site_id, party_id, kind, start_minute, end_minute, valid_from, \
         status) VALUES ('{t}', '{}', '{site}', '{me}', 'available', 600, 720, '2026-01-01', 'active');",
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
    ))
    .await;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone()).with_manifest(man)),
        channels: Arc::new(CaptureChannels::new()),
        clock: clock.clone(),
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock: Arc::new(testkit::ControlledClock::new(clock)),
    });
    let tok = s.auth.issue(tenant, ActorId(me), 3600).unwrap();
    let get = |path: String| {
        let (s, tok) = (s.clone(), tok.clone());
        async move {
            let req = Request::builder()
                .uri(path)
                .header("authorization", format!("Bearer {tok}"))
                .body(Body::empty())
                .unwrap();
            let resp = app(s).oneshot(req).await.unwrap();
            let st = resp.status();
            let b = resp.into_body().collect().await.unwrap().to_bytes();
            (st, serde_json::from_slice::<J>(&b).unwrap_or(J::Null))
        }
    };
    let own_availability = || async {
        let (st, j) = get("/v1/records/availability".into()).await;
        (st == StatusCode::OK).then(|| j["items"].as_array().map_or(0, |a| a.len()))
    };
    let set = |id: Uuid, status: &'static str| {
        let db = &db;
        async move {
            db.exec(&format!(
                "UPDATE individuals SET status = '{status}' WHERE tenant_id = '{t}' AND id = '{id}'"
            ))
            .await
        }
    };
    assert_eq!(
        own_availability().await,
        Some(1),
        "a tutor reads their own availability"
    );
    set(as_tutor, "suspended").await;
    assert_eq!(
        get(format!("/v1/records/individual/{kid}")).await.0,
        StatusCode::OK,
        "a suspended tutor who is a parent keeps the parent role"
    );
    assert_ne!(
        own_availability().await,
        Some(1),
        "a suspended tutor who is a parent loses the tutor role"
    );
    set(as_guardian, "archived").await;
    assert_eq!(
        get(format!("/v1/records/individual/{kid}")).await.1["code"],
        "identity.access_closed",
        "with every kind of theirs closed, no role is left"
    );
}
