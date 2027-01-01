//! `/v1/settings/connections` over HTTP and the `kernel_api::connections::Connections` port (ADR 037,
//! c-provider-config part 1): the walls of the connection store. Only a declared kind, a provider of that kind and
//! its declared settings are accepted, never a secret key or a private host; a change a test must prove gives a new
//! version in `testing`; a credential follows its address (naming a provider, or changing where its credential
//! goes, deletes that provider's secrets in the same transaction); a stale report changes nothing; one tenant never
//! reads another's. Cross-tenant and no-action probes run with every `Settings` route in `tests/settings.rs`.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use base64::Engine;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::connections::{Outcome, ProviderDecl, SettingDecl, SettingType};
use kernel::secrets::Keyring;
use kernel::testkit::TestDb;
use kernel_api::connections::{ConnectionState, Connections};
use kernel_api::{ActorId, Cause, Clock, Reason, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, app};
use tower::ServiceExt;

const PATH: &str = "/v1/settings/connections";
/// Read by `mail-test` (declared secret, tenant scope, in this test's pack).
const PASSWORD: &str = "connector.test.password";
/// Read by `mail-other`.
const API_KEY: &str = "connector.test.api_key";

const fn setting(
    name: &'static str,
    ty: SettingType,
    required: bool,
    routes: bool,
    retest: bool,
) -> SettingDecl {
    SettingDecl {
        name,
        ty,
        required,
        routes_credential: routes,
        retest,
    }
}

const MAIL_SETTINGS: &[SettingDecl] = &[
    setting("host", SettingType::Host, true, true, false),
    setting("port", SettingType::Int, false, true, false),
    setting("sender", SettingType::Text, false, false, true),
    setting("display_name", SettingType::Text, false, false, false),
];
const OTHER_SETTINGS: &[SettingDecl] = &[setting("host", SettingType::Host, true, true, false)];

const TRACKED: &[SettingDecl] = &[
    setting("sender", SettingType::Text, false, false, false),
    setting("tracking", SettingType::Confirmed, true, false, false),
];

fn providers() -> Vec<ProviderDecl> {
    vec![
        ProviderDecl {
            kind: "email",
            id: "mail-test",
            settings: MAIL_SETTINGS,
            secrets: &[PASSWORD],
            hosts: &[],
            templates: None,
        },
        ProviderDecl {
            kind: "email",
            id: "mail-other",
            settings: OTHER_SETTINGS,
            secrets: &[API_KEY],
            hosts: &[],
            templates: None,
        },
        ProviderDecl {
            kind: "video",
            id: "video-test",
            settings: &[],
            secrets: &[],
            hosts: &["video.example.test"],
            templates: None,
        },
        ProviderDecl {
            kind: "sms",
            id: "sms-tracked",
            settings: TRACKED,
            secrets: &[],
            hosts: &[],
            templates: None,
        },
    ]
}

const WORDS: [(&str, &str); 2] = [
    ("packs/core/i18n/en.yaml", "It tracks who opens a message"),
    ("packs/core/i18n/fr.yaml", "Il suit qui ouvre un message"),
];

fn pack() -> &'static manifest::Manifest {
    let from = "    label: config.tenant.week_starts_on\n";
    let to = "    label: config.tenant.week_starts_on\n  - key: connector.test.api_key\n    owner: kernel\n    \
              type: text\n    default: \"\"\n    scopes: [platform, tenant]\n    consumers: [kernel]\n    \
              label: config.tenant.week_starts_on\n    secret: true\n  - key: connector.test.password\n    \
              owner: kernel\n    type: text\n    default: \"\"\n    scopes: [platform, tenant]\n    \
              consumers: [kernel]\n    label: config.tenant.week_starts_on\n    secret: true\n";
    let owned: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| {
            let mut t = t.to_string();
            if *p == "packs/core/config-registry.yaml" {
                assert!(t.contains(from), "{p} lost {from:?}");
                t = t.replacen(from, to, 1);
            }
            if let Some((_, text)) = WORDS.iter().find(|(f, _)| f == p) {
                t += &format!("\nconnection.confirm.tracking: \"{text}\"\n");
                t += "connection.setting.display_name: \"Name shown\"\n";
            }
            (p.to_string(), t)
        })
        .collect();
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: owned
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .unwrap_or_else(|e| panic!("{e}"));
    Box::leak(Box::new(m))
}

async fn call(s: &Arc<AppState>, method: &str, path: &str, tok: &str, body: Option<J>) -> (u16, J) {
    let b = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {tok}"));
    let req = match body {
        Some(j) => b
            .header("content-type", "application/json")
            .body(Body::from(j.to_string()))
            .unwrap(),
        None => b.body(Body::empty()).unwrap(),
    };
    let resp = app(s.clone()).oneshot(req).await.unwrap();
    let st = resp.status().as_u16();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
}

struct W {
    db: TestDb,
    s: Arc<AppState>,
}

struct T {
    tenant: TenantId,
    admin: String,
    site_admin: String,
    tutor: String,
}

fn mail(host: &str) -> J {
    json!({ "provider": "mail-test", "settings": { "host": host, "port": 587, "sender": "office@example.test" } })
}

impl W {
    async fn call(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (u16, J) {
        call(&self.s, method, path, tok, body).await
    }

    async fn put(&self, tok: &str, kind: &str, body: J) -> (u16, J) {
        self.call("PUT", &format!("{PATH}/{kind}"), tok, Some(body))
            .await
    }

    async fn secret(&self, tok: &str, name: &str) -> u16 {
        self.call(
            "PUT",
            &format!("/v1/settings/secrets/{name}"),
            tok,
            Some(json!({ "value": "sk-test-0123456789" })),
        )
        .await
        .0
    }

    /// Whether the tenant has the secret `name` set.
    async fn has_secret(&self, tok: &str, name: &str) -> bool {
        let (st, d) = self.call("GET", "/v1/settings/secrets", tok, None).await;
        assert_eq!(st, 200, "{d}");
        d["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["name"] == name && x["set"] == json!(true))
    }

    async fn tenant(&self) -> T {
        let tenant = TenantId(Uuid::new_v4());
        self.db.add_tenant(tenant, true).await;
        let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
        self.db
            .add_org_named(tenant, &[(net, None, "Network"), (site, Some(net), "Site")])
            .await;
        let mut actors = vec![];
        for (role, scope) in [
            ("coordinator", vec![net]),
            ("coordinator", vec![site]),
            ("tutor", vec![]),
        ] {
            let a = ActorId(Uuid::new_v4());
            if role == "coordinator" {
                // The admin role (`admin.roles`) is the manager: each admin holds it beside the coordinator role.
                self.db.bootstrap_admin(tenant, a, net, &scope).await;
            } else {
                self.db.bootstrap_member(tenant, a, net, role, &scope).await;
            }
            actors.push(a);
        }
        let tok = |a: ActorId| self.s.auth.issue(tenant, a, 3600).unwrap();
        T {
            tenant,
            admin: tok(actors[0]),
            site_admin: tok(actors[1]),
            tutor: tok(actors[2]),
        }
    }

    fn sys(&self, t: &T) -> RequestCtx {
        RequestCtx::system(t.tenant, Cause::Flow)
    }
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = pack();
    let b64 = base64::engine::general_purpose::STANDARD;
    let keys = Keyring::parse(&format!("k1:{}", b64.encode([7u8; 32]))).unwrap();
    let k = db
        .kernel(clock.clone())
        .with_manifest(man)
        .with_secrets(keys)
        .with_providers(providers())
        .expect("providers");
    let s = Arc::new(AppState {
        kernel: Arc::new(k),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    Some(W { db, s })
}

fn codes(d: &J) -> Vec<String> {
    match d["errors"].as_array() {
        Some(all) => all
            .iter()
            .map(|a| a["code"].as_str().unwrap_or_default().to_string())
            .collect(),
        None => vec![d["code"].as_str().unwrap_or_default().to_string()],
    }
}

#[tokio::test]
async fn every_kind_is_listed_with_its_providers_and_only_a_tenant_wide_admin_writes() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let (st, d) = w.call("GET", PATH, &t.admin, None).await;
    assert_eq!(st, 200, "{d}");
    let items = d["items"].as_array().unwrap();
    assert_eq!(items.len(), 9, "{d}");
    let email = items.iter().find(|x| x["kind"] == "email").unwrap();
    assert_eq!(email["providers"], json!(["mail-test", "mail-other"]));
    assert_eq!(
        (&email["provider"], &email["state"]),
        (&J::Null, &J::Null),
        "{email}"
    );
    assert_eq!(email["label"], "Email");
    let (st, d) = w.put(&t.tutor, "email", mail("smtp.example.test")).await;
    // The settings door (Cedar `edit`) refuses first: a tutor never reaches the tenant-wide check.
    assert_eq!(
        (st, d["code"].as_str()),
        (403, Some("access.forbidden")),
        "A TUTOR WROTE A CONNECTION, OR WAS NOT REFUSED BY THE CONNECTIONS SETTINGS DOOR: {d}"
    );
    let (st, _) = w
        .put(&t.site_admin, "email", mail("smtp.example.test"))
        .await;
    assert_eq!(st, 403, "A SITE ADMIN, NOT TENANT-WIDE, WROTE A CONNECTION");
    let (st, d) = w.put(&t.admin, "email", mail("smtp.example.test")).await;
    assert_eq!(st, 200, "{d}");
    assert_eq!(
        (&d["state"], &d["version"]),
        (&json!("testing"), &json!(1)),
        "A NEW CONNECTION IS NOT TESTING V1: {d}"
    );
}

#[tokio::test]
async fn an_undeclared_kind_provider_or_setting_a_secret_key_or_a_private_host_is_refused() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let (st, d) = w.put(&t.admin, "fax", mail("smtp.example.test")).await;
    assert_eq!(
        (st, codes(&d)),
        (422, vec!["connection.unknown_kind".into()]),
        "{d}"
    );
    let (st, d) = w
        .put(&t.admin, "email", json!({ "provider": "video-test" }))
        .await;
    assert_eq!(
        (st, codes(&d)),
        (422, vec!["connection.unknown_provider".into()]),
        "A PROVIDER OF ANOTHER KIND WAS ACCEPTED: {d}"
    );
    let (st, d) = w
        .put(
            &t.admin,
            "email",
            json!({ "provider": "mail-test", "settings": {
                "host": "10.0.0.5", "port": "587", "colour": "blue", PASSWORD: "hunter2",
            } }),
        )
        .await;
    assert_eq!(st, 422, "{d}");
    let mut got = codes(&d);
    got.sort();
    assert_eq!(
        got,
        [
            "connection.bad_setting",
            "connection.private_host",
            "connection.unknown_setting",
            "settings.secret_key"
        ],
        "EVERY SETTING REFUSAL AT ONCE (TYPE, PRIVATE HOST, UNKNOWN, SECRET KEY): {d}"
    );
    assert!(
        !d.to_string().contains("hunter2"),
        "A REFUSAL QUOTED A SECRET: {d}"
    );
    let (st, d) = w
        .put(
            &t.admin,
            "email",
            json!({ "provider": "mail-test", "settings": { "port": 25 } }),
        )
        .await;
    assert_eq!(
        (st, codes(&d)),
        (422, vec!["connection.missing_setting".into()]),
        "{d}"
    );
    let (st, d) = w.call("GET", PATH, &t.admin, None).await;
    assert_eq!(st, 200);
    assert!(
        d["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|x| x["provider"].is_null()),
        "A REFUSED PUT WROTE A CONNECTION: {d}"
    );
}

#[tokio::test]
async fn a_change_a_test_must_prove_gives_a_new_version_in_testing() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let state = |d: &J| {
        (
            d["state"].as_str().unwrap_or_default().to_string(),
            d["version"].as_i64().unwrap_or(0),
        )
    };
    let (_, d) = w.put(&t.admin, "email", mail("smtp.example.test")).await;
    assert_eq!(state(&d), ("testing".into(), 1));
    // A display name proves nothing new: same version.
    let mut b = mail("smtp.example.test");
    b["settings"]["display_name"] = json!("The office");
    let (_, d) = w.put(&t.admin, "email", b.clone()).await;
    assert_eq!(
        state(&d),
        ("testing".into(), 1),
        "A DISPLAY NAME CHANGED THE VERSION: {d}"
    );
    // A `retest` setting (the sender) needs a new test.
    b["settings"]["sender"] = json!("hello@example.test");
    let (_, d) = w.put(&t.admin, "email", b.clone()).await;
    assert_eq!(
        state(&d),
        ("testing".into(), 2),
        "A RETEST SETTING KEPT THE VERSION: {d}"
    );
    // Off, then back: back from off is testing with a new version, never straight on.
    b["off"] = json!(true);
    let (_, d) = w.put(&t.admin, "email", b.clone()).await;
    assert_eq!(state(&d).0, "off", "{d}");
    b.as_object_mut().unwrap().remove("off");
    let (_, d) = w.put(&t.admin, "email", b.clone()).await;
    assert_eq!(state(&d).0, "off", "A PUT WITHOUT `off` LIFTED IT: {d}");
    b["off"] = json!(false);
    let (_, d) = w.put(&t.admin, "email", b.clone()).await;
    assert_eq!(
        state(&d),
        ("testing".into(), 3),
        "BACK FROM OFF IS NOT TESTING WITH A NEW VERSION: {d}"
    );
    // A secret set or replaced for the provider: a new version in testing.
    assert_eq!(w.secret(&t.admin, PASSWORD).await, 200);
    let (_, d) = w.call("GET", PATH, &t.admin, None).await;
    let email = d["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["kind"] == "email")
        .unwrap()
        .clone();
    assert_eq!(
        state(&email),
        ("testing".into(), 4),
        "A NEW SECRET KEPT THE VERSION: {email}"
    );
}

#[tokio::test]
async fn a_credential_follows_its_address() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    // Entered before its connection: the connection's create deletes it (another admin cannot send it away).
    assert_eq!(w.secret(&t.admin, PASSWORD).await, 200);
    let (st, d) = w.put(&t.admin, "email", mail("smtp.example.test")).await;
    assert_eq!(st, 200, "{d}");
    assert!(
        !w.has_secret(&t.admin, PASSWORD).await,
        "A SECRET ENTERED BEFORE ITS CONNECTION WAS KEPT"
    );
    // Entered after: a change that proves nothing new keeps it.
    assert_eq!(w.secret(&t.admin, PASSWORD).await, 200);
    let mut b = mail("smtp.example.test");
    b["settings"]["display_name"] = json!("The office");
    w.put(&t.admin, "email", b.clone()).await;
    assert!(
        w.has_secret(&t.admin, PASSWORD).await,
        "a display name deleted the secret"
    );
    // A changed host (`routes_credential`) deletes it in the same transaction.
    b["settings"]["host"] = json!("mail.elsewhere.example.test");
    let (st, d) = w.put(&t.admin, "email", b.clone()).await;
    assert_eq!(st, 200, "{d}");
    assert!(
        !w.has_secret(&t.admin, PASSWORD).await,
        "A ROUTES_CREDENTIAL CHANGE KEPT THE SECRET"
    );
    // A move to another provider deletes the old provider's secrets and those stored for the new one.
    assert_eq!(w.secret(&t.admin, PASSWORD).await, 200);
    assert_eq!(w.secret(&t.admin, API_KEY).await, 200);
    let (st, d) = w
        .put(
            &t.admin,
            "email",
            json!({ "provider": "mail-other", "settings": { "host": "smtp.example.test" } }),
        )
        .await;
    // Versions: 1 created, 2 the password, 3 the host, 4 the password again, 5 the move.
    assert_eq!((st, &d["version"]), (200, &json!(5)), "{d}");
    assert!(
        !w.has_secret(&t.admin, PASSWORD).await && !w.has_secret(&t.admin, API_KEY).await,
        "A MOVE KEPT A SECRET OF THE OLD OR THE NEW PROVIDER"
    );
}

#[tokio::test]
async fn a_report_moves_the_state_only_on_the_current_version() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let k = &w.s.kernel;
    w.put(&t.admin, "email", mail("smtp.example.test")).await;
    let state = || async {
        Connections::connection(k.as_ref(), &w.sys(&t), "email")
            .await
            .unwrap()
            .unwrap()
    };
    let fail = || Outcome::Failed(Reason::new("connection.auth_refused"));
    // A failure in testing stays testing.
    Connections::report(k.as_ref(), &w.sys(&t), "email", 1, fail())
        .await
        .unwrap();
    assert_eq!(
        state().await.state,
        ConnectionState::Testing,
        "A FAILURE IN TESTING LEFT TESTING"
    );
    // Proven earlier (the test of part 2 sets it): on. A failure on the current version: failing.
    w.db.exec(&format!(
        "UPDATE tenant_connections SET state = 'on', version = 2 WHERE tenant_id = '{}'",
        t.tenant.0
    ))
    .await;
    Connections::report(k.as_ref(), &w.sys(&t), "email", 1, fail())
        .await
        .unwrap();
    assert_eq!(
        state().await.state,
        ConnectionState::On,
        "A STALE REPORT MOVED THE STATE"
    );
    Connections::report(k.as_ref(), &w.sys(&t), "email", 2, fail())
        .await
        .unwrap();
    assert_eq!(
        state().await.state,
        ConnectionState::Failing,
        "A FAILURE IN ON IS NOT FAILING"
    );
    let (_, d) = w.call("GET", PATH, &t.admin, None).await;
    let email = d["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["kind"] == "email")
        .unwrap()
        .clone();
    assert_eq!(email["last_failure"], "connection.auth_refused", "{email}");
    Connections::report(k.as_ref(), &w.sys(&t), "email", 2, Outcome::Succeeded)
        .await
        .unwrap();
    assert_eq!(
        state().await.state,
        ConnectionState::On,
        "A SUCCESS IN FAILING IS NOT ON"
    );
    // Provider text is never kept: only a short `connection.*` code.
    let r = Connections::report(
        k.as_ref(),
        &w.sys(&t),
        "email",
        2,
        Outcome::Failed(Reason::new(
            "535 5.7.8 login failed for user office with password hunter2",
        )),
    )
    .await;
    assert!(
        format!("{r:?}").contains("connection.undeclared_reason"),
        "PROVIDER TEXT WAS KEPT AS A REASON: {r:?}"
    );
}

#[tokio::test]
async fn one_tenant_never_reads_another_tenants_connection() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tenant().await, w.tenant().await);
    w.put(&a.admin, "email", mail("smtp.example.test")).await;
    let (_, d) = w.call("GET", PATH, &b.admin, None).await;
    assert!(
        d["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|x| x["provider"].is_null()),
        "ANOTHER TENANT'S CONNECTION WAS LISTED: {d}"
    );
    let got = Connections::connection(w.s.kernel.as_ref(), &w.sys(&b), "email")
        .await
        .unwrap();
    assert_eq!(got, None, "THE PORT READ ANOTHER TENANT'S CONNECTION");
    let all = Connections::connections(w.s.kernel.as_ref(), &w.sys(&a))
        .await
        .unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].provider, "mail-test");
    assert_eq!(
        all[0].settings.get("host"),
        Some(&kernel::connections::SettingValue::Text(
            "smtp.example.test".into()
        ))
    );
}

/// The row of `tenant`'s email connection, locked by another transaction until released: the calls started meanwhile
/// read before they wait, as two admins' calls may (READ COMMITTED).
async fn hold_email_row(w: &W, t: &T) -> kernel::testkit::Held {
    w.db.hold(&format!(
        "SELECT 1 FROM tenant_connections WHERE tenant_id = '{}' AND kind = 'email' FOR UPDATE",
        t.tenant.0
    ))
    .await
}

const WAIT: std::time::Duration = std::time::Duration::from_millis(300);

#[tokio::test]
async fn a_report_overlapping_a_put_never_moves_the_newer_version() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    w.put(&t.admin, "email", mail("smtp.example.test")).await;
    w.db.exec(&format!(
        "UPDATE tenant_connections SET state = 'on', version = 2 WHERE tenant_id = '{}'",
        t.tenant.0
    ))
    .await;
    let held = hold_email_row(&w, &t).await;
    // A host change (v3, testing) starts first and waits for the row; a failure report on v2 starts after it.
    let s = w.s.clone();
    let tok = t.admin.clone();
    let mut b = mail("mail.elsewhere.example.test");
    b["settings"]["sender"] = json!("office@example.test");
    let put =
        tokio::spawn(async move { call(&s, "PUT", &format!("{PATH}/email"), &tok, Some(b)).await });
    tokio::time::sleep(WAIT).await;
    let k = w.s.kernel.clone();
    let ctx = w.sys(&t);
    let report = tokio::spawn(async move {
        Connections::report(
            k.as_ref(),
            &ctx,
            "email",
            2,
            Outcome::Failed(Reason::new("connection.auth_refused")),
        )
        .await
    });
    tokio::time::sleep(WAIT).await;
    held.release().await;
    let (st, d) = put.await.unwrap();
    assert_eq!(st, 200, "{d}");
    report.await.unwrap().unwrap();
    let now = Connections::connection(w.s.kernel.as_ref(), &w.sys(&t), "email")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (now.state, now.version),
        (ConnectionState::Testing, 3),
        "A STALE REPORT RAN OVER A NEWER VERSION"
    );
}

#[tokio::test]
async fn a_secret_set_overlapping_a_host_change_gets_its_own_version() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    w.put(&t.admin, "email", mail("smtp.example.test")).await;
    let held = hold_email_row(&w, &t).await;
    // A host change starts first and waits for the row; the password is entered while it is open.
    let (s1, s2) = (w.s.clone(), w.s.clone());
    let (tok1, tok2) = (t.admin.clone(), t.admin.clone());
    let put = tokio::spawn(async move {
        call(
            &s1,
            "PUT",
            &format!("{PATH}/email"),
            &tok1,
            Some(mail("mail.elsewhere.example.test")),
        )
        .await
    });
    tokio::time::sleep(WAIT).await;
    let secret = tokio::spawn(async move {
        call(
            &s2,
            "PUT",
            &format!("/v1/settings/secrets/{PASSWORD}"),
            &tok2,
            Some(json!({ "value": "sk-test-0123456789" })),
        )
        .await
        .0
    });
    tokio::time::sleep(WAIT).await;
    held.release().await;
    assert_eq!(put.await.unwrap().0, 200);
    assert_eq!(secret.await.unwrap(), 200);
    // In order: the host change (v2, the old secrets dropped), then the password for the new host (v3).
    let now = Connections::connection(w.s.kernel.as_ref(), &w.sys(&t), "email")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(now.version, 3, "TWO SETUPS SHARE ONE VERSION");
    assert!(
        w.has_secret(&t.admin, PASSWORD).await,
        "the password entered after the host change was lost"
    );
}

#[tokio::test]
async fn every_change_writes_a_change_row_and_a_secret_set_while_off_stays_off() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let rows = |action: &str, cond: &str| {
        format!(
            "SELECT count(*) FROM trail WHERE tenant_id = '{}' AND action = '{action}' AND {cond}",
            t.tenant.0
        )
    };
    w.put(&t.admin, "email", mail("smtp.example.test")).await;
    assert_eq!(
        w.db.scalar(&rows(
            "connections.put",
            "to_state = 'testing' AND inputs->>'provider' = 'mail-test'"
        ))
        .await,
        1,
        "A PUT WROTE NO CHANGE ROW"
    );
    assert_eq!(w.secret(&t.admin, PASSWORD).await, 200);
    assert_eq!(
        w.db.scalar(&rows(
            "connections.put",
            &format!("inputs->>'secret' = '{PASSWORD}'")
        ))
        .await,
        1,
        "A SECRET SET WROTE NO CONNECTION CHANGE ROW"
    );
    w.db.exec(&format!(
        "UPDATE tenant_connections SET state = 'on' WHERE tenant_id = '{}'",
        t.tenant.0
    ))
    .await;
    let v = Connections::connection(w.s.kernel.as_ref(), &w.sys(&t), "email")
        .await
        .unwrap()
        .unwrap()
        .version;
    Connections::report(
        w.s.kernel.as_ref(),
        &w.sys(&t),
        "email",
        v,
        Outcome::Failed(Reason::new("connection.auth_refused")),
    )
    .await
    .unwrap();
    assert_eq!(
        w.db.scalar(&rows(
            "connections.outcome",
            "from_state = 'on' AND to_state = 'failing'"
        ))
        .await,
        1,
        "A STATE MOVE WROTE NO CHANGE ROW"
    );
    assert_eq!(
        w.db.scalar(&format!(
            "SELECT count(*) FROM trail WHERE tenant_id = '{}' AND inputs::text LIKE '%sk-test-0123456789%'",
            t.tenant.0
        ))
        .await,
        0,
        "A CHANGE ROW HOLDS A SECRET VALUE"
    );
    // Off, then a password entered: still off (entering a password never restarts what the admin stopped).
    let mut b = mail("smtp.example.test");
    b["off"] = json!(true);
    let (_, d) = w.put(&t.admin, "email", b).await;
    assert_eq!(d["state"], "off", "{d}");
    assert_eq!(w.secret(&t.admin, PASSWORD).await, 200);
    let now = Connections::connection(w.s.kernel.as_ref(), &w.sys(&t), "email")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        now.state,
        ConnectionState::Off,
        "A SECRET SET WHILE OFF TURNED THE CONNECTION BACK ON"
    );
}

/// ADR 037 decision 3: a provider that does more than carry a message is used only after an admin read it and said yes,
/// and the trail holds who and when. Off needs no yes.
#[tokio::test]
async fn a_provider_that_asks_for_a_yes_is_not_used_without_it() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let (st, d) = w.call("GET", PATH, &t.admin, None).await;
    assert_eq!(st, 200, "{d}");
    let of = |d: &J, kind: &str| {
        let items = d["items"].as_array().unwrap();
        items.iter().find(|x| x["kind"] == kind).unwrap().clone()
    };
    let words = json!([{ "provider": "sms-tracked", "setting": "tracking",
        "texts": { "en": WORDS[0].1, "fr": WORDS[1].1 } }]);
    assert_eq!(
        of(&d, "sms")["confirm"],
        words,
        "THE WORDS TO CONFIRM ARE NOT SHOWN"
    );
    assert_eq!(of(&d, "email")["confirm"], json!([]));
    // What each provider asks, for a page to draw: a confirmation is not a value to fill in.
    let offers = of(&d, "sms")["offers"].clone();
    let asked = offers[0]["settings"].as_array().unwrap();
    assert_eq!(
        asked.iter().map(|x| &x["setting"]).collect::<Vec<_>>(),
        [&json!("sender")],
        "A CONFIRMATION IS ASKED AS A VALUE"
    );
    let mail = of(&d, "email")["offers"][0].clone();
    assert_eq!(
        (&mail["provider"], &mail["keys"]),
        (&json!("mail-test"), &json!([PASSWORD]))
    );
    assert_eq!(
        mail["settings"][0],
        json!({ "setting": "host", "type": "host", "required": true, "drops_keys": true, "retest": false,
            "texts": { "en": "Mail server", "fr": "Serveur d'e-mail" } }),
        "WHAT A PROVIDER ASKS IS NOT SHOWN AS DECLARED"
    );
    assert_eq!(mail["settings"][1]["type"], "int");
    assert_eq!(mail["settings"][3]["required"], false);
    let put = |yes: J, off: J| json!({ "provider": "sms-tracked", "settings": yes, "off": off });
    for (settings, code) in [
        (json!({}), "connection.not_confirmed"),
        (json!({ "tracking": false }), "connection.not_confirmed"),
    ] {
        for off in [J::Null, json!(false)] {
            let (st, d) = w
                .put(&t.admin, "sms", put(settings.clone(), off.clone()))
                .await;
            assert_eq!(
                (st, codes(&d)),
                (422, vec![code.to_string()]),
                "USED WITHOUT A YES: {settings} {off} {d}"
            );
        }
    }
    let (st, d) = w.put(&t.admin, "sms", put(json!({}), json!(true))).await;
    assert_eq!((st, &d["state"]), (200, &json!("off")), "{d}");
    let (st, d) = w.put(&t.admin, "sms", put(json!({}), json!(false))).await;
    assert_eq!(
        (st, codes(&d)),
        (422, vec!["connection.not_confirmed".to_string()]),
        "SWITCHED ON WITHOUT A YES: {d}"
    );
    let yes = json!({ "tracking": true });
    let (st, d) = w.put(&t.admin, "sms", put(yes, json!(false))).await;
    assert_eq!((st, &d["state"]), (200, &json!("testing")), "{d}");
    let n =
        w.db.scalar(&format!(
            "SELECT count(*) FROM trail WHERE tenant_id = '{}' AND action = 'connections.put' \
             AND actor_id = '{}' AND inputs->'settings'->>'tracking' = 'true'",
            t.tenant.0,
            d["changed_by"].as_str().unwrap()
        ))
        .await;
    assert_eq!(n, 1, "WHO CONFIRMED IS NOT IN THE TRAIL");
    let n =
        w.db.scalar(&format!(
            "SELECT count(*) FROM trail WHERE tenant_id = '{}' AND action = 'connections.put' \
             AND inputs->'confirmed'->'tracking' = '{}'::jsonb",
            t.tenant.0, words[0]["texts"]
        ))
        .await;
    assert_eq!(n, 1, "THE WORDS SAID YES TO ARE NOT IN THE TRAIL");
}

/// ADR 037 decision 3: the provider gained its confirmation after the agency connected it, so the row holds no yes. It
/// is off for every reader until an admin says yes, and a change that leaves it off asks for none.
#[tokio::test]
async fn a_connection_from_before_the_confirmation_is_off_until_the_yes() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let put = |yes: J, off: J| json!({ "provider": "sms-tracked", "settings": yes, "off": off });
    let yes = json!({ "tracking": true });
    let (st, d) = w.put(&t.admin, "sms", put(yes.clone(), json!(false))).await;
    assert_eq!(st, 200, "{d}");
    w.db.exec(&format!(
        "UPDATE tenant_connections SET state = 'on', settings = '{{}}' WHERE tenant_id = '{}'",
        t.tenant.0
    ))
    .await;
    let k = w.s.kernel.as_ref();
    let read = Connections::connection(k, &w.sys(&t), "sms").await;
    assert_eq!(
        read.unwrap().unwrap().state,
        ConnectionState::Off,
        "A CONNECTION NOBODY CONFIRMED IS IN USE"
    );
    let all = Connections::connections(k, &w.sys(&t)).await.unwrap();
    assert_eq!(
        all.iter().map(|c| c.state).collect::<Vec<_>>(),
        [ConnectionState::Off],
        "THE LIST SAYS IT IS IN USE"
    );
    let (_, d) = w.call("GET", PATH, &t.admin, None).await;
    let items = d["items"].as_array().unwrap();
    let sms = items.iter().find(|x| x["kind"] == "sms").unwrap();
    assert_eq!(sms["state"], "off", "THE AGENCY SEES IT IN USE");
    w.db.exec(
        "INSERT INTO platform_operators (id, issuer, subject, email, role) VALUES \
         (gen_random_uuid(), 'https://id.example.test', 'op', 'op@example.test', 'support')",
    )
    .await;
    let by = k.operator_sign_in("https://id.example.test", "op").await;
    let all = k.provider_health(&by.unwrap()).await.unwrap();
    let seen = all.iter().find(|h| h.tenant.id == t.tenant.0).unwrap();
    assert_eq!(
        seen.connections.as_ref().unwrap()["sms"].state,
        ConnectionState::Off,
        "THE OPERATORS SEE IT IN USE"
    );
    let (st, d) = w.put(&t.admin, "sms", put(json!({}), J::Null)).await;
    assert_eq!(
        (st, &d["state"]),
        (200, &json!("off")),
        "A CHANGE THAT LEAVES IT OFF ASKED FOR A YES: {d}"
    );
    // The yes alone switches nothing on: `off: false` does, as for any connection that is off.
    let (st, d) = w.put(&t.admin, "sms", put(yes.clone(), J::Null)).await;
    assert_eq!((st, &d["state"]), (200, &json!("off")), "{d}");
    let (st, d) = w.put(&t.admin, "sms", put(yes, json!(false))).await;
    assert_eq!((st, &d["state"]), (200, &json!("testing")), "{d}");
}

/// The agency's activity log tells each change of a connection and of its passwords, with the person's words, and never
/// a password nor a setting's value.
#[tokio::test]
async fn the_activity_log_tells_each_change_and_no_password() {
    let Some(w) = world().await else { return };
    let (t, other) = (w.tenant().await, w.tenant().await);
    let key = format!("/v1/settings/secrets/{PASSWORD}");
    let with = |mut b: J, reason: J| {
        b["reason"] = reason;
        b
    };
    let mut told: Vec<J> = vec![];
    let log = async |tok: &str| {
        let (st, d) = w.call("GET", "/v1/audit", tok, None).await;
        assert_eq!(st, 200, "{d}");
        assert!(!d.to_string().contains("sk-test"), "A PASSWORD in the log");
        // What a row says, not its id nor its time: `587` turns up in those by chance.
        for e in d["items"].as_array().unwrap() {
            let says = format!("{} {}", e["from"], e["to"]);
            assert!(
                !["example.test", "587"].iter().any(|v| says.contains(v)),
                "A SETTING'S VALUE in a log operators read: {e}"
            );
        }
        let mut items = d["items"].as_array().unwrap().clone();
        items.reverse();
        let row = |e: &J| {
            json!([
                e["action"],
                e["object"],
                e["from"],
                e["to"],
                e["reason"],
                e["reason_generated"]
            ])
        };
        items.iter().map(row).collect::<Vec<J>>()
    };
    let row = |from: J, to: J, why: &str| {
        json!(["connections.put", "connections.email", from, to, why, false])
    };
    let is = |provider: &str, off: bool| json!({ "provider": provider, "off": off });
    let now = |provider: &str, off: bool, settings: J| json!({ "provider": provider, "off": off, "settings": settings });
    let gone = |name: &str, why: &str| json!(["secrets.unset", name, { "secret": true }, null, why, false]);

    let first = with(mail("smtp.example.test"), json!("our own mail server"));
    assert_eq!(w.put(&t.admin, "email", first.clone()).await.0, 200);
    let all = json!(["host", "port", "sender"]);
    told.push(row(
        J::Null,
        now("mail-test", false, all),
        "our own mail server",
    ));
    assert_eq!(log(&t.admin).await, told, "A CONNECTION CHOSEN, not told");

    let secret = json!({ "secret": true });
    for (value, reason, was) in [
        ("sk-test-1", json!("from the host"), &J::Null),
        ("sk-test-2", J::Null, &secret),
    ] {
        let body = with(json!({ "value": value }), reason.clone());
        assert_eq!(w.call("PUT", &key, &t.admin, Some(body)).await.0, 200);
        let (said, by_server) = match &reason {
            J::Null => (format!("Changed: {PASSWORD}"), true),
            r => (r.as_str().unwrap().into(), false),
        };
        told.push(json!([
            "secrets.set",
            PASSWORD,
            was,
            secret,
            said,
            by_server
        ]));
    }
    assert_eq!(log(&t.admin).await, told, "A PASSWORD SET, not told");
    let body = json!({ "reason": "it leaked" });
    assert_eq!(w.call("DELETE", &key, &t.admin, Some(body)).await.0, 204);
    told.push(gone(PASSWORD, "it leaked"));
    assert_eq!(log(&t.admin).await, told, "A PASSWORD REMOVED, not told");
    // Nothing to remove, and the same choice again: nothing changed.
    assert_eq!(w.call("DELETE", &key, &t.admin, None).await.0, 204);
    assert_eq!(w.put(&t.admin, "email", first).await.0, 200);
    assert_eq!(log(&t.admin).await, told, "TOLD, though nothing changed");

    // Another host drops the password kept for the old one: both under the words of the change.
    let set_again = json!([
        "secrets.set",
        PASSWORD,
        null,
        secret,
        format!("Changed: {PASSWORD}"),
        true
    ]);
    assert_eq!(w.secret(&t.admin, PASSWORD).await, 200);
    told.push(set_again.clone());
    let mut moved = with(mail("mail.example.test"), json!("we move"));
    moved["off"] = json!(true);
    assert_eq!(w.put(&t.admin, "email", moved.clone()).await.0, 200);
    told.push(gone(PASSWORD, "we move"));
    told.push(row(
        is("mail-test", false),
        now("mail-test", true, json!(["host"])),
        "we move",
    ));
    assert_eq!(
        log(&t.admin).await,
        told,
        "A PASSWORD DROPPED WITH ITS HOST, not told"
    );

    // One that is off stays off when nothing is said of it, until it is lifted.
    moved.as_object_mut().unwrap().remove("off");
    moved["settings"]["port"] = json!(465);
    assert_eq!(w.put(&t.admin, "email", moved.clone()).await.0, 200);
    told.push(row(
        is("mail-test", true),
        now("mail-test", true, json!(["port"])),
        "we move",
    ));
    moved["off"] = json!(false);
    assert_eq!(w.put(&t.admin, "email", moved).await.0, 200);
    told.push(row(
        is("mail-test", true),
        now("mail-test", false, json!([])),
        "we move",
    ));
    assert_eq!(log(&t.admin).await, told, "OFF, not as it was");

    // Another provider: the old one's password goes too.
    assert_eq!(w.secret(&t.admin, PASSWORD).await, 200);
    told.push(set_again);
    let to = json!({ "provider": "mail-other", "settings": { "host": "mail.example.test" }, "reason": "cheaper" });
    assert_eq!(w.put(&t.admin, "email", to).await.0, 200);
    told.push(gone(PASSWORD, "cheaper"));
    told.push(row(
        is("mail-test", false),
        now("mail-other", false, json!(["port", "sender"])),
        "cheaper",
    ));
    assert_eq!(log(&t.admin).await, told, "A PROVIDER LEFT, not told");

    // Told in the order they were made, also within one change.
    let moments = "SELECT count(DISTINCT at) FROM audit_log WHERE tenant_id = '{}'";
    let moments =
        w.db.scalar(&moments.replace("{}", &t.tenant.0.to_string()))
            .await;
    assert_eq!(moments, told.len() as i64, "TWO CHANGES AT ONE MOMENT");

    assert!(
        log(&other.admin).await.is_empty(),
        "ANOTHER AGENCY'S changes"
    );
}

/// Blank words, and a password given as its own reason, are refused, and only once the caller may change the settings.
#[tokio::test]
async fn a_change_refused_for_its_words_leaves_no_row() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let key = format!("/v1/settings/secrets/{PASSWORD}");
    let with = |mut b: J, reason: J| {
        b["reason"] = reason;
        b
    };
    for (method, path, body) in [
        ("PUT", format!("{PATH}/email"), mail("third.example.test")),
        ("PUT", key.clone(), json!({ "value": "sk-test-3" })),
        ("DELETE", key.clone(), json!({})),
    ] {
        for (reason, code) in [
            (json!(" "), "field.missing"),
            (json!(1), "field.wrong_type"),
        ] {
            let (st, d) = w
                .call(method, &path, &t.admin, Some(with(body.clone(), reason)))
                .await;
            assert_eq!(
                (st, &d["code"]),
                (422, &json!(code)),
                "BLANK WORDS taken: {method} {path} {d}"
            );
        }
        let (st, _) = w
            .call(method, &path, &t.tutor, Some(with(body, json!(" "))))
            .await;
        assert_eq!(st, 403, "JUDGED before the door: {method} {path}");
    }
    for (body, code) in [
        (json!({ "why": "x" }), "field.unknown"),
        (json!(["x"]), "field.wrong_type"),
    ] {
        let (st, d) = w.call("DELETE", &key, &t.admin, Some(body)).await;
        assert_eq!((st, &d["code"]), (422, &json!(code)), "{d}");
    }
    // Also when it was pasted with a line end and named without it.
    for (value, what) in [("sk-test-4", "AS IT IS"), ("sk-test-4\n", "PASTED")] {
        let leak = json!({ "value": value, "reason": "the new one is sk-test-4" });
        let (st, d) = w.call("PUT", &key, &t.admin, Some(leak)).await;
        assert_eq!(
            (st, &d["code"]),
            (422, &json!("secrets.value_in_reason")),
            "THE PASSWORD AS ITS REASON, {what}: {d}"
        );
        assert!(!d.to_string().contains("sk-test"), "{d}");
    }
    let (_, d) = w.call("GET", "/v1/audit", &t.admin, None).await;
    assert_eq!(d["items"], json!([]), "A REFUSED CHANGE, told");
}

/// A connection that only reads as off (its provider gained a confirmation) was switched off by nobody: the log says
/// what the agency chose.
#[tokio::test]
async fn the_activity_log_tells_what_was_chosen_and_not_how_it_reads() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    assert_eq!(
        w.put(
            &t.admin,
            "sms",
            json!({ "provider": "sms-tracked", "settings": { "tracking": true } })
        )
        .await
        .0,
        200
    );
    w.db.exec(&format!(
        "UPDATE tenant_connections SET settings = '{{}}', state = 'on' WHERE tenant_id = '{}'",
        t.tenant.0
    ))
    .await;
    let off = json!({ "provider": "sms-tracked", "settings": {}, "off": true, "reason": "we stop using it" });
    assert_eq!(w.put(&t.admin, "sms", off).await.0, 200);
    let (_, d) = w.call("GET", "/v1/audit", &t.admin, None).await;
    let e = &d["items"][0];
    assert_eq!(
        (&e["from"]["off"], &e["to"]["off"], &e["reason"]),
        (&json!(false), &json!(true), &json!("we stop using it")),
        "SWITCHED OFF, not told: {d}"
    );
}
