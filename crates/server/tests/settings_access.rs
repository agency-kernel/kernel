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

    async fn post(&self, path: &str, tok: &str, body: J) -> (u16, J) {
        let req = Request::builder()
            .method("POST")
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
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

/// k-policy-overlay (ADR 004): one structured grant.
fn grant(
    effect: &str,
    role: &str,
    action: &str,
    entity: &str,
    reach: &str,
) -> kernel::policy_overlay::Grant {
    serde_json::from_value(
        json!({"effect": effect, "role": role, "action": action, "entity": entity, "reach": reach}),
    )
    .unwrap()
}

/// The code a refused publish answers with; `wall` names what was let through otherwise.
fn refusal(r: Result<i64, kernel_api::PortError>, wall: &str) -> (String, J) {
    match r {
        Err(kernel_api::PortError::Refused(r)) => (r.code.to_string(), json!(r.params)),
        other => panic!("{wall} PUBLISHED: {other:?}"),
    }
}

/// An overlay adds to the pack's set: the tenant gains its grant and keeps every pack rule (so a pack fix reaches it,
/// where a published whole set would have replaced them); a forbid narrows; another tenant is unchanged.
#[tokio::test]
async fn an_overlay_adds_to_the_pack_set_for_its_tenant_only() {
    let Some(w) = world().await else { return };
    let (t, other) = (w.tenant().await, w.tenant().await);
    let decision = async |t: &T, role: &str, entity: &str, action: &str| {
        let (st, d) = w.get(&check(role, entity, action), &t.admin).await;
        match st {
            200 => d["decision"].as_str().unwrap_or_default().to_string(),
            _ => format!("status {st}: {d}"),
        }
    };
    assert_ne!(decision(&t, "tutor", "SchoolClass", "view").await, "always");
    let kept = decision(&t, "coordinator", "Occurrence", "view").await;
    assert_ne!(kept, "never");
    let all = [grant("permit", "tutor", "view", "SchoolClass", "all")];
    w.s.kernel
        .publish_overlay(&t.boss, &all, "test")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        decision(&t, "coordinator", "Occurrence", "view").await,
        kept,
        "THE OVERLAY REPLACED THE PACK'S RULES"
    );
    assert_eq!(
        decision(&t, "tutor", "SchoolClass", "view").await,
        "always",
        "THE OVERLAY'S GRANT DID NOT APPLY"
    );
    assert_ne!(
        decision(&other, "tutor", "SchoolClass", "view").await,
        "always",
        "ANOTHER TENANT GOT THE GRANT"
    );
    let unit = [grant("permit", "tutor", "view", "SchoolClass", "unit")];
    w.s.kernel
        .publish_overlay(&t.boss, &unit, "test")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let d = decision(&t, "tutor", "SchoolClass", "view").await;
    assert!(
        d != "always" && d != "never",
        "A UNIT GRANT REACHED THE WHOLE AGENCY: {d}"
    );
    // A forbid narrows: the coordinator's answer changes (Cedar keeps it as a condition, so not `never`).
    let whole = async || {
        w.get(&check("coordinator", "Occurrence", "view"), &t.admin)
            .await
            .1
    };
    let before = whole().await;
    let no = [grant("forbid", "coordinator", "view", "Occurrence", "all")];
    w.s.kernel
        .publish_overlay(&t.boss, &no, "test")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_ne!(whole().await, before, "THE FORBID DID NOT NARROW");
}

/// A grant is refused by name, the place of the grant given: a kernel-granted action, a role people do not hold (a
/// module's own role included), a name that is no word (it could carry Cedar), a unit reach on a type in no unit, a
/// union the schema refuses. Who publishes: crates/kernel/src/tests/policy_overlay.rs.
#[tokio::test]
async fn an_overlay_grant_is_refused_by_name() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let k = &w.s.kernel;
    for a in kernel::policy_overlay::KERNEL_ACTIONS {
        let ok = grant("permit", "tutor", "view", "SchoolClass", "all");
        let r = k
            .publish_overlay(
                &t.boss,
                &[ok, grant("permit", "tutor", a, "Learner", "all")],
                "test",
            )
            .await;
        let (code, p) = refusal(r, "A KERNEL ACTION");
        assert_eq!(code, "access.overlay_kernel_action", "{a}");
        assert_eq!(p["grant"], "1", "{p}");
    }
    let injected =
        "Series, action == Action::\"edit\", resource is Series) when { true }; permit (principal";
    for (g, what) in [
        (
            grant("permit", "nobody", "view", "Series", "all"),
            "AN UNKNOWN ROLE",
        ),
        (
            grant("permit", "system_flow", "view", "Series", "all"),
            "A MODULE'S ROLE",
        ),
        (
            grant("permit", "tutor", "view", injected, "all"),
            "CEDAR IN A NAME",
        ),
        (
            grant("permit", "tutor", "view\")", "Series", "all"),
            "CEDAR IN AN ACTION",
        ),
    ] {
        let (code, _) = refusal(k.publish_overlay(&t.boss, &[g], "test").await, what);
        assert_eq!(
            code, "access.overlay_unknown_name",
            "{what} REFUSED FOR ANOTHER REASON"
        );
    }
    let (code, _) = refusal(
        k.publish_overlay(
            &t.boss,
            &[grant("permit", "tutor", "view", "Settings", "unit")],
            "test",
        )
        .await,
        "A UNIT REACH ON A TYPE IN NO UNIT",
    );
    assert_eq!(code, "access.overlay_no_unit");
    let (code, _) = refusal(
        k.publish_overlay(
            &t.boss,
            &[grant("permit", "tutor", "fly", "Series", "all")],
            "test",
        )
        .await,
        "AN UNCHECKED UNION",
    );
    assert_eq!(
        code, "access.policy_invalid",
        "an action the schema does not have"
    );
    // Beyond what the pack offers: records nobody may be given, a role or an action its records do not list, and a
    // wider reach. The same words as a forbid only take away, so they pass.
    let ok = grant("permit", "coordinator", "edit", "SchoolClass", "unit");
    for (role, action, entity, reach) in [
        ("tutor", "view", "Individual", "unit"),
        ("tutor", "view", "SpecialNeed", "all"),
        ("learner", "view", "SchoolClass", "unit"),
        ("tutor", "edit", "SchoolClass", "unit"),
        ("coordinator", "edit", "SchoolClass", "all"),
        ("coordinator", "view", "SchoolClass", "all"),
    ] {
        let beyond = grant("permit", role, action, entity, reach);
        let (code, p) = refusal(
            k.publish_overlay(&t.boss, &[ok.clone(), beyond], "test")
                .await,
            &format!("BEYOND THE OFFER: {role} {action} {entity} {reach}"),
        );
        assert_eq!(
            (code.as_str(), &p["grant"]),
            ("access.overlay_not_offered", &json!("1"))
        );
    }
    // The whole list, so a new row is a decision and never a slip: nobody's own records, and no role that is not staff
    // but a tutor's sight of classes and rooms.
    let offers = &manifest::tutoring().offers;
    let given: std::collections::BTreeSet<_> = offers.iter().map(|o| o.records.as_str()).collect();
    assert_eq!(
        given.into_iter().collect::<Vec<_>>(),
        [
            "Classroom",
            "MediaItem",
            "OrgUnitRecord",
            "Partner",
            "Period",
            "Programme",
            "QuizQuestion",
            "RefItem",
            "SchoolClass",
            "ServiceType",
            "SiteContact",
            "SiteProfile",
        ],
        "RECORDS AN AGENCY MAY GIVE AWAY"
    );
    let staff = ["coordinator", "remote_coordinator", "referent"];
    for o in offers {
        let seen = ["Classroom", "SchoolClass"].contains(&o.records.as_str())
            && o.actions == [manifest::grants::Act::View]
            && o.roles == ["tutor"];
        let theirs = o.roles.iter().all(|r| staff.contains(&r.as_str()));
        assert!(seen || theirs, "OFFERED TO MORE THAN STAFF: {o:?}");
    }
    let less = grant("forbid", "learner", "view", "Individual", "all");
    k.publish_overlay(&t.boss, &[ok, less], "test")
        .await
        .unwrap_or_else(|e| panic!("A FORBID ASKED FOR AN OFFER: {e}"));
}

/// A union that no longer holds (here a stored grant this pack cannot compile) refuses the tenant's every request and
/// stays stored; its admin publishes the repair all the same, and an overlay that forbids settings edits does not
/// stop the next publish either (ADR 004 (b), (c)).
#[tokio::test]
async fn a_broken_overlay_refuses_its_tenant_and_its_admin_repairs_it() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let k = &w.s.kernel;
    let lock = [grant("forbid", "coordinator", "edit", "Settings", "all")];
    k.publish_overlay(&t.boss, &lock, "test")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    k.publish_overlay(&t.boss, &[], "test")
        .await
        .expect("A FORBID ON SETTINGS LOCKED THE REPAIR OUT");
    let tenant = t.boss.tenant.0;
    // Stored while the pack offered it, and no longer offered: refused where it is applied too.
    w.db.exec(&format!(
        "INSERT INTO access_policies (tenant_id, id, version, source, kind, grants) VALUES ('{tenant}', '{}', 98, '', \
         'add', '[{{\"effect\": \"permit\", \"role\": \"tutor\", \"action\": \"view\", \"entity\": \"Individual\", \"reach\": \"all\"}}]')",
        Uuid::new_v4()
    ))
    .await;
    let (st, b) = w.get("/v1/settings", &t.admin).await;
    assert_eq!(st, 403, "A GRANT NO LONGER OFFERED APPLIED: {b}");
    w.db.exec(&format!(
        "INSERT INTO access_policies (tenant_id, id, version, source, kind, grants) VALUES ('{tenant}', '{}', 99, '', \
         'add', '[{{\"effect\": \"permit\", \"role\": \"tutor\", \"action\": \"view\", \"entity\": \"Gone\", \"reach\": \"all\"}}]')",
        Uuid::new_v4()
    ))
    .await;
    let (st, b) = w
        .get(&check("tutor", "SchoolClass", "view"), &t.admin)
        .await;
    assert_eq!(st, 403, "A BROKEN UNION ANSWERED: {b}");
    let (st, b) = w.get("/v1/settings", &t.admin).await;
    assert_eq!(st, 403, "A BROKEN UNION ANSWERED: {b}");
    let kept =
        w.db.scalar(&format!(
            "SELECT count(*) FROM access_policies WHERE tenant_id = '{tenant}' AND version = 99"
        ))
        .await;
    assert_eq!(kept, 1, "THE OVERLAY WAS DROPPED");
    // every operation is judged on the pack's set: a broken union never hides its versions or locks a restore out
    let seen = k.overlay_versions(&t.boss).await;
    assert_eq!(seen.expect("A BROKEN UNION HID THE VERSIONS").len(), 4);
    // a restore goes through every check again: the broken version is not brought back
    let back = k.restore_overlay(&t.boss, 99, "test").await;
    assert!(back.is_err(), "A RESTORE SKIPPED THE CHECK: {back:?}");
    let back = k.restore_overlay(&t.boss, 98, "test").await;
    let (code, _) = refusal(back, "A RESTORE GAVE WHAT IS NOT OFFERED");
    assert_eq!(code, "access.overlay_not_offered");
    let v = k.restore_overlay(&t.boss, 2, "test").await;
    assert_eq!(v.expect("A BROKEN UNION REFUSED THE RESTORE"), 100);
    // broken again: the restore made the union sound, and the publish below is the repair (review round 2)
    w.db.exec(&format!(
        "INSERT INTO access_policies (tenant_id, id, version, source, kind, grants) SELECT tenant_id, '{}', 101, source, \
         kind, grants FROM access_policies WHERE tenant_id = '{tenant}' AND version = 99",
        Uuid::new_v4()
    ))
    .await;
    let (st, b) = w.get("/v1/settings", &t.admin).await;
    assert_eq!(st, 403, "THE UNION IS NOT BROKEN AGAIN: {b}");
    let v = k
        .publish_overlay(&t.boss, &[], "test")
        .await
        .expect("THE REPAIR WAS REFUSED");
    assert_eq!(v, 102);
    let (st, b) = w
        .get(&check("tutor", "SchoolClass", "view"), &t.admin)
        .await;
    assert_eq!(st, 200, "{b}");
}

const OVERLAY: &str = "/v1/settings/access/overlay";

/// The overlay as config (ADR 004 branch 2): a publish over HTTP needs a reason and keeps it with who published; the
/// versions list them newest first; a restore publishes the old grants again as a new version naming it.
#[tokio::test]
async fn an_overlay_is_published_with_a_reason_and_restored_as_a_new_version() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let g = json!([{"effect": "permit", "role": "tutor", "action": "view", "entity": "SchoolClass", "reach": "all"}]);
    let (st, b) = w
        .post(
            &format!("{OVERLAY}/publish"),
            &t.admin,
            json!({"grants": g, "reason": "  "}),
        )
        .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (422, Some("config.reason_required")),
        "A PUBLISH WITHOUT A REASON: {b}"
    );
    let (st, b) = w
        .post(
            &format!("{OVERLAY}/publish"),
            &t.admin,
            json!({"grants": g}),
        )
        .await;
    assert_eq!(st, 422, "A PUBLISH WITHOUT A REASON FIELD: {b}");
    let (st, b) = w
        .post(
            &format!("{OVERLAY}/publish"),
            &t.admin,
            json!({"grants": g, "reason": "  tutors plan "}),
        )
        .await;
    assert_eq!((st, b["version"].as_i64()), (200, Some(1)), "{b}");
    let (st, b) = w
        .post(
            &format!("{OVERLAY}/publish"),
            &t.admin,
            json!({"grants": [], "reason": "undo"}),
        )
        .await;
    assert_eq!((st, b["version"].as_i64()), (200, Some(2)), "{b}");
    let (st, b) = w
        .post(
            &format!("{OVERLAY}/restore"),
            &t.admin,
            json!({"version": 1, "reason": "back"}),
        )
        .await;
    assert_eq!((st, b["version"].as_i64()), (200, Some(3)), "{b}");
    let (st, d) = w.get(OVERLAY, &t.admin).await;
    assert_eq!(st, 200, "{d}");
    let items = d["items"].as_array().unwrap();
    let seen: Vec<_> = items
        .iter()
        .map(|v| {
            (
                v["version"].as_i64(),
                v["reason"].as_str(),
                v["restored_from"].as_i64(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            (Some(3), Some("back"), Some(1)),
            (Some(2), Some("undo"), None),
            (Some(1), Some("tutors plan"), None)
        ],
        "THE VERSIONS LOST THEIR REASON OR ORDER"
    );
    assert_eq!(
        items[0]["grants"], g,
        "A RESTORE DID NOT BRING THE OLD GRANTS BACK"
    );
    assert_eq!(
        items[0]["published_by"].as_str(),
        Some(t.boss.actor.0.to_string().as_str())
    );
    let (st, b) = w
        .get(&check("tutor", "SchoolClass", "view"), &t.admin)
        .await;
    assert_eq!(
        (st, b["decision"].as_str()),
        (200, Some("always")),
        "THE RESTORED GRANT IS NOT LIVE: {b}"
    );
    let (st, b) = w
        .post(
            &format!("{OVERLAY}/restore"),
            &t.admin,
            json!({"version": 9, "reason": "x"}),
        )
        .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (404, Some("config.unknown_version")),
        "{b}"
    );
}

/// A whole-set row (written before the overlay) is listed but never restored: that copy would come back without the
/// pack's later fixes (ADR 004 "The existing rows").
#[tokio::test]
async fn a_whole_set_version_is_listed_and_never_restored() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let source = manifest::tutoring().policies.clone();
    w.s.kernel
        .publish_policies(&t.boss, &source)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let (st, d) = w.get(OVERLAY, &t.admin).await;
    assert_eq!(
        (st, d["items"][0]["kind"].as_str()),
        (200, Some("replace")),
        "{d}"
    );
    assert_eq!(d["items"][0]["grants"], J::Null);
    let (st, b) = w
        .post(
            &format!("{OVERLAY}/restore"),
            &t.admin,
            json!({"version": 1, "reason": "x"}),
        )
        .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (409, Some("access.overlay_restore_replace")),
        "A WHOLE-SET VERSION WAS RESTORED: {b}"
    );
}

/// An overlay holds at most `access.overlay_max_grants` grants; the writes are a tenant-wide admin's only, and no
/// tenant reads another's versions.
#[tokio::test]
async fn an_overlay_write_is_limited_and_walled() {
    let Some(w) = world().await else { return };
    let (t, other) = (w.tenant().await, w.tenant().await);
    let one = json!({"effect": "permit", "role": "tutor", "action": "view", "entity": "SchoolClass", "reach": "all"});
    let max = 50;
    let (st, b) = w
        .post(
            &format!("{OVERLAY}/publish"),
            &t.admin,
            json!({"grants": vec![one.clone(); max + 1], "reason": "x"}),
        )
        .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (422, Some("access.overlay_too_many")),
        "TOO MANY GRANTS PUBLISHED: {b}"
    );
    let (st, b) = w
        .post(
            &format!("{OVERLAY}/publish"),
            &t.admin,
            json!({"grants": vec![one.clone(); max], "reason": "x"}),
        )
        .await;
    assert_eq!(st, 200, "THE LIMIT ITSELF WAS REFUSED: {b}");
    let site_boss = ActorId(Uuid::new_v4());
    w.db.bootstrap_member(t.boss.tenant, site_boss, t.site, "coordinator", &[t.site])
        .await;
    let tok = w.s.auth.issue(t.boss.tenant, site_boss, 3600).unwrap();
    for who in [&tok, &t.tutor] {
        let (st, b) = w
            .post(
                &format!("{OVERLAY}/publish"),
                who,
                json!({"grants": [], "reason": "x"}),
            )
            .await;
        assert!(
            st == 403 || st == 422 && b["code"] == "access.not_admin",
            "A NON-ADMIN PUBLISHED: {st} {b}"
        );
        let (st, b) = w
            .post(
                &format!("{OVERLAY}/restore"),
                who,
                json!({"version": 1, "reason": "x"}),
            )
            .await;
        assert!(
            st == 403 || st == 422 && b["code"] == "access.not_admin",
            "A NON-ADMIN RESTORED: {st} {b}"
        );
        let missing = json!({"version": 99, "reason": "x"});
        let (st, b) = w.post(&format!("{OVERLAY}/restore"), who, missing).await;
        assert_eq!(st, 403, "A NON-ADMIN LEARNT WHICH VERSIONS EXIST: {b}");
    }
    let (st, d) = w.get(OVERLAY, &other.admin).await;
    assert_eq!(
        (st, d["items"].as_array().map(Vec::len)),
        (200, Some(0)),
        "ANOTHER TENANT'S VERSIONS SHOWED: {d}"
    );
}

/// Each publish and restore lands in the tenant's audit log with its reason (ADR 029 item 4); a body with a key the
/// route does not take is refused, not silently read; two publishes at once both land, one after the other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_overlay_write_is_audited_strict_and_serialised() {
    let Some(w) = world().await else { return };
    let t = w.tenant().await;
    let pub_ = format!("{OVERLAY}/publish");
    let (st, b) = w
        .post(
            &pub_,
            &t.admin,
            json!({"grants": [], "reason": "x", "extra": 1}),
        )
        .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (422, Some("field.unknown")),
        "AN UNKNOWN KEY WAS READ: {b}"
    );
    // Eight publishes at once, on worker threads: each lands as its own version.
    let mut set = tokio::task::JoinSet::new();
    for i in 0..8 {
        let (st, tok, path) = (w.s.clone(), t.admin.clone(), pub_.clone());
        set.spawn(async move {
            let req = Request::builder()
                .method("POST")
                .uri(path)
                .header("authorization", format!("Bearer {tok}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"grants": [], "reason": format!("r{i}")}).to_string(),
                ))
                .unwrap();
            let resp = app(st).oneshot(req).await.unwrap();
            let code = resp.status().as_u16();
            let bytes = resp.into_body().collect().await.unwrap().to_bytes();
            (code, serde_json::from_slice::<J>(&bytes).unwrap_or(J::Null))
        });
    }
    let mut all = set.join_all().await;
    all.sort_by_key(|(_, b)| b["version"].as_i64());
    let got: Vec<_> = all
        .iter()
        .map(|(st, b)| (*st, b["version"].as_i64()))
        .collect();
    let want: Vec<_> = (1..=8).map(|v| (200, Some(v))).collect();
    assert_eq!(got, want, "TWO PUBLISHES AT ONCE CLASHED: {all:?}");
    let (st, b) = w
        .post(
            &format!("{OVERLAY}/restore"),
            &t.admin,
            json!({"version": 1, "reason": "back"}),
        )
        .await;
    assert_eq!(st, 200, "{b}");
    let (st, log) = w.get("/v1/audit", &t.admin).await;
    assert_eq!(st, 200, "{log}");
    let mut seen: Vec<_> = log["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["object"] == "access_policies")
        .map(|e| {
            (
                e["action"].as_str().unwrap_or_default().to_string(),
                e["to"]["version"].as_i64(),
            )
        })
        .collect();
    seen.sort_by_key(|e| e.1);
    assert_eq!(
        seen,
        [
            ("access.overlay_publish".to_string(), Some(1)),
            ("access.overlay_publish".to_string(), Some(2)),
            ("access.overlay_publish".to_string(), Some(3)),
            ("access.overlay_publish".to_string(), Some(4)),
            ("access.overlay_publish".to_string(), Some(5)),
            ("access.overlay_publish".to_string(), Some(6)),
            ("access.overlay_publish".to_string(), Some(7)),
            ("access.overlay_publish".to_string(), Some(8)),
            ("access.overlay_restore".to_string(), Some(9)),
        ],
        "AN OVERLAY WRITE WAS NOT AUDITED: {log}"
    );
    // each row keeps the admin's reason, the version it replaced and, for a restore, the version brought back
    let rows: Vec<_> = log["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["object"] == "access_policies")
        .map(|e| {
            (
                e["to"]["version"].as_i64().unwrap_or_default(),
                e["reason"].as_str().unwrap_or_default().to_string(),
                e["from"]["version"].as_i64(),
                e["to"]["restored_from"].as_i64(),
            )
        })
        .collect();
    let mut reasons: Vec<_> = rows
        .iter()
        .filter(|r| r.0 < 9)
        .map(|r| r.1.clone())
        .collect();
    reasons.sort();
    let typed: Vec<_> = (0..8).map(|i| format!("r{i}")).collect();
    assert_eq!(reasons, typed, "AN AUDIT ROW LOST ITS REASON: {log}");
    for r in &rows {
        assert_eq!(
            r.2,
            Some(r.0 - 1),
            "AN AUDIT ROW LOST THE VERSION IT REPLACED: {log}"
        );
    }
    let restore = rows.iter().find(|r| r.0 == 9).unwrap();
    assert_eq!(
        (restore.1.as_str(), restore.3),
        ("back", Some(1)),
        "A RESTORE'S AUDIT ROW LOST WHAT IT BROUGHT BACK: {log}"
    );
}
