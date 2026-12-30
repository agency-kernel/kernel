//! `GET /v1/config/messages` over HTTP on a real database: the console's Messages page. Each agency reads its own
//! texts beside the pack's; who does not see the settings is refused; addresses never show.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const PATH: &str = "/v1/config/messages";
const CANCELLED: &str = "message.occurrence.cancelled";

async fn world() -> Option<(TestDb, Shared)> {
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone()).with_manifest(man)),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    Some((db, s))
}

/// A new agency's coordinator and tutor, as tokens.
async fn agency(db: &TestDb, s: &Shared) -> (String, String) {
    let (t, net) = (TenantId(Uuid::new_v4()), Uuid::new_v4());
    db.add_tenant(t, true).await;
    db.add_org(t, &[(net, None)]).await;
    let [admin, tutor] = [(); 2].map(|_| ActorId(Uuid::new_v4()));
    db.bootstrap_member(t, admin, net, "coordinator", &[net])
        .await;
    db.bootstrap_member(t, tutor, net, "tutor", &[]).await;
    let tok = |a| s.auth.issue(t, a, 3600).unwrap();
    (tok(admin), tok(tutor))
}

async fn call(s: &Shared, method: &str, path: &str, tok: &str, body: Option<J>) -> (u16, J) {
    let req = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {tok}"))
        .header("content-type", "application/json")
        .body(body.map_or(Body::empty(), |b| Body::from(b.to_string())))
        .unwrap();
    let resp = app(s.clone()).oneshot(req).await.unwrap();
    let st = resp.status().as_u16();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
}

fn template<'a>(page: &'a J, key: &str) -> &'a J {
    let all = page["templates"].as_array().unwrap();
    all.iter().find(|t| t["key"] == key).unwrap()
}

#[tokio::test]
async fn each_agency_reads_its_own_texts_beside_the_standard_ones() {
    let Some((db, s)) = world().await else { return };
    let ((a, tutor), (b, _)) = (agency(&db, &s).await, agency(&db, &s).await);
    let own = |default: &str, guardian: &str| json!({ CANCELLED: { "default": { "sms": { "fr": default } }, "for_guardian": { "sms": { "fr": guardian } } } });
    for (tok, texts, start) in [
        (
            &a,
            own("Annulé : {title}", "Votre enfant : {title}"),
            "19:00",
        ),
        (&b, own("Pas de {title}", "Pas de cours"), "20:00"),
    ] {
        let values = json!({ "messaging.sender_name": start, "messaging.off": ["message.occurrence.moved"], "messaging.texts": texts,
                             "messaging.channels": { CANCELLED: { "sms": ["email", "sms"] } }, "messaging.quiet_hours_start": start,
                             "messaging.test_recipients": ["staff@example.test"] });
        let body = json!({ "version": 0, "values": values });
        let (st, j) = call(&s, "PATCH", "/v1/settings", tok, Some(body)).await;
        assert_eq!(st, 200, "{j}");
    }
    for (tok, text, guardian, start) in [
        (&a, "Annulé : {title}", "Votre enfant : {title}", "19:00"),
        (&b, "Pas de {title}", "Pas de cours", "20:00"),
    ] {
        let (st, page) = call(&s, "GET", &format!("{PATH}?locale=fr"), tok, None).await;
        assert_eq!(st, 200, "{page}");
        assert_eq!(page["quiet_hours"]["start"], start);
        assert_eq!(page["sender_name"], start, "each agency its own name");
        assert_eq!(
            (&page["version"], &page["test_recipients"]),
            (&json!(1), &json!(1))
        );
        assert!(!page.to_string().contains('@'), "an address shows: {page}");
        assert_eq!(page["locales"], json!(["en", "fr"]));
        let t = template(&page, CANCELLED);
        assert_eq!(t["label"], "Séance annulée");
        assert_eq!((&t["off"], &t["required"]), (&json!(false), &json!(false)));
        assert_eq!(template(&page, "message.occurrence.moved")["off"], true);
        assert_eq!(t["sent_on"], json!({ "in_app": "in_app", "sms": "email" }));
        let goes_on = json!({ "in_app": ["in_app"], "sms": ["email", "sms"] });
        assert_eq!(t["goes_on"], goes_on, "every channel of the list");
        assert_eq!(
            t["variables"],
            json!({ "title": "text", "starts_at": "time" })
        );
        assert_eq!(
            t["texts"]["sms"]["fr"],
            json!({ "pack": "{title} du {starts_at} est annulée", "tenant": text }),
            "the agency's text beside the standard one"
        );
        assert_eq!(t["texts"]["sms"]["en"]["tenant"], J::Null);
        assert_eq!(t["texts"]["email"]["fr"]["tenant"], J::Null);
        assert_eq!(
            t["variants"]["for_guardian"]["sms"]["fr"]["tenant"],
            guardian
        );
        assert_eq!(t["default_variant"], "default");
    }
    let (st, j) = call(&s, "GET", PATH, &tutor, None).await;
    assert_eq!(st, 403, "a tutor reads the message settings: {j}");
    let (st, j) = call(&s, "GET", &format!("{PATH}?x=1"), &a, None).await;
    assert_eq!((st, &j["code"]), (422, &json!("field.unknown")), "{j}");
    drop(s);
    db.drop_db().await;
}
