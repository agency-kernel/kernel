//! A push from the outbox through the server's own dispatcher (`AppState::dispatcher`), the push gate and the shared
//! simulator, on the real kernel. The gate's rules are tested in `crates/adapter-channels/src/push/tests.rs`.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use adapter_channels::push::simulator::{self, Simulator};
use kernel::SystemClock;
use kernel::connections::ConnectionPut;
use kernel::testkit::TestDb;
use kernel_api::messaging::Environment;
use kernel_api::targets::Targets;
use kernel_api::{
    ActorId, Cause, Clock, DeliveryIntent, RecordId, Records, RequestCtx, TenantId, Uuid, Write,
};
use serde_json::json;
use server::{AppState, DevAuth};

/// The pack with the late tutor's step to the beneficiary sent by push.
fn pushed() -> &'static manifest::Manifest {
    let src = manifest::tutoring_sources();
    let owned: Vec<(String, String)> = (src.files.iter())
        .map(|(p, t)| {
            let t = t.replacen(
                "      - id: tell_beneficiary\n        to: beneficiary_id\n        channel: in_app\n",
                "      - id: tell_beneficiary\n        to: beneficiary_id\n        channel: push\n",
                1,
            );
            (p.to_string(), t)
        })
        .collect();
    let files = owned.iter().map(|(p, t)| (p.as_str(), t.as_str()));
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: files.collect(),
    });
    Box::leak(Box::new(m.unwrap_or_else(|e| panic!("{e}"))))
}

#[tokio::test]
async fn a_push_row_leaves_through_the_servers_dispatcher() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let m = pushed();
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let kernel = db.kernel(clock.clone()).with_manifest(m);
    let kernel = kernel.with_providers(vec![simulator::DECLARATION]).unwrap();
    let s = AppState {
        kernel: Arc::new(kernel),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    };
    // A production agency, its admin, and a person with a phone.
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, false).await;
    db.set_environment(tenant, Environment::Production).await;
    let net = Uuid::new_v4();
    db.add_org(tenant, &[(net, None)]).await;
    let (admin, who) = (ActorId(Uuid::new_v4()), Uuid::new_v4());
    db.bootstrap_member(tenant, admin, net, "coordinator", &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(who), net, "coordinator", &[net])
        .await;
    let token = format!("tok-{who}");
    let me = RequestCtx::user(tenant, ActorId(who));
    s.kernel
        .put_device(&me, Uuid::new_v4(), &token, "android")
        .await
        .unwrap();
    let put = ConnectionPut {
        provider: simulator::ID.into(),
        settings: Default::default(),
        off: None,
    };
    let admin = RequestCtx::user(tenant, admin);
    s.kernel.put_connection(&admin, "push", put).await.unwrap();
    let on = format!(
        "UPDATE tenant_connections SET state = 'on' WHERE tenant_id = '{}'",
        tenant.0
    );
    db.exec(&on).await;
    let intent = DeliveryIntent {
        flow: "occurrence".into(),
        step: "provider_late.tell_beneficiary".into(),
        recipient: who,
        record: RecordId(Uuid::new_v4()),
        occurrence: "late-1".into(),
        params: json!({ "title": "Maths", "starts_at": "2027-03-01T16:00:00+00:00" }),
        targets: Targets::default(),
    };
    let system = RequestCtx::system(tenant, Cause::Timer);
    s.kernel
        .batch(&system, vec![Write::Deliver(Box::new(intent))])
        .await
        .unwrap();
    s.dispatcher().unwrap().drain(tenant).await.unwrap();
    let got: Vec<_> = (Simulator::shared().sent().into_iter())
        .filter(|g| g.token == token)
        .collect();
    assert_eq!(
        got.len(),
        1,
        "PUSH: THE SERVER'S DISPATCHER DID NOT SEND THROUGH THE GATE"
    );
    assert!(
        got[0].text.contains("Maths") && !got[0].text.contains('{'),
        "PUSH: THE PACK'S TEXT WAS NOT FILLED IN"
    );
    let rows = db.deliveries(tenant).await;
    assert_eq!(rows.last().unwrap().state, "sent");
    db.drop_db().await;
}
