//! Outside lookups (ADR 035 decision 9: `crates/server/src/lookup.rs`) over HTTP on a real database, on the simulator:
//! off until the agency turns them on, every member of the agency asks and nobody else, limits per person and agency,
//! and an answer for every text, so a form is never blocked. `lookup_stuck.rs` covers a service that never answers.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Cause, Clock, PortError, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// `tutor`, `parent` and `child` are at the site, `manager` and the coordinator who changes settings on the network;
/// `other` manages another agency. `stranger` is signed in to the agency with no place in it.
const PEOPLE: [&str; 8] = [
    "admin", "manager", "coord", "tutor", "parent", "child", "other", "stranger",
];
struct W {
    s: Shared,
    tenant: TenantId,
    db: TestDb,
    tok: BTreeMap<&'static str, String>,
}

async fn world() -> Option<W> {
    world_on(manifest::tutoring()).await
}

/// The tutoring pack with its lookup policies changed.
fn with_policies(changes: &[(&str, &str)]) -> &'static manifest::Manifest {
    let mut files: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    let path = "packs/tutoring/access/policies.cedar";
    let f = files.iter_mut().find(|(p, _)| p == path).expect(path);
    for (from, to) in changes {
        assert_eq!(f.1.matches(from).count(), 1, "{from}");
        f.1 = f.1.replacen(from, to, 1);
    }
    let files = files.iter().map(|(p, t)| (p.as_str(), t.as_str()));
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: files.collect(),
    })
    .expect("pack with other lookup policies");
    Box::leak(Box::new(m))
}

async fn world_on(man: &'static manifest::Manifest) -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[(net, None, "Network"), (site, Some(net), "North site")],
    )
    .await;
    let id: BTreeMap<&'static str, Uuid> = PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    for (who, unit, role, scope) in [
        ("manager", net, "manager", vec![]),
        ("admin", net, "manager", vec![net]),
        ("admin", net, "coordinator", vec![net]),
        ("coord", site, "coordinator", vec![site]),
        ("tutor", site, "tutor", vec![]),
        ("parent", site, "parent", vec![]),
        ("child", site, "learner", vec![]),
    ] {
        db.bootstrap_member(tenant, ActorId(id[who]), unit, role, &scope)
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
    let s = Arc::new(AppState {
        kernel: Arc::new(
            db.kernel_on(clock.clone(), man)
                .with_platform_setting("edge.limits_refresh_seconds", json!(0))
                .unwrap(),
        ),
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
    Some(W { s, tenant, db, tok })
}

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]));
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

    /// Asks for suggestions as `who`: status and answer.
    async fn ask(&self, who: &str, kind: &str, text: &str) -> (StatusCode, J) {
        let body = json!({ "text": text });
        self.call("POST", &format!("/v1/lookups/{kind}"), who, Some(body))
            .await
    }

    /// Changes agency settings as `who`, an admin of the agency (`admin.roles`).
    async fn set(&self, who: &str, values: J) {
        let (_, cur) = self.call("GET", "/v1/settings", who, None).await;
        let body = json!({ "version": cur["version"], "values": values });
        let (st, j) = self.call("PATCH", "/v1/settings", who, Some(body)).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
}

fn labels(j: &J) -> Vec<&str> {
    let items = j["items"].as_array().expect("items");
    items.iter().map(|i| i["label"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn an_address_is_suggested_once_the_agency_turns_it_on() {
    server::lookup::configure(server::lookup::Service::Simulator);
    let Some(w) = world().await else { return };
    let (st, j) = w.ask("coord", "address", "quay street").await;
    assert_eq!(
        (st, &j),
        (StatusCode::OK, &json!({ "state": "off", "items": [] })),
        "off by default"
    );

    w.set(
        "admin",
        json!({ "lookup.address_enabled": true, "lookup.results_max": 1 }),
    )
    .await;
    for who in ["admin", "manager", "coord", "tutor", "parent", "child"] {
        let (st, j) = w.ask(who, "address", "  quay street ").await;
        assert_eq!(
            (st, &j["state"]),
            (StatusCode::OK, &json!("ok")),
            "{who}: {j}"
        );
        assert_eq!(labels(&j), ["1 Quay Street, 00100 Rivertown"], "{who}");
        let parts = [
            &j["items"][0]["street"],
            &j["items"][0]["postcode"],
            &j["items"][0]["town"],
        ];
        assert_eq!(parts, ["1 Quay Street", "00100", "Rivertown"], "{who}");
    }
    let (_, j) = w.ask("coord", "town", "00200").await;
    assert_eq!(labels(&j), ["00200 Hillford"]);
    let (_, j) = w.ask("other", "address", "quay street").await;
    assert_eq!(j["state"], "off", "another agency did not turn it on");

    for (text, state) in [
        ("qu", "short"),
        ("", "short"),
        (&*"q".repeat(121), "long"),
        ("nowhere at all", "ok"),
    ] {
        let (st, j) = w.ask("coord", "address", text).await;
        assert_eq!(
            (st, &j),
            (StatusCode::OK, &json!({ "state": state, "items": [] })),
            "{text:?}"
        );
    }
}

#[tokio::test]
async fn a_lookup_is_for_a_signed_in_person_with_a_known_question() {
    server::lookup::configure(server::lookup::Service::Simulator);
    let Some(w) = world().await else { return };
    w.set("admin", json!({ "lookup.address_enabled": true }))
        .await;
    let anonymous = Request::builder()
        .method("POST")
        .uri("/v1/lookups/address")
        .header("content-type", "application/json")
        .body(Body::from(json!({ "text": "quay street" }).to_string()))
        .unwrap();
    let res = app(w.s.clone()).oneshot(anonymous).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let (st, _) = w.ask("coord", "phone", "quay street").await;
    assert_eq!(st, StatusCode::NOT_FOUND, "an unknown lookup");
    // A host is nobody's input: the body takes a text and nothing else, and the refusal does not quote it.
    for body in [
        json!({ "text": "quay", "host": "127.0.0.1" }),
        json!({ "text": ["quay"] }),
        json!({}),
    ] {
        let (st, j) = w
            .call("POST", "/v1/lookups/address", "coord", Some(body.clone()))
            .await;
        assert_eq!(
            (st.as_u16(), &j["code"]),
            (422, &json!("field.wrong_type")),
            "{body}"
        );
        assert!(
            !j.to_string().contains("quay"),
            "the refusal quotes the text: {j}"
        );
    }
}

/// Who may ask is the policies' answer, on every question and before anything else of it is read.
#[tokio::test]
async fn only_the_agencys_people_ask() {
    server::lookup::configure(server::lookup::Service::Simulator);
    let Some(w) = world().await else { return };
    let on = json!({ "lookup.address_enabled": true });
    w.set("admin", on.clone()).await;
    let refused = async |w: &W, who: &str, why: &str| {
        let (st, j) = w.ask(who, "address", "quay street").await;
        assert_eq!(
            (st, &j["code"]),
            (StatusCode::FORBIDDEN, &json!("access.forbidden")),
            "{why}: {j}"
        );
        assert_eq!(j["items"], J::Null, "{why}: {j}");
    };
    refused(&w, "stranger", "signed in, no member of the agency").await;
    assert_eq!(
        w.ask("stranger", "phone", "quay street").await.0,
        StatusCode::FORBIDDEN,
        "a stranger learns which lookups there are"
    );

    // A pack that gives it to coordinators only: the route asks the policies.
    const ALL: &str = "permit (principal, action == Action::\"view\", resource is Lookup)";
    let some = ALL.replace("(principal,", "(principal in Role::\"coordinator\",");
    let Some(w) = world_on(with_policies(&[(ALL, &some)])).await else {
        return;
    };
    w.set("admin", on).await;
    refused(&w, "tutor", "a role without the permit").await;
    assert_eq!(
        w.ask("coord", "address", "quay street").await.1["state"],
        "ok"
    );

    // No work of the system asks, even where no policy forbids it.
    const NONE: &str = "forbid (principal, action, resource is Lookup)";
    let man = with_policies(&[(
        NONE,
        "forbid (principal, action == Action::\"edit\", resource is Lookup)",
    )]);
    let k = w.db.kernel_on(Arc::new(SystemClock), man);
    for cause in [Cause::Flow, Cause::Timer, Cause::Webhook] {
        let r = k.check_lookup(&RequestCtx::system(w.tenant, cause)).await;
        assert!(
            matches!(r, Err(PortError::Forbidden)),
            "{cause:?} asks: {r:?}"
        );
    }
}

#[tokio::test]
async fn questions_are_limited_per_person_and_per_agency() {
    server::lookup::configure(server::lookup::Service::Simulator);
    let Some(w) = world().await else { return };
    w.set("admin", json!({ "lookup.address_enabled": true, "edge.lookup_burst": 2, "edge.lookup_per_minute": 1, "edge.tenant_lookup_per_minute": 3 })).await;
    let ask = async |who: &str| {
        let (st, j) = w.ask(who, "address", "quay street").await;
        (
            st.as_u16(),
            j["params"]["class"].clone(),
            j["params"]["scope"].clone(),
        )
    };
    assert_eq!(ask("coord").await.0, 200);
    assert_eq!(ask("coord").await.0, 200);
    assert_eq!(
        ask("coord").await,
        (429, json!("lookup"), json!("actor")),
        "a third question at once"
    );
    assert_eq!(ask("tutor").await.0, 200, "another person");
    assert_eq!(
        ask("parent").await,
        (429, json!("lookup"), json!("tenant")),
        "the agency's own limit"
    );
    let (st, _) = w.call("GET", "/v1/records/ref_item", "coord", None).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "other requests are not counted with lookups"
    );
}
