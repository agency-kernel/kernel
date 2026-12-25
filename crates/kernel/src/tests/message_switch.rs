//! Messages an agency switched off (`messaging.off`) on a real database: its own only, queued ones included, and
//! never one the pack always sends.
use kernel_api::{ActorId, PortError, RequestCtx};
use serde_json::{Value as J, json};

use super::notify_recipients::{Agency, W, kernel, telling, world};

const T: &str = "message.report.write_now";
const TO: &str = "[{ field: provider_id }]";

async fn set(w: &W, a: &Agency, v: J) -> Result<(), PortError> {
    let ctx = RequestCtx::user(a.id, a.admin);
    w.k.set_tenant_setting(&ctx, "messaging.off", v).await
}

async fn new_session(w: &W, a: &Agency) {
    let s = w.session(a).await;
    w.db.bootstrap_member(a.id, ActorId(s.provider), a.here, "tutor", &[])
        .await;
}

fn code(r: Result<(), PortError>) -> Option<String> {
    r.err().map(|e| e.reason().code)
}

#[tokio::test]
async fn an_agency_switches_a_message_off_for_itself() {
    let Some(w) = world(TO).await else { return };
    let (off, other) = (w.agency().await, w.agency().await);
    for a in [&off, &other] {
        new_session(&w, a).await;
        w.told(a).await;
    }
    // Queued before the switch: judged when it is sent.
    set(&w, &off, json!([T])).await.unwrap();
    assert!(w.captured(&off).await.is_empty(), "sent although off");
    assert_eq!(w.captured(&other).await.len(), 1, "another agency's switch");
    let rows = w.db.deliveries(off.id).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, "refused", "left queued");
    // A choice, not a failure: staff do not read it among the messages that failed.
    let ctx = RequestCtx::user(off.id, off.admin);
    let page = w.k.failed_messages(&ctx).await.unwrap();
    assert!(page.items.is_empty(), "listed as failed: {page:?}");

    set(&w, &off, json!([])).await.unwrap();
    new_session(&w, &off).await;
    w.told(&off).await;
    assert_eq!(w.captured(&off).await.len(), 1, "only the new one");
    let r = set(&w, &off, json!(["message.nope"])).await;
    assert_eq!(
        code(r).as_deref(),
        Some("messaging.template_unknown"),
        "a message nobody declared"
    );
    let r = set(&w, &off, json!([T, T])).await;
    assert_eq!(code(r).as_deref(), Some("config.bad_value"));
    w.db.drop_db().await;
}

#[tokio::test]
async fn a_required_message_is_always_sent() {
    let Some(mut w) = world(TO).await else { return };
    let a = w.agency().await;
    set(&w, &a, json!([T])).await.unwrap();
    let mut m = telling(TO).clone();
    let t = m.messaging.templates.iter_mut().find(|t| t.key == T);
    t.unwrap().required = true;
    w.k = kernel(&w.db, Box::leak(Box::new(m)));
    new_session(&w, &a).await;
    w.told(&a).await;
    assert_eq!(
        w.captured(&a).await.len(),
        1,
        "a required message kept back"
    );
    assert_eq!(
        code(set(&w, &a, json!([T])).await).as_deref(),
        Some("messaging.always_sent"),
        "a required message switched off"
    );
    w.db.drop_db().await;
}

/// The pack's own sign-up code: nobody could ask to join an agency that switched it off.
#[tokio::test]
async fn the_sign_up_code_is_always_sent() {
    let Some(w) = world(TO).await else { return };
    let a = w.agency().await;
    assert_eq!(
        code(set(&w, &a, json!(["message.identity.code"])).await).as_deref(),
        Some("messaging.always_sent"),
        "the sign-up code switched off"
    );
    w.db.drop_db().await;
}
