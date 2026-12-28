//! An agency connects a calendar provider and says what an entry shows (ADR 049, part 1), over HTTP on the real kernel
//! with the simulated calendar. The gate itself: `crates/adapter-calendar/tests/gate.rs`.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_calendar::Gate;
use adapter_calendar::simulator::{self, KEY, Simulator};
use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use base64::Engine;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::secrets::Keyring;
use kernel::testkit::TestDb;
use kernel_api::calendar::{Calendar, CalendarEntry};
use kernel_api::{ActorId, Clock, DateTime, PortError, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, app};
use tower::ServiceExt;

#[tokio::test]
async fn an_agency_connects_calendars_and_confirms_what_they_show() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let sealed = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
    let calendars = Simulator::default();
    let kernel = db
        .kernel(clock.clone())
        .with_manifest(man)
        .with_providers(vec![simulator::DECLARATION])
        .and_then(|k| k.with_testers(vec![Arc::new(calendars.clone())]))
        .unwrap()
        .with_secrets(Keyring::parse(&format!("k1:{sealed}")).unwrap());
    let kernel = Arc::new(kernel);
    let gate = Gate::new(kernel.clone(), vec![Box::new(calendars.clone())]);
    let s = Arc::new(AppState {
        kernel: kernel.clone(),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let (tenant, admin, net) = (
        TenantId(Uuid::new_v4()),
        ActorId(Uuid::new_v4()),
        Uuid::new_v4(),
    );
    db.add_tenant(tenant, true).await;
    db.add_org_named(tenant, &[(net, None, "Network")]).await;
    db.bootstrap_member(tenant, admin, net, "coordinator", &[net])
        .await;
    let token = s.auth.issue(tenant, admin, 3600).unwrap();
    let call = async |method: &str, path: &str, body: J| {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app(s.clone()).oneshot(req).await.unwrap();
        let st = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice::<J>(&bytes).unwrap_or(J::Null))
    };
    let ctx = RequestCtx::user(tenant, admin);
    let person = ActorId(Uuid::new_v4());
    let entry = CalendarEntry {
        key: Uuid::new_v4(),
        starts_at: DateTime::from_timestamp(1_800_000_000, 0).unwrap(),
        ends_at: DateTime::from_timestamp(1_800_003_600, 0).unwrap(),
        kind: "Tutorial".into(),
        title: Some("Maths with Ana".into()),
        place: Some("North school".into()),
        link: None,
        reminder: None,
    };
    let none = Err(PortError::refused("calendar_sync.not_connected"));
    assert_eq!(gate.put(&ctx, person, &entry).await, none);

    let path = "/v1/settings/connections/calendar";
    let (st, j) = call(
        "PUT",
        path,
        json!({ "provider": simulator::ID, "settings": {} }),
    )
    .await;
    assert_eq!(st, 200, "{j}");
    let key = json!({ "value": "key-a" });
    let (st, j) = call("PUT", &format!("/v1/settings/secrets/{}", KEY.0), key).await;
    assert!((200..300).contains(&st), "{st} {j}");
    assert_eq!(
        gate.put(&ctx, person, &entry).await,
        none,
        "WRITTEN BEFORE THE TEST"
    );
    let (st, j) = call("POST", &format!("{path}/test"), json!({})).await;
    assert_eq!(st, 200, "{j}");
    gate.put(&ctx, person, &entry)
        .await
        .expect("a proven connection");
    assert_eq!(
        calendars.events("key-a", person)[&entry.key].summary,
        "Tutorial"
    );

    let shows = json!({ "calendar_sync.shows": ["title"] });
    let patch = async |confirmed: J| {
        let version = kernel.settings(&ctx).await.unwrap().version;
        let body = json!({ "version": version, "values": shows, "confirmed": confirmed });
        call("PATCH", "/v1/settings", body).await
    };
    let (_, j) = patch(json!({})).await;
    assert_eq!(
        j["errors"][0]["code"], "settings.confirm_needed",
        "TITLES LEAVE AND NOBODY SAID YES: {j}"
    );
    let (st, j) = patch(shows.clone()).await;
    assert_eq!(st, 200, "{j}");
    gate.put(&ctx, person, &entry).await.unwrap();
    let e = &calendars.events("key-a", person)[&entry.key];
    assert_eq!(
        (e.summary.as_str(), &e.place),
        ("Tutorial: Maths with Ana", &None)
    );
}
