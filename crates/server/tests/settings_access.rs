//! `GET /v1/settings/access` and `/v1/settings/access/check` over HTTP (bo-roles-access): what each role may do on
//! each entity type, as clauses and a sentence in the caller's locale, read from the tenant's live policy set (the
//! pack's until the tenant publishes its own); the same access as `GET /v1/settings`. A check is about a role and
//! never reads a record, so it cannot tell whether one exists. Cross-tenant and no-action probes of these routes run
//! with every `Settings` route of `routes.yaml` in `tests/settings.rs`.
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

const PATH: &str = "/v1/settings/access";
const CHECK: &str = "/v1/settings/access/check";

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
    async fn get(&self, path: &str, tok: &str) -> (u16, J) {
        let req = Request::builder()
            .method("GET")
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .body(Body::empty())
            .unwrap();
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
            self.db.bootstrap_member(tenant, a, net, role, &scope).await;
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
    Some(W { db, s })
}

fn item(d: &J, role: &str, entity: &str, action: &str) -> J {
    d["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no items: {d}"))
        .iter()
        .find(|i| i["role"] == role && i["entity"] == entity && i["action"] == action)
        .unwrap_or_else(|| panic!("no item {role} {entity} {action}: {d}"))
        .clone()
}

fn check(role: &str, entity: &str, action: &str) -> String {
    format!("{CHECK}?role={role}&entity={entity}&action={action}")
}

#[tokio::test]
async fn the_access_page_words_what_each_role_may_do() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let (st, d) = w.get(PATH, &t.admin).await;
    assert_eq!(st, 200, "{d}");
    // The tutoring pack's `access.role_order` (packs/tutoring/config.yaml), lowest first.
    assert_eq!(
        d["roles"],
        json!([
            "learner",
            "parent",
            "tutor",
            "referent",
            "remote_coordinator",
            "coordinator",
            "manager"
        ]),
        "the roles of access.role_order"
    );
    for e in ["Occurrence", "Report", "Membership"] {
        assert!(
            d["entities"].as_array().unwrap().iter().any(|x| x == e),
            "{e} is listed: {}",
            d["entities"]
        );
    }
    // `coordinator-scope`: a coordinator sees the occurrences of the sites under the units they manage. The tenant
    // check is not a clause (every row a tenant reads is its own).
    let x = item(&d, "coordinator", "Occurrence", "view");
    assert_eq!(x["decision"], "when", "{x}");
    assert_eq!(
        x["when"],
        json!([[{ "kind": "in_scope", "field": "site_id" }]]),
        "{x}"
    );
    assert_eq!(
        x["sentence"], "When its site is in the org units they manage as Coordinator",
        "A SENTENCE NAMES A ROLE BY ITS SYSTEM NAME: {x}"
    );
    // A forbid rule is an exception, a negated comparison its opposite, and a time rule reads "now".
    let tutor = item(&d, "tutor", "Occurrence", "view");
    let said = tutor["sentence"].as_str().unwrap();
    assert!(said.starts_with("When "), "{said}");
    assert!(said.contains("its provider is themselves"), "{said}");
    assert!(said.contains(", or "), "{said}");
    assert!(said.contains("its ends at is at least now"), "{said}");
    // a compared value of a field with value labels goes by its label, never its system name
    assert!(
        said.contains("its kind is not Field event") && !said.contains("field_event"),
        "A VALUE IS SAID BY ITS SYSTEM NAME: {said}"
    );
    // a value of the lifecycle field goes by its state's label
    assert!(
        said.contains("its status is Archived"),
        "A STATE IS SAID BY ITS SYSTEM NAME: {said}"
    );
    assert!(
        said.ends_with(", except when its status is Archived"),
        "A FORBID RULE IS NOT WORDED AS AN EXCEPTION: {said}"
    );
    let own = item(&d, "parent", "Individual", "view");
    assert!(
        own["sentence"]
            .as_str()
            .unwrap()
            .contains("its status is not Archived"),
        "{own}"
    );
    // A role no rule names is refused everything.
    let n = item(&d, "learner", "Membership", "create");
    assert_eq!(n["decision"], "never", "{n}");
    assert_eq!(n["sentence"], "Never", "{n}");
    // The caller's locale words it; the clauses are the same.
    let (_, fr) = w.get(&format!("{PATH}?locale=fr"), &t.admin).await;
    let y = item(&fr, "coordinator", "Occurrence", "view");
    assert_eq!(y["when"], x["when"]);
    assert_eq!(
        y["sentence"], "Quand son champ site est dans les unités qu'il gère comme Coordinateur",
        "{y}"
    );
}

#[tokio::test]
async fn the_check_answers_one_role_entity_and_action_like_the_page() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let (_, d) = w.get(PATH, &t.admin).await;
    for (role, entity, action) in [
        ("coordinator", "Occurrence", "view"),
        ("parent", "Occurrence", "view"),
        ("learner", "Membership", "create"),
    ] {
        let (st, x) = w.get(&check(role, entity, action), &t.admin).await;
        assert_eq!(st, 200, "{x}");
        assert_eq!(
            x,
            item(&d, role, entity, action),
            "{role} {entity} {action}"
        );
    }
    // Filters narrow the page the same way.
    let (_, one) = w
        .get(&format!("{PATH}?role=tutor&entity=Report"), &t.admin)
        .await;
    let items = one["items"].as_array().unwrap();
    assert!(!items.is_empty());
    assert!(
        items
            .iter()
            .all(|i| i["role"] == "tutor" && i["entity"] == "Report"),
        "{one}"
    );
    // An unknown name is refused, never answered as `never`.
    for (path, what) in [
        (check("nobody", "Occurrence", "view"), "role"),
        (check("coordinator", "Nothing", "view"), "entity"),
        (check("coordinator", "Occurrence", "fly"), "action"),
    ] {
        let (st, p) = w.get(&path, &t.admin).await;
        assert_eq!(st, 422, "AN UNKNOWN NAME WAS ANSWERED: {p}");
        assert_eq!(p["code"], "access.unknown_name", "{p}");
        assert_eq!(p["params"]["what"], what, "{p}");
    }
    let (st, p) = w
        .get(
            &format!("{CHECK}?role=coordinator&entity=Occurrence"),
            &t.admin,
        )
        .await;
    assert_eq!(st, 422, "{p}");
    assert_eq!(p["code"], "field.missing", "{p}");
}

#[tokio::test]
async fn the_page_reads_the_tenant_published_policies() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let (_, before) = w.get(&check("tutor", "Series", "view"), &t.admin).await;
    assert_ne!(before["decision"], "always", "{before}");
    // The tenant publishes its own set: it replaces the pack's for this tenant.
    let src = r#"
@id("tenant-tutor-series")
permit (principal in Role::"tutor", action == Action::"view", resource is Series)
when { resource.tenant == principal.tenant };

@id("tenant-coordinator-settings")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit"], resource is Settings)
when { resource.tenant == principal.tenant };
"#;
    w.s.kernel
        .publish_policies(&t.boss, src)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let (st, after) = w.get(&check("tutor", "Series", "view"), &t.admin).await;
    assert_eq!(st, 200, "{after}");
    assert_eq!(
        after["decision"], "always",
        "THE PAGE DID NOT READ THE TENANT'S PUBLISHED POLICIES: {after}"
    );
    assert_eq!(after["sentence"], "Always, on every record of the agency");
    let (_, gone) = w
        .get(&check("coordinator", "Occurrence", "view"), &t.admin)
        .await;
    assert_eq!(
        gone["decision"], "never",
        "the pack's rule no longer applies: {gone}"
    );
}

#[tokio::test]
async fn the_access_page_has_the_settings_access() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    for tok in [&t.tutor, &t.parent] {
        let settings = w.get("/v1/settings", tok).await;
        assert_eq!(settings.0, 403, "{}", settings.1);
        for path in [PATH.to_string(), check("tutor", "Series", "view")] {
            assert_eq!(
                w.get(&path, tok).await,
                settings,
                "{path}: NOT THE SETTINGS DOCUMENT'S 403"
            );
        }
    }
}

/// k-access-labels: beside each system name a plain label in the reader's language, from the pack's and the core's
/// texts; a name without one answers `null` and is listed, never worded by the edge. Labels only: without them the
/// answer is the same item for item, and the roles without the page are refused as before.
#[tokio::test]
async fn each_role_entity_and_action_has_its_plain_label() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let (_, en) = w.get(PATH, &t.admin).await;
    let (_, fr) = w.get(&format!("{PATH}?locale=fr"), &t.admin).await;
    assert_ne!(
        fr["labels"]["actions"], en["labels"]["actions"],
        "THE LABELS ARE NOT IN THE READER'S LANGUAGE"
    );
    for (d, coordinator, occurrence, view) in [
        (&en, "Coordinator", "Session", "See"),
        (&fr, "Coordinateur", "Séance", "Voir"),
    ] {
        assert_eq!(
            d["labels"]["roles"]["coordinator"], coordinator,
            "A ROLE IS NOT NAMED BY ITS VALUE LABEL: {}",
            d["labels"]
        );
        assert_eq!(
            d["labels"]["entities"]["Occurrence"], occurrence,
            "{}",
            d["labels"]
        );
        assert_eq!(d["labels"]["actions"]["view"], view, "{}", d["labels"]);
        // every name listed has its entry, and the unlabelled ones are exactly the null entries
        let mut nulls = vec![];
        for (one, many) in [
            ("role", "roles"),
            ("entity", "entities"),
            ("action", "actions"),
        ] {
            let names: Vec<&str> = d[many]
                .as_array()
                .unwrap()
                .iter()
                .map(|n| n.as_str().unwrap())
                .collect();
            let labels = d["labels"][many].as_object().unwrap();
            assert_eq!(
                labels.keys().map(String::as_str).collect::<Vec<_>>().len(),
                names.len(),
                "{many}"
            );
            for n in names {
                let l = &labels[n];
                assert!(
                    l.is_null() || l.as_str().is_some_and(|x| !x.is_empty()),
                    "{one} {n}: {l}"
                );
                if l.is_null() {
                    nulls.push(format!("{one}:{n}"));
                }
            }
        }
        assert_eq!(
            d["unlabelled"],
            json!(nulls),
            "THE UNLABELLED NAMES ARE NOT THE ONES WITHOUT A LABEL"
        );
        // each item carries the labels of its three names
        for i in d["items"].as_array().unwrap() {
            let r = i["role"].as_str().unwrap();
            let e = i["entity"].as_str().unwrap();
            let a = i["action"].as_str().unwrap();
            assert_eq!(
                i["labels"],
                json!({
                    "role": d["labels"]["roles"][r],
                    "entity": d["labels"]["entities"][e],
                    "action": d["labels"]["actions"][a],
                }),
                "{i}"
            );
        }
    }
    // The core words every action; the check carries the same labels as the page.
    assert!(
        en["unlabelled"]
            .as_array()
            .unwrap()
            .iter()
            .all(|n| !n.as_str().unwrap().starts_with("action:")),
        "{}",
        en["unlabelled"]
    );
    let (_, x) = w
        .get(
            &format!("{}&locale=fr", check("coordinator", "Occurrence", "view")),
            &t.admin,
        )
        .await;
    assert_eq!(
        x["labels"],
        json!({ "role": "Coordinateur", "entity": "Séance", "action": "Voir" }),
        "{x}"
    );
    // Labels only: the items are the same with the labels taken off, whatever the language.
    let bare = |d: &J| -> Vec<J> {
        d["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| {
                let mut i = i.clone();
                let o = i.as_object_mut().unwrap();
                assert!(o.remove("labels").is_some(), "an item without labels");
                o.remove("sentence");
                i
            })
            .collect()
    };
    assert_eq!(bare(&en), bare(&fr), "THE LABELS CHANGED AN ITEM");
    // ...and nobody reads more than before: a tutor and a parent are refused the page and the check.
    for tok in [&t.tutor, &t.parent] {
        for path in [
            format!("{PATH}?locale=fr"),
            check("coordinator", "Occurrence", "view"),
        ] {
            let (st, p) = w.get(&path, tok).await;
            assert_eq!(st, 403, "{path}: {p}");
            assert!(p.get("labels").is_none(), "A REFUSAL CARRIES LABELS: {p}");
        }
    }
}

/// The check is about a role, never about a record: naming an existing record (the site, an org unit) answers
/// exactly like naming one that does not exist, for a reader with the page and for one without it.
#[tokio::test]
async fn a_check_never_tells_whether_a_record_exists() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let base = check("tutor", "OrgUnitRecord", "view");
    for tok in [&t.admin, &t.tutor] {
        let plain = w.get(&base, tok).await;
        for id in [t.site, Uuid::new_v4()] {
            assert_eq!(
                w.get(&format!("{base}&id={id}"), tok).await,
                plain,
                "A CHECK NAMING A RECORD ANSWERED DIFFERENTLY"
            );
        }
    }
}

#[test]
fn a_name_without_a_source_answers_null_and_is_listed() {
    use server::settings_access::{Named, unlabelled};
    let m = manifest::tutoring();
    // no source: never a made-up word
    assert_eq!(
        Named::Role.key(m, "nobody"),
        None,
        "A ROLE WITHOUT A LABEL GOT ONE"
    );
    assert_eq!(
        Named::Entity.key(m, "Nothing"),
        None,
        "AN ENTITY WITHOUT A BLUEPRINT GOT A LABEL"
    );
    assert_eq!(
        Named::Action.key(m, "fly"),
        None,
        "AN ACTION WITHOUT WORDS GOT ONE"
    );
    assert_eq!(
        Named::Entity.key(m, "Occurrence").as_deref(),
        Some("entity.occurrence")
    );
    let labels = json!({
        "roles": { "tutor": "Tutor", "nobody": null },
        "entities": { "Occurrence": "Session" },
        "actions": { "view": "See", "fly": null },
    });
    assert_eq!(
        unlabelled(&labels),
        ["role:nobody", "action:fly"],
        "THE UNLABELLED LIST IS WRONG"
    );
}

#[test]
fn every_language_names_every_action() {
    let m = manifest::tutoring();
    for a in kernel::access::ACTIONS {
        let key = format!("access.action.{a}");
        let en = m.label_in(&key, None);
        assert!(en.is_some(), "{key} has no English wording");
        for lang in m.languages().into_iter().filter(|l| *l != "en") {
            assert_ne!(
                m.label_in(&key, Some(lang)),
                en,
                "{key} has no {lang} wording"
            );
        }
    }
}

#[test]
fn every_language_words_every_clause() {
    let m = manifest::tutoring();
    for key in server::settings_access::WORDING {
        let en = m.label_in(key, None);
        assert!(en.is_some(), "{key} has no English wording");
        for lang in m.languages().into_iter().filter(|l| *l != "en") {
            assert_ne!(
                m.label_in(key, Some(lang)),
                en,
                "{key} has no {lang} wording (it falls back to English)"
            );
        }
    }
}
