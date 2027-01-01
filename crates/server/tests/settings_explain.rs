//! `GET /v1/settings/explain` over HTTP (ADR 029 item 7): each tenant key's value per level (platform, pack,
//! targeted, tenant), its ceiling and bounds, how many org units override it, and its console presentation (group,
//! help, risk, order) in the caller's locale; the same access as `GET /v1/settings` (a tutor's and a parent's answer
//! is the GET's 403); and a secret key never carries a value at any level. Cross-tenant and no-action probes of this
//! route run with every `Settings` route of `routes.yaml` in `tests/settings.rs`.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, app};
use tower::ServiceExt;

const PATH: &str = "/v1/settings/explain";
/// Marked secret in this test's pack, with a tenant value whose text must never reach an answer.
const SECRET_KEY: &str = "tenant.week_starts_on";
const SECRET_VALUE: &str = "saturday";

/// The tutoring pack with one targeted pack value (`occurrence.late_alert_minutes` for remote sessions) and
/// `tenant.week_starts_on` declared secret.
fn pack() -> &'static manifest::Manifest {
    let edits = [
        (
            "packs/core/config-registry.yaml",
            "    label: config.occurrence.late_alert_minutes",
            "    label: config.occurrence.late_alert_minutes\n    targets: [mode]",
        ),
        (
            "packs/core/config-registry.yaml",
            "    label: config.tenant.week_starts_on",
            "    label: config.tenant.week_starts_on\n    secret: true",
        ),
        (
            "packs/tutoring/config.yaml",
            "  test_api.roles: [test_admin]\n",
            "  test_api.roles: [test_admin]\ntargeted:\n  \
             - { key: occurrence.late_alert_minutes, applies_when: { mode: remote }, value: 3 }\n",
        ),
    ];
    let owned: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| {
            let mut t = t.to_string();
            for (path, from, to) in &edits {
                if p == path {
                    assert!(t.contains(from), "{path} lost {from:?}");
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

struct W {
    db: TestDb,
    s: Arc<AppState>,
}

/// A tenant with a network and one site under it, a coordinator (the pack's admin role) over the network, a tutor
/// and a parent.
struct T {
    site: Uuid,
    boss: RequestCtx,
    admin: String,
    tutor: String,
    parent: String,
}

impl W {
    async fn call(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (u16, J) {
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
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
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
            ("tutor", vec![]),
            ("parent", vec![]),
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
            site,
            boss: RequestCtx::user(tenant, actors[0]),
            admin: tok(actors[0]),
            tutor: tok(actors[1]),
            parent: tok(actors[2]),
        }
    }
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = pack();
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
    Some(W { db, s })
}

fn item(d: &J, key: &str) -> J {
    d["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no items: {d}"))
        .iter()
        .find(|i| i["key"] == key)
        .unwrap_or_else(|| panic!("no item {key}: {d}"))
        .clone()
}

#[tokio::test]
async fn explain_answers_every_level_the_ceiling_the_overrides_and_the_presentation() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    // A tenant value of a ceiling key and one org unit's own value.
    let (st, d) = w
        .call(
            "PATCH",
            "/v1/settings",
            &t.admin,
            Some(json!({ "version": 0, "values": { "series.retro_edit_days": 3 } })),
        )
        .await;
    assert_eq!(st, 200, "{d}");
    w.s.kernel
        .set_org_unit_setting(&t.boss, "series.retro_edit_days", t.site, json!(2))
        .await
        .unwrap();

    let (st, d) = w.call("GET", PATH, &t.admin, None).await;
    assert_eq!(st, 200, "{d}");
    assert_eq!(d["version"], json!(1));
    // Same keys, same order, same effective values as the settings document.
    let (_, doc) = w.call("GET", "/v1/settings", &t.admin, None).await;
    let pairs = |d: &J| -> Vec<(J, J, J)> {
        d["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| (i["key"].clone(), i["value"].clone(), i["source"].clone()))
            .collect()
    };
    assert_eq!(pairs(&d), pairs(&doc), "explain and the document disagree");

    let retro = item(&d, "series.retro_edit_days");
    assert_eq!(
        (
            &retro["value"],
            &retro["source"],
            &retro["levels"]["tenant"],
            &retro["ceiling"],
            &retro["org_unit_overrides"],
        ),
        (&json!(3), &json!("tenant"), &json!(3), &json!(7), &json!(1)),
        "{retro}"
    );
    assert_eq!((&retro["min"], &retro["max"]), (&json!(0), &json!(7)));
    assert_eq!(retro["group"]["id"], json!("sessions"));

    let late = item(&d, "occurrence.late_alert_minutes");
    assert_eq!(
        (
            &late["levels"]["pack"],
            &late["levels"]["targeted"],
            &late["levels"]["tenant"]
        ),
        (
            &json!(5),
            &json!([{ "when": { "mode": "remote" }, "value": 3 }]),
            &J::Null
        ),
        "{late}"
    );
    assert_eq!(
        (&late["source"], &late["ceiling"]),
        (&json!("pack"), &J::Null)
    );

    let zone = item(&d, "tenant.time_zone");
    assert_eq!(
        (&zone["group"]["id"], &zone["risk"], &zone["can_edit"]),
        (&json!("organisation"), &json!("high"), &json!(true)),
        "{zone}"
    );
    assert!(
        zone["help"].as_str().unwrap().starts_with("Local times"),
        "{zone}"
    );
    let (_, fr) = w
        .call("GET", &format!("{PATH}?locale=fr"), &t.admin, None)
        .await;
    let zone_fr = item(&fr, "tenant.time_zone");
    assert!(
        zone_fr["help"]
            .as_str()
            .unwrap()
            .starts_with("Les heures locales"),
        "{zone_fr}"
    );
    assert_eq!(zone_fr["group"]["label"], json!("Organisation"));

    // The registry's words (bo-ux-registry-words): level, the sentence with its slot, the effect and search words,
    // in the reader's language; a key without them answers null.
    assert_eq!(
        (&zone["level"], &zone["sentence"], &zone_fr["sentence"]),
        (
            &json!("simple"),
            &json!("Times are read in the {value} time zone."),
            &json!("Les heures sont lues dans le fuseau {value}.")
        ),
        "REGISTRY SENTENCE NOT ANSWERED: {zone}"
    );
    assert!(
        zone["effect"]
            .as_str()
            .is_some_and(|e| e.starts_with("With Europe/Paris")),
        "{zone}"
    );
    assert_eq!(
        zone_fr["words"],
        json!(["fuseau horaire", "heure locale", "horloge", "heure"]),
        "REGISTRY WORDS NOT A LIST: {zone_fr}"
    );
    let edge_read = item(&d, "edge.read_per_minute");
    assert_eq!(
        (
            &edge_read["level"],
            &edge_read["sentence"],
            &edge_read["words"]
        ),
        (&json!("advanced"), &J::Null, &J::Null),
        "{edge_read}"
    );
}

#[tokio::test]
async fn explain_has_the_settings_access() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    for tok in [&t.tutor, &t.parent] {
        let got = w.call("GET", PATH, tok, None).await;
        assert_eq!(got.0, 403, "{}", got.1);
        assert_eq!(
            got,
            w.call("GET", "/v1/settings", tok, None).await,
            "explain answers like the settings document"
        );
    }
}

#[tokio::test]
async fn explain_never_answers_a_secret_value() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    // A secret key's tenant value is set only in the secret store now (ADR 034): the settings write refuses it.
    let (st, d) = w
        .call(
            "PATCH",
            "/v1/settings",
            &t.admin,
            Some(json!({ "version": 0, "values": { SECRET_KEY: SECRET_VALUE } })),
        )
        .await;
    assert_eq!(
        (st, &d["code"]),
        (422, &json!("settings.secret_key")),
        "{d}"
    );
    // A row written before that (or by hand) is still never answered: it is put there directly.
    w.db.exec(&format!(
        "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', '{SECRET_KEY}', '\"{SECRET_VALUE}\"')",
        t.boss.tenant.0,
        Uuid::new_v4()
    ))
    .await;
    // And a group value of it (ADR 011 groups): nothing at load stops a secret key from taking groups, so one can be
    // stored; explain still never answers it, nor the group.
    w.db.exec(&format!(
        "INSERT INTO config_groups (tenant_id, id, name, label, conditions) \
         VALUES ('{t}', '{}', 'distance', 'Remote', '{{\"mode\": [\"remote\"]}}'); \
         INSERT INTO config_group_values (tenant_id, id, group_name, key, value) \
         VALUES ('{t}', '{}', 'distance', '{SECRET_KEY}', '\"{SECRET_VALUE}\"')",
        Uuid::new_v4(),
        Uuid::new_v4(),
        t = t.boss.tenant.0,
    ))
    .await;
    let (st, d) = w.call("GET", PATH, &t.admin, None).await;
    assert_eq!(st, 200, "{d}");
    let x = item(&d, SECRET_KEY);
    assert_eq!(
        x["levels"]["groups"],
        json!([]),
        "SECRET GROUP VALUE ANSWERED by explain: {x}"
    );
    // The read for one record (ADR 011) never answers it either, though a read would find the stored value.
    let learner = Uuid::new_v4();
    w.db.exec(&format!(
        "INSERT INTO learners (tenant_id, id, site_id, first_name, last_name, level, status, mode) \
         VALUES ('{}', '{learner}', '{}', 'Ada', 'Brook', 'high', 'active', 'remote')",
        t.boss.tenant.0, t.site
    ))
    .await;
    let path = format!("{PATH}?entity=learners&id={learner}");
    let (st, d) = w.call("GET", &path, &t.admin, None).await;
    assert_eq!(st, 200, "{d}");
    assert_eq!(
        item(&d, SECRET_KEY)["in_record"],
        J::Null,
        "SECRET VALUE READ FOR A RECORD by explain: {d}"
    );
    assert_eq!(x["secret"], json!(true));
    assert_eq!(x["source"], json!("tenant"), "the level stays told");
    let values = [
        &x["value"],
        &x["default"],
        &x["ceiling"],
        &x["levels"]["platform"],
        &x["levels"]["pack"],
        &x["levels"]["tenant"],
    ];
    assert!(
        values.iter().all(|v| v.is_null()) && x["levels"]["targeted"] == json!([]),
        "SECRET VALUE ANSWERED by explain: {x}"
    );
    // Allowed values and the registry's fixed texts (help, sentence, effect, words: written in the pack, they may
    // name an example value) are the key's declared shape, not its value: everything else of the item is searched.
    let mut rest = x.clone();
    for k in ["options", "help", "sentence", "effect", "words"] {
        rest[k] = J::Null;
    }
    let rest = rest.to_string();
    assert!(
        !rest.contains(SECRET_VALUE) && !rest.contains("monday"),
        "SECRET TEXT IN EXPLAIN ITEM: {rest}"
    );
}

/// ADR 011 groups (26 Dec): a group published through the draft routes shows in its tenant's explain answer, under
/// `levels.groups`, with its label, conditions and value; another tenant's answer shows none of it.
#[tokio::test]
async fn explain_shows_the_agencys_groups_and_never_another_tenants() {
    let Some(w) = world().await else { return };
    let (t, other) = (w.tenant().await, w.tenant().await);
    let late = "occurrence.late_alert_minutes";
    let draft = json!({ "base_version": 0, "changes": {
        "group:distance": { "label": "Remote", "when": { "mode": ["remote"] } },
        format!("group:distance:{late}"): 4,
    } });
    let (st, d) = w
        .call("PUT", "/v1/settings/draft", &t.admin, Some(draft))
        .await;
    assert_eq!(st, 200, "{d}");
    let reason = json!({ "reason": "remote sessions" });
    let (st, d) = w
        .call("POST", "/v1/settings/draft/publish", &t.admin, Some(reason))
        .await;
    assert_eq!(st, 200, "{d}");
    let (st, d) = w.call("GET", PATH, &t.admin, None).await;
    assert_eq!(st, 200, "{d}");
    let x = item(&d, late);
    assert_eq!(
        x["levels"]["groups"],
        json!([{ "group": "distance", "label": "Remote", "when": { "mode": ["remote"] }, "value": 4 }]),
        "THE GROUP WAS NOT SHOWN"
    );
    assert_eq!(
        (&x["ambiguous"], &x["units_gone"]),
        (&json!([]), &json!([]))
    );
    assert_eq!(x["safety"], J::Null);
    let (_, d) = w.call("GET", PATH, &other.admin, None).await;
    assert_eq!(
        item(&d, late)["levels"]["groups"],
        json!([]),
        "ANOTHER TENANT'S GROUP WAS SHOWN"
    );
}
