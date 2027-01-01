//! `/v1/settings/secrets` over HTTP and `Kernel::secret_for` (ADR 034, c-secrets): the walls of the tenant secret
//! store. A value is never answered, stored in clear or written to the change log; a sealed row copied to another
//! tenant or name does not open; one tenant never opens another's; only a tenant-wide settings editor writes, and
//! only a declared secret key of tenant scope; without the deployment's keys nothing is stored. Cross-tenant and
//! no-action probes of these routes run with every `Settings` route of `routes.yaml` in `tests/settings.rs`.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use base64::Engine;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::secrets::{Keyring, SecretValue};
use kernel::testkit::TestDb;
use kernel_api::secrets::Secrets;
use kernel_api::{ActorId, Cause, Clock, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, app};
use tower::ServiceExt;

const PATH: &str = "/v1/settings/secrets";
/// Declared in this test's pack: a secret key of tenant scope (what a connector's key will be).
const NAME: &str = "connector.test.api_key";
/// A second secret key of tenant scope.
const OTHER: &str = "connector.test.password";
/// Declared secret in this test's pack, but of platform and pack scope only.
const PLATFORM_SECRET: &str = "records.filter_max_value_length";
/// Declared, of tenant scope, not secret.
const PLAIN: &str = "tenant.week_starts_on";
const VALUE: &str = "sk-test-0123456789abcdef";

fn pack() -> &'static manifest::Manifest {
    let edits = [
        (
            "    label: config.tenant.week_starts_on\n",
            "    label: config.tenant.week_starts_on\n  - key: connector.test.api_key\n    owner: kernel\n    \
             type: text\n    default: \"\"\n    scopes: [platform, tenant]\n    consumers: [kernel]\n    \
             label: config.tenant.week_starts_on\n    secret: true\n  - key: connector.test.password\n    \
             owner: kernel\n    type: text\n    default: \"\"\n    scopes: [platform, tenant]\n    \
             consumers: [kernel]\n    label: config.tenant.week_starts_on\n    secret: true\n",
        ),
        (
            "    label: config.records.filter_max_value_length\n",
            "    label: config.records.filter_max_value_length\n    secret: true\n",
        ),
    ];
    let owned: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| {
            let mut t = t.to_string();
            if *p == "packs/core/config-registry.yaml" {
                for (from, to) in &edits {
                    assert!(t.contains(from), "{p} lost {from:?}");
                    t = t.replacen(from, to, 1);
                }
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

fn keys(spec: &[(&str, u8)]) -> Keyring {
    let b64 = base64::engine::general_purpose::STANDARD;
    let src: Vec<String> = spec
        .iter()
        .map(|(id, b)| format!("{id}:{}", b64.encode([*b; 32])))
        .collect();
    Keyring::parse(&src.join(",")).unwrap()
}

struct W {
    db: TestDb,
    s: Arc<AppState>,
}

/// A tenant with a network and a site: a coordinator (the pack's admin role) over the network, one over the site
/// only (not tenant-wide), a tutor.
struct T {
    tenant: TenantId,
    admin_ctx: RequestCtx,
    admin: String,
    site_admin: String,
    tutor: String,
}

impl W {
    async fn call(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (u16, J, String) {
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
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8_lossy(&bytes).to_string();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null), text)
    }

    async fn put(&self, tok: &str, name: &str, value: &str) -> (u16, J, String) {
        self.call(
            "PUT",
            &format!("{PATH}/{name}"),
            tok,
            Some(json!({ "value": value })),
        )
        .await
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
            admin_ctx: RequestCtx::user(tenant, actors[0]),
            admin: tok(actors[0]),
            site_admin: tok(actors[1]),
            tutor: tok(actors[2]),
        }
    }

    /// The adapter's read, through the `kernel_api::secrets::Secrets` port an adapter holds: the tenant is the
    /// context's, never an argument of the read.
    async fn open(&self, tenant: TenantId, name: &str) -> Result<Option<String>, String> {
        Secrets::secret_for(
            &self.s.kernel,
            &RequestCtx::system(tenant, Cause::Flow),
            name,
        )
        .await
        .map(|v| v.map(|v| v.expose().to_string()))
        .map_err(|e| format!("{e:?}"))
    }

    /// Rows of the database where the value appears in clear: the store's column (decoded) and the change log.
    async fn in_clear(&self, value: &str) -> i64 {
        let v = value.replace('\'', "''");
        self.db
            .scalar(&format!(
                "SELECT (SELECT count(*) FROM tenant_secrets WHERE strpos(sealed, '{v}') > 0 \
                   OR position(convert_to('{v}', 'UTF8') in decode(sealed, 'base64')) > 0) \
                 + (SELECT count(*) FROM trail WHERE strpos(coalesce(inputs::text, ''), '{v}') > 0) \
                 + (SELECT count(*) FROM config_values WHERE strpos(value::text, '{v}') > 0)"
            ))
            .await
    }
}

async fn world_with(keyring: Option<Keyring>) -> Option<W> {
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = pack();
    let mut k = db.kernel(clock.clone()).with_manifest(man);
    if let Some(keys) = keyring {
        k = k.with_secrets(keys);
    }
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

async fn world() -> Option<W> {
    world_with(Some(keys(&[("k1", 7)]))).await
}

#[tokio::test]
async fn a_secret_value_is_never_answered_nor_stored_in_clear() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let (st, d, text) = w.put(&t.admin, NAME, VALUE).await;
    assert_eq!(st, 200, "{d}");
    assert_eq!((&d["set"], &d["version"]), (&json!(true), &json!(1)), "{d}");
    assert!(!text.contains(VALUE), "THE PUT ANSWERED THE VALUE: {text}");
    let (st, d, text) = w.call("GET", PATH, &t.admin, None).await;
    assert_eq!(st, 200, "{d}");
    let x = d["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == NAME)
        .unwrap_or_else(|| panic!("{d}"));
    assert_eq!(x["set"], json!(true));
    let mut keys: Vec<&String> = x.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        ["label", "name", "set", "set_at", "set_by", "version"],
        "AN ITEM TELLS MORE THAN SET, VERSION, WHO AND WHEN: {x}"
    );
    assert!(!text.contains(VALUE), "THE LIST ANSWERED THE VALUE: {text}");
    // A refusal never quotes the value either (too long, wrong name).
    let long = format!("{VALUE}{}", "x".repeat(9000));
    let (st, d, text) = w.put(&t.admin, NAME, &long).await;
    assert_eq!(
        (st, &d["code"]),
        (422, &json!("secrets.too_long")),
        "A TOO LONG SECRET WAS TAKEN: {d}"
    );
    assert!(!text.contains(VALUE), "A REFUSAL QUOTED THE VALUE: {text}");
    let (_, _, text) = w.put(&t.admin, "no.such.key", VALUE).await;
    assert!(!text.contains(VALUE), "A REFUSAL QUOTED THE VALUE: {text}");
    assert_eq!(
        w.in_clear(VALUE).await,
        0,
        "THE VALUE IS IN THE DATABASE IN CLEAR"
    );
    // The adapter reads it back, in the tenant's own session.
    assert_eq!(w.open(t.tenant, NAME).await, Ok(Some(VALUE.to_string())));
}

#[tokio::test]
async fn a_replace_is_a_new_version_and_a_delete_leaves_nothing() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    assert_eq!(w.put(&t.admin, NAME, "first-value").await.0, 200);
    let (st, d, _) = w.put(&t.admin, NAME, "second-value").await;
    assert_eq!((st, &d["version"]), (200, &json!(2)), "{d}");
    assert_eq!(
        w.open(t.tenant, NAME).await,
        Ok(Some("second-value".into()))
    );
    assert_eq!(w.in_clear("first-value").await, 0, "THE OLD VALUE IS KEPT");
    let changes =
        w.db.scalar(&format!(
            "SELECT count(*) FROM trail WHERE tenant_id = '{}' AND entity = 'tenant_secrets' \
             AND inputs->'to' = '{{\"secret\": true}}'::jsonb",
            t.tenant.0
        ))
        .await;
    assert_eq!(changes, 2, "EACH SET IS NOT LOGGED WITH THE SECRET MARKER");
    let (st, _, _) = w
        .call("DELETE", &format!("{PATH}/{NAME}"), &t.admin, None)
        .await;
    assert_eq!(st, 204);
    assert_eq!(w.open(t.tenant, NAME).await, Ok(None));
    assert_eq!(
        w.db.scalar(&format!(
            "SELECT count(*) FROM tenant_secrets WHERE tenant_id = '{}'",
            t.tenant.0
        ))
        .await,
        0
    );
    // Deleting again is no error and changes nothing; `null` for a body is none.
    for body in [None, Some(J::Null)] {
        assert_eq!(
            w.call("DELETE", &format!("{PATH}/{NAME}"), &t.admin, body)
                .await
                .0,
            204
        );
    }
}

#[tokio::test]
async fn a_sealed_row_opens_only_for_its_tenant_and_name() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tenant().await, w.tenant().await);
    assert_eq!(w.put(&a.admin, NAME, VALUE).await.0, 200);
    // Tenant B has none: its session never reaches A's row.
    assert_eq!(
        w.open(b.tenant, NAME).await,
        Ok(None),
        "ANOTHER TENANT'S SECRET WAS READ"
    );
    // A's sealed bytes copied into B's table (a restore gone wrong, a hand-made row) do not open there.
    w.db.exec(&format!(
        "INSERT INTO tenant_secrets (tenant_id, id, name, version, sealed, key_id, set_by) \
         SELECT '{}', '{}', name, version, sealed, key_id, set_by FROM tenant_secrets WHERE tenant_id = '{}'",
        b.tenant.0,
        Uuid::new_v4(),
        a.tenant.0
    ))
    .await;
    let r = w.open(b.tenant, NAME).await;
    assert!(r.is_err(), "A ROW COPIED TO ANOTHER TENANT OPENED: {r:?}");
    // Under another name, or another version, of the same tenant it does not open either.
    w.db.exec(&format!(
        "UPDATE tenant_secrets SET name = '{OTHER}' WHERE tenant_id = '{}'",
        a.tenant.0
    ))
    .await;
    let r = w.open(a.tenant, OTHER).await;
    assert!(r.is_err(), "A ROW MOVED TO ANOTHER NAME OPENED: {r:?}");
    w.db.exec(&format!(
        "UPDATE tenant_secrets SET name = '{NAME}', version = 2 WHERE tenant_id = '{}'",
        a.tenant.0
    ))
    .await;
    let r = w.open(a.tenant, NAME).await;
    assert!(r.is_err(), "A ROW WITH ANOTHER VERSION OPENED: {r:?}");
}

#[tokio::test]
async fn only_a_tenant_wide_settings_editor_writes_a_declared_tenant_secret() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    for (tok, method) in [(&t.tutor, "PUT"), (&t.tutor, "DELETE")] {
        let body = (method == "PUT").then(|| json!({ "value": VALUE }));
        let (st, d, _) = w.call(method, &format!("{PATH}/{NAME}"), tok, body).await;
        // The settings door (Cedar `edit`) refuses first: a tutor never reaches the tenant-wide check.
        assert_eq!(
            (st, d["code"].as_str()),
            (403, Some("access.forbidden")),
            "A TUTOR WROTE A SECRET, OR WAS NOT REFUSED BY THE SETTINGS DOOR: {d}"
        );
    }
    let (st, d, _) = w.call("GET", PATH, &t.tutor, None).await;
    assert_eq!(st, 403, "A TUTOR LISTED THE SECRETS: {d}");
    // A coordinator of one site manages part of the tenant only: a tenant's key is not theirs to set.
    let (st, d, _) = w.put(&t.site_admin, NAME, VALUE).await;
    assert_eq!(
        (st, &d["code"]),
        (403, &json!("access.not_admin")),
        "A SITE COORDINATOR WROTE A TENANT SECRET: {d}"
    );
    for (name, code) in [
        ("no.such.key", "secrets.unknown_name"),
        (PLAIN, "secrets.not_secret"),
        (PLATFORM_SECRET, "config.not_tenant_scoped"),
    ] {
        let (st, d, _) = w.put(&t.admin, name, VALUE).await;
        assert_eq!(
            (st, d["code"].as_str()),
            (422, Some(code)),
            "A WRONG NAME WAS STORED: {name} {d}"
        );
        let r = w.open(t.tenant, name).await;
        assert!(
            r.is_err(),
            "A NAME NOT DECLARED A TENANT SECRET RESOLVED: {name} {r:?}"
        );
    }
    let (st, d, _) = w.put(&t.admin, NAME, "").await;
    assert_eq!(
        (st, d["code"].as_str()),
        (422, Some("field.missing")),
        "{d}"
    );
    assert_eq!(w.in_clear(VALUE).await, 0);
    // The settings document never takes a secret key: it would store the value in clear.
    let (st, d, _) = w
        .call(
            "PATCH",
            "/v1/settings",
            &t.admin,
            Some(json!({ "version": 0, "values": { NAME: VALUE } })),
        )
        .await;
    assert_eq!(
        (st, d["code"].as_str()),
        (422, Some("settings.secret_key")),
        "THE SETTINGS WRITE TOOK A SECRET KEY: {d}"
    );
    assert_eq!(
        w.in_clear(VALUE).await,
        0,
        "THE SETTINGS WRITE STORED A SECRET IN CLEAR"
    );
}

#[tokio::test]
async fn without_the_deployment_keys_nothing_is_stored() {
    let Some(w) = world_with(None).await else {
        return;
    };
    let t = w.tenant().await;
    let (st, d, _) = w.put(&t.admin, NAME, VALUE).await;
    assert_eq!(
        (st, d["code"].as_str()),
        (409, Some("secrets.not_configured")),
        "A SECRET WAS TAKEN WITHOUT KEYS: {d}"
    );
    assert_eq!(
        w.db.scalar("SELECT count(*) FROM tenant_secrets").await,
        0,
        "A SECRET WAS STORED WITHOUT KEYS"
    );
    assert_eq!(
        w.open(t.tenant, NAME).await,
        Ok(None),
        "not connected, not an error"
    );
    let (st, d, _) = w.call("GET", PATH, &t.admin, None).await;
    assert_eq!((st, &d["items"][0]["set"]), (200, &json!(false)), "{d}");
}

#[tokio::test]
async fn a_new_key_seals_new_writes_and_the_old_one_still_opens() {
    let Some(w) = world_with(Some(keys(&[("k1", 7)]))).await else {
        return;
    };
    let t = w.tenant().await;
    assert_eq!(w.put(&t.admin, NAME, VALUE).await.0, 200);
    // The same database, the deployment now lists a second key: old rows open, new writes use the new key.
    let s2 = Arc::new(AppState {
        kernel: Arc::new(
            w.db.kernel(w.s.clock.clone())
                .with_manifest(w.s.manifest)
                .with_secrets(keys(&[("k1", 7), ("k2", 8)])),
        ),
        channels: Arc::new(CaptureChannels::new()),
        clock: w.s.clock.clone(),
        manifest: w.s.manifest,
        occurrence_blueprint: w.s.occurrence_blueprint.clone(),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock: w.s.test_clock.clone(),
    });
    let ctx = RequestCtx::system(t.tenant, Cause::Flow);
    let v = s2.kernel.secret_for(&ctx, NAME).await.unwrap().unwrap();
    assert_eq!(
        v.expose(),
        VALUE,
        "A ROW SEALED WITH THE OLDER KEY NO LONGER OPENS"
    );
    let sealed_with = |k: &'static str| {
        format!(
            "SELECT count(*) FROM tenant_secrets WHERE tenant_id = '{}' AND key_id = '{k}'",
            t.tenant.0
        )
    };
    assert_eq!(w.db.scalar(&sealed_with("k1")).await, 1);
    s2.kernel
        .set_secret(&t.admin_ctx, NAME, SecretValue::new("rotated-value"))
        .await
        .unwrap();
    assert_eq!(
        w.db.scalar(&sealed_with("k2")).await,
        1,
        "THE NEWEST KEY DID NOT SEAL"
    );
    assert_eq!(
        s2.kernel
            .secret_for(&ctx, NAME)
            .await
            .unwrap()
            .unwrap()
            .expose(),
        "rotated-value"
    );
    // A process that lacks k2 cannot open it: it fails closed, it does not answer "not set".
    let r = w.open(t.tenant, NAME).await;
    assert!(r.is_err(), "A ROW OPENED WITHOUT ITS KEY: {r:?}");
}

/// `SecretValue` cannot be serialized, printed or cloned (const blocks: this test does not compile if it can), and
/// its `Debug` is redacted.
#[test]
fn a_secret_value_cannot_be_serialized_printed_or_cloned() {
    use std::marker::PhantomData;
    struct Probe<T>(PhantomData<T>);
    trait Fallback {
        const SERIALIZE: bool = false;
        const DISPLAY: bool = false;
        const CLONE: bool = false;
    }
    impl<T> Fallback for Probe<T> {}
    #[allow(dead_code)]
    impl<T: serde::Serialize> Probe<T> {
        const SERIALIZE: bool = true;
    }
    #[allow(dead_code)]
    impl<T: std::fmt::Display> Probe<T> {
        const DISPLAY: bool = true;
    }
    #[allow(dead_code)]
    impl<T: Clone> Probe<T> {
        const CLONE: bool = true;
    }
    const { assert!(!<Probe<SecretValue>>::SERIALIZE, "SecretValue IS SERIALIZE") };
    const { assert!(!<Probe<SecretValue>>::DISPLAY, "SecretValue IS DISPLAY") };
    const { assert!(!<Probe<SecretValue>>::CLONE, "SecretValue IS CLONE") };
    // The probe itself sees each trait where it is there.
    const { assert!(<Probe<String>>::SERIALIZE && <Probe<String>>::DISPLAY && <Probe<String>>::CLONE) };
    let v = SecretValue::new(VALUE);
    assert!(
        !format!("{v:?}").contains(VALUE),
        "SecretValue's Debug prints the value"
    );
}
