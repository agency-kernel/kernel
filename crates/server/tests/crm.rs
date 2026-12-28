//! People sent to an outside CRM (ADR 041, c-crm-sync part a), on the real kernel with the simulated CRM. Only the
//! fields the agency chose leave, under its names; a sensitive one needs a confirmation the server checks; nothing
//! leaves while the sync is off or the connection is not proven; two agencies do not mix.
#![cfg(feature = "testkit")]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use adapter_crm::simulator::{self, KEY, Simulator};
use adapter_crm::{Account, Failure, Gate, Reply, Service};
use axum::body::Body;
use axum::http::Request;
use base64::Engine;
use http_body_util::BodyExt;
use kernel::connections::{ConnectionPut, ProviderDecl};
use kernel::secrets::{Keyring, SecretValue};
use kernel::testkit::TestDb;
use kernel::{Kernel, SystemClock};
use kernel_api::crm::{Crm, CrmPerson};
use kernel_api::{ActorId, Clock, PortError, PortResult, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, app};
use tower::ServiceExt;

const SENSITIVE: &str = "crm.sensitive_fields";

struct W {
    db: TestDb,
    s: Arc<AppState>,
    crm: Simulator,
    gate: Gate<Arc<Kernel>>,
}

struct Agency {
    admin: RequestCtx,
    token: String,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let key = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
    let kernel = Arc::new(
        db.kernel(clock.clone())
            .with_manifest(man)
            .with_providers(vec![simulator::DECLARATION])
            .unwrap()
            .with_secrets(Keyring::parse(&format!("k1:{key}")).unwrap()),
    );
    let crm = Simulator::default();
    let gate = Gate::new(kernel.clone(), vec![Box::new(crm.clone())]);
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
    Some(W { db, s, crm, gate })
}

fn code<T: std::fmt::Debug>(r: Result<T, PortError>) -> String {
    match r {
        Err(PortError::Refused(r) | PortError::Invalid(r) | PortError::Unavailable(r)) => r.code,
        r => format!("{r:?}"),
    }
}

/// A person as the kernel gives one: every field, whatever the agency chose.
fn person(first: &str) -> CrmPerson {
    let some = |v: &str| Some(v.to_string());
    CrmPerson {
        key: Uuid::new_v4(),
        fields: BTreeMap::from([
            ("first_name".into(), some(first)),
            ("last_name".into(), some("Martin")),
            ("email".into(), some("someone@example.test")),
            ("phone".into(), None),
            ("birth_date".into(), some("2015-02-03")),
            ("profile_flags".into(), some("special_needs")),
            ("notes".into(), some("private")),
        ]),
        noted: BTreeSet::new(),
    }
}

fn held(fields: &[(&str, &str)]) -> BTreeMap<String, String> {
    let own = |(k, v): &(&str, &str)| (k.to_string(), v.to_string());
    fields.iter().map(own).collect()
}

impl W {
    /// As the nightly round does: the names are noted, then sent.
    async fn put(&self, ctx: &RequestCtx, p: &CrmPerson) -> PortResult<BTreeSet<String>> {
        let mut p = p.clone();
        if let Ok(plan) = self.gate.plan(ctx).await {
            p.noted.extend(plan.names);
        }
        self.gate.put(ctx, &p).await
    }

    async fn call(&self, a: &Agency, method: &str, path: &str, body: J) -> (u16, J) {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", a.token))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn agency(&self) -> Agency {
        let tenant = TenantId(Uuid::new_v4());
        self.db.add_tenant(tenant, true).await;
        let net = Uuid::new_v4();
        self.db
            .add_org_named(tenant, &[(net, None, "Network")])
            .await;
        let who = ActorId(Uuid::new_v4());
        self.db
            .bootstrap_member(tenant, who, net, "coordinator", &[net])
            .await;
        Agency {
            admin: RequestCtx::user(tenant, who),
            token: self.s.auth.issue(tenant, who, 3600).unwrap(),
        }
    }

    /// A change of the settings, on their current version.
    async fn patch(&self, a: &Agency, values: J, confirmed: J) -> (u16, J) {
        let version = self.s.kernel.settings(&a.admin).await.unwrap().version;
        let body = json!({ "version": version, "values": values, "confirmed": confirmed });
        self.call(a, "PATCH", "/v1/settings", body).await
    }

    async fn set(&self, a: &Agency, values: J) {
        let (st, d) = self.patch(a, values, json!({})).await;
        assert_eq!(st, 200, "{d}");
    }

    async fn value(&self, a: &Agency, key: &str) -> J {
        let d = self.s.kernel.settings(&a.admin).await.unwrap();
        let item = d.items.into_iter().find(|i| i.key == key);
        item.unwrap_or_else(|| panic!("no {key}")).value
    }

    async fn state(&self, a: &Agency, state: &str) {
        let t = a.admin.tenant.0;
        self.db
            .exec(&format!(
                "UPDATE tenant_connections SET state = '{state}' WHERE tenant_id = '{t}'"
            ))
            .await;
    }

    async fn count(&self, sql: &str) -> i64 {
        self.db.scalar(sql).await
    }

    async fn connect(&self, a: &Agency, key: &str) {
        let put = ConnectionPut {
            provider: simulator::ID.into(),
            settings: Default::default(),
            off: None,
        };
        let k = &self.s.kernel;
        k.put_connection(&a.admin, "crm", put).await.unwrap();
        k.set_secret(&a.admin, KEY.0, SecretValue::new(key))
            .await
            .unwrap();
    }

    /// An agency whose sync works, with settings of its own.
    async fn ready(&self, key: &str, mut values: J) -> Agency {
        let a = self.agency().await;
        values["crm.sync"] = true.into();
        self.set(&a, values).await;
        self.connect(&a, key).await;
        self.state(&a, "on").await;
        a
    }
}

#[tokio::test]
async fn nobody_leaves_until_switched_on_connected_and_proven() {
    let Some(w) = world().await else { return };
    let a = w.agency().await;
    let p = person("Ana");
    let put = async || code(w.put(&a.admin, &p).await);
    w.connect(&a, "key-a").await;
    w.state(&a, "on").await;
    assert_eq!(
        put().await,
        "crm.switched_off",
        "A PERSON LEFT WITH THE SYNC OFF"
    );
    w.set(&a, json!({ "crm.sync": true })).await;
    w.state(&a, "testing").await;
    assert_eq!(
        put().await,
        "crm.not_connected",
        "A PERSON LEFT ON AN UNPROVEN CONNECTION"
    );
    w.state(&a, "off").await;
    assert_eq!(put().await, "crm.not_connected");
    let b = w.agency().await;
    w.set(&b, json!({ "crm.sync": true })).await;
    assert_eq!(code(w.put(&b.admin, &p).await), "crm.not_connected");
    // On, but with no key stored.
    let put_b = ConnectionPut {
        provider: simulator::ID.into(),
        settings: Default::default(),
        off: None,
    };
    let k = &w.s.kernel;
    k.put_connection(&b.admin, "crm", put_b).await.unwrap();
    w.state(&b, "on").await;
    assert_eq!(code(w.put(&b.admin, &p).await), "crm.not_connected");
    assert!(w.crm.people("").is_empty());
    assert!(w.crm.people("key-a").is_empty());
    w.state(&a, "on").await;
    // Names alone, unless the agency chose more.
    w.put(&a.admin, &p).await.unwrap();
    assert_eq!(
        w.crm.people("key-a")[&p.key],
        held(&[("first_name", "Ana"), ("last_name", "Martin")])
    );
    // Switched off, a removal still goes out; one sent twice is no failure.
    w.set(&a, json!({ "crm.sync": false })).await;
    w.gate.remove(&a.admin, p.key).await.unwrap();
    w.gate.remove(&a.admin, p.key).await.unwrap();
    assert!(w.crm.people("key-a").is_empty(), "A REMOVAL WAS NOT SENT");
    w.state(&a, "testing").await;
    assert_eq!(
        code(w.gate.remove(&a.admin, p.key).await),
        "crm.not_connected"
    );
}

#[tokio::test]
async fn two_agencies_send_their_own_fields_to_their_own_crm() {
    let Some(w) = world().await else { return };
    let a = w
        .ready(
            "key-a",
            json!({ "crm.fields": ["first_name", "email"], "crm.names": ["first_name=prenom"] }),
        )
        .await;
    let b = w
        .ready("key-b", json!({ "crm.fields": ["last_name", "phone"] }))
        .await;
    let (p, q) = (person("Ana"), person("Bo"));
    let sent = w.put(&a.admin, &p).await.unwrap();
    w.put(&b.admin, &q).await.unwrap();
    assert!(
        !w.crm.people("key-a").contains_key(&q.key),
        "ONE AGENCY'S PERSON WENT TO ANOTHER'S CRM"
    );
    let of_a = held(&[("prenom", "Ana"), ("email", "someone@example.test")]);
    let got = &w.crm.people("key-a")[&p.key];
    assert!(got == &of_a, "A FIELD NOBODY CHOSE LEFT: {got:?}");
    assert_eq!(sent, BTreeSet::from(["prenom".into(), "email".into()]));
    assert_eq!(w.crm.people("key-a").len(), 1);
    assert_eq!(
        w.crm.people("key-b"),
        BTreeMap::from([(q.key, held(&[("last_name", "Martin")]))])
    );
    // One agency's removal does not reach the other's CRM.
    w.gate.remove(&b.admin, p.key).await.unwrap();
    assert_eq!(w.crm.people("key-a")[&p.key], of_a);
}

#[tokio::test]
async fn a_field_no_longer_sent_is_emptied() {
    let Some(w) = world().await else { return };
    let a = w
        .ready("key-a", json!({ "crm.fields": ["first_name", "email"] }))
        .await;
    let mut p = person("Ana");
    p.noted = w.put(&a.admin, &p).await.unwrap();
    w.set(
        &a,
        json!({ "crm.fields": ["first_name"], "crm.names": ["first_name=prenom"] }),
    )
    .await;
    w.put(&a.admin, &p).await.unwrap();
    assert_eq!(
        w.crm.people("key-a")[&p.key],
        held(&[("prenom", "Ana")]),
        "A FIELD NO LONGER SENT STAYED IN THE CRM"
    );
    // One name for two fields: one would overwrite the other.
    w.set(
        &a,
        json!({ "crm.fields": ["first_name", "email"], "crm.names": ["first_name=email"] }),
    )
    .await;
    assert_eq!(
        code(w.put(&a.admin, &p).await),
        "crm.same_name",
        "TWO FIELDS WENT UNDER ONE NAME"
    );
    let case = json!({ "crm.names": ["first_name=Email"] });
    w.set(&a, case).await;
    assert_eq!(code(w.put(&a.admin, &p).await), "crm.same_name");
}

#[tokio::test]
async fn the_last_field_unticked_is_emptied_too() {
    let Some(w) = world().await else { return };
    let a = w.ready("key-a", json!({ "crm.fields": [] })).await;
    let mut p = person("Ana");
    assert_eq!(code(w.put(&a.admin, &p).await), "crm.nothing_chosen");
    let born = json!({ SENSITIVE: ["birth_date"] });
    assert_eq!(w.patch(&a, born.clone(), born).await.0, 200);
    p.noted = w.put(&a.admin, &p).await.unwrap();
    assert_eq!(
        w.crm.people("key-a")[&p.key],
        held(&[("birth_date", "2015-02-03")])
    );
    w.set(&a, json!({ SENSITIVE: [] })).await;
    let sent = w.put(&a.admin, &p).await;
    assert!(
        w.crm.people("key-a")[&p.key].is_empty(),
        "THE LAST FIELD UNTICKED STAYED IN THE CRM"
    );
    assert_eq!(sent, Ok(BTreeSet::new()));
}

#[tokio::test]
async fn a_sensitive_field_is_confirmed_by_name_and_the_trail_says_who() {
    let Some(w) = world().await else { return };
    let a = w.ready("key-a", json!({})).await;
    let both = json!({ SENSITIVE: ["birth_date", "profile_flags"] });
    for confirmed in [
        json!({}),
        J::Null,
        json!({ SENSITIVE: ["birth_date"] }),
        json!({ "crm.fields": ["birth_date", "profile_flags"] }),
    ] {
        let (st, d) = w.patch(&a, both.clone(), confirmed).await;
        assert_eq!(
            (st, d["code"].as_str()),
            (422, Some("settings.confirm_needed")),
            "A SENSITIVE FIELD WAS SET WITHOUT A CONFIRMATION: {d}"
        );
    }
    assert_eq!(w.value(&a, SENSITIVE).await, json!([]));
    // Not a way around: offered as an ordinary field it is no choice at all.
    let (st, _) = w
        .patch(&a, json!({ "crm.fields": ["birth_date"] }), json!({}))
        .await;
    assert_eq!(st, 422, "A SENSITIVE FIELD PASSED AS AN ORDINARY ONE");
    let (st, d) = w.patch(&a, both.clone(), both.clone()).await;
    assert_eq!(st, 200, "{d}");
    let (t, who) = (a.admin.tenant.0, a.admin.actor.0);
    let trail = format!(
        "SELECT count(*) FROM trail WHERE tenant_id = '{t}' AND actor_id = '{who}' AND inputs->>'key' = '{SENSITIVE}' AND inputs->'confirmed' = '[\"birth_date\", \"profile_flags\"]'"
    );
    assert_eq!(
        w.count(&trail).await,
        1,
        "THE TRAIL DOES NOT SAY WHO CONFIRMED WHAT"
    );
    let p = person("Ana");
    w.put(&a.admin, &p).await.unwrap();
    assert_eq!(w.crm.people("key-a")[&p.key]["birth_date"], "2015-02-03");
    // Fewer needs nothing; back again is confirmed again.
    w.set(&a, json!({ SENSITIVE: ["birth_date"] })).await;
    let (st, _) = w.patch(&a, both, json!({})).await;
    assert_eq!(st, 422);
    // Only the settings document's readers learn that the key asks for it.
    let (_, d) = w.call(&a, "GET", "/v1/settings/explain", J::Null).await;
    let asks = d["items"].as_array().unwrap().iter();
    let asks = asks.filter(|i| i["confirm"] == true);
    let mut asks: Vec<&str> = asks.map(|i| i["key"].as_str().unwrap()).collect();
    asks.sort_unstable();
    assert_eq!(asks, ["calendar_sync.shows", SENSITIVE]);
    let pairs = d["items"].as_array().unwrap().iter();
    let pairs: Vec<&J> = pairs.filter(|i| i["pairs"] == true).collect();
    assert!(pairs.iter().any(|i| i["key"] == "crm.names"), "{pairs:?}");
}

#[tokio::test]
async fn no_other_way_adds_a_sensitive_field() {
    let Some(w) = world().await else { return };
    let a = w.agency().await;
    let k = &w.s.kernel;
    let needed = "settings.confirm_needed";
    let value = json!(["birth_date"]);
    let changes = json!({ SENSITIVE: value });
    let r = k
        .set_tenant_setting(&a.admin, SENSITIVE, value.clone())
        .await;
    assert_eq!(
        code(r),
        needed,
        "THE PER-KEY SETTER ADDED A SENSITIVE FIELD"
    );
    let draft = json!({ "base_version": 0, "changes": changes });
    let (_, d) = w.call(&a, "PUT", "/v1/settings/draft", draft).await;
    assert_eq!(d["code"], needed, "A DRAFT TOOK A SENSITIVE FIELD");
    // One put there by hand is not published.
    let t = a.admin.tenant.0;
    let id = Uuid::new_v4();
    w.db.exec(&format!(
        "INSERT INTO config_drafts (tenant_id, id, base_version, changes) VALUES ('{t}', '{id}', 0, '{changes}')"
    ))
    .await;
    let why = json!({ "reason": "r" });
    let (_, d) = w
        .call(&a, "POST", "/v1/settings/draft/publish", why.clone())
        .await;
    assert_eq!(d["code"], needed, "A PUBLISH ADDED A SENSITIVE FIELD: {d}");
    // Nor is one of an old version restored.
    let by = a.admin.actor.0;
    w.db.exec(&format!(
        "INSERT INTO config_snapshots (tenant_id, id, version, overlay, reason, published_by, published_at) VALUES ('{t}', '{id}', 1, '{changes}', 'r', '{by}', now())"
    ))
    .await;
    let r = k.restore_config_version(&a.admin, 1, "r").await;
    assert_eq!(code(r), needed, "A RESTORE ADDED A SENSITIVE FIELD");
    assert_eq!(w.value(&a, SENSITIVE).await, json!([]));
}

/// A CRM that fails as told.
struct Broken(Failure);

impl Service for Broken {
    fn declaration(&self) -> ProviderDecl {
        simulator::DECLARATION
    }
    fn put<'a>(
        &'a self,
        _: Account<'a>,
        _: Uuid,
        _: &'a BTreeMap<String, Option<String>>,
    ) -> Reply<'a> {
        Box::pin(async { Err(self.0) })
    }
    fn remove<'a>(&'a self, _: Account<'a>, _: Uuid) -> Reply<'a> {
        Box::pin(async { Err(self.0) })
    }
}

#[tokio::test]
async fn a_failure_is_a_code_and_marks_the_connection_only_when_it_is_to_blame() {
    let Some(w) = world().await else { return };
    let a = w.ready("key-a", json!({})).await;
    let t = a.admin.tenant.0;
    let failing = format!(
        "SELECT count(*) FROM tenant_connections WHERE tenant_id = '{t}' AND state = 'failing'"
    );
    let mut p = person("Ana");
    p.noted = w.gate.plan(&a.admin).await.unwrap().names;
    for (failure, says, blamed) in [
        (Failure::PersonRefused, "crm.refused", 0),
        (Failure::Busy, "crm.unavailable", 0),
        (Failure::NoAnswer, "crm.unavailable", 1),
        (Failure::KeyRefused, "crm.unavailable", 1),
    ] {
        w.state(&a, "on").await;
        let gate = Gate::new(w.s.kernel.clone(), vec![Box::new(Broken(failure))]);
        assert_eq!(code(gate.put(&a.admin, &p).await), says);
        assert_eq!(w.count(&failing).await, blamed, "{failure:?}");
        assert_eq!(code(gate.remove(&a.admin, p.key).await), says);
    }
    // It works again: the connection says so.
    w.put(&a.admin, &p).await.unwrap();
    assert_eq!(w.count(&failing).await, 0);
    let shown = format!("{p:?}");
    assert!(
        !shown.contains("Ana") && !shown.contains("2015"),
        "A PERSON'S VALUES CAN REACH A LOG: {shown}"
    );
}

/// HubSpot is not on offer yet (`main.rs`): the core pack takes its declaration all the same.
#[tokio::test]
async fn the_core_pack_takes_the_declaration_not_yet_on_offer() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let kernel = db.kernel(clock).with_manifest(manifest::tutoring());
    let taken = kernel.with_providers(vec![adapter_crm_hubspot::DECLARATION]);
    assert!(taken.is_ok(), "{:?}", taken.err());
}
