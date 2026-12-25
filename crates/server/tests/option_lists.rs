//! Option lists a tenant owns (ADR 035 decision 8: `option_list.yaml`, `option_value.yaml`) over HTTP on a real
//! database: a new list and its values are data. Every member of the agency reads them, only managers write them,
//! another agency sees none; codes are fixed and unique, labels exist per language, and a retired value stays on the
//! records that hold it but is refused to new ones. Every refusal follows the positive case on the same data.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// `coord`, `tutor`, `parent` and `child` are at the site, the manager on the network; `other` manages another agency.
const PEOPLE: [&str; 6] = ["manager", "coord", "tutor", "parent", "child", "other"];
/// Every member who may read but not write.
const READERS: [&str; 4] = ["coord", "tutor", "parent", "child"];

struct W {
    s: Shared,
    site: Uuid,
    site_b: Uuid,
    db: TestDb,
    tenant: TenantId,
    id: BTreeMap<&'static str, Uuid>,
    tok: BTreeMap<&'static str, String>,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site, site_b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[
            (net, None, "Network"),
            (site, Some(net), "North site"),
            (site_b, Some(net), "South site"),
        ],
    )
    .await;
    let id: BTreeMap<&'static str, Uuid> = PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    for (who, unit, role, scope) in [
        ("manager", net, "manager", vec![]),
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
    let man = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone())),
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
    Some(W {
        s,
        site,
        site_b,
        db,
        tenant,
        id,
        tok,
    })
}

/// A typed filter as the `filter` query parameter (percent-encoded JSON).
fn fq(j: &J) -> String {
    let mut out = String::from("filter=");
    for b in j.to_string().bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn codes(j: &J) -> Vec<String> {
    j["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no items: {j}"))
        .iter()
        .map(|r| r["code"].as_str().unwrap_or("-").to_string())
        .collect()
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

    /// Creates a record as `who`, expecting 201, and returns its id.
    async fn create(&self, who: &str, entity: &str, body: J) -> String {
        let (st, j) = self
            .call(
                "POST",
                &format!("/v1/records/{entity}"),
                who,
                Some(body.clone()),
            )
            .await;
        assert_eq!(
            st,
            StatusCode::CREATED,
            "{who} creates {entity} {body}: {j}"
        );
        j["id"].as_str().expect("id").to_string()
    }

    /// A PATCH with the version the manager reads first.
    async fn patch(&self, who: &str, entity: &str, id: &str, mut body: J) -> (StatusCode, J) {
        let path = format!("/v1/records/{entity}/{id}");
        let (_, cur) = self.call("GET", &path, "manager", None).await;
        body["version"] = cur["version"].clone();
        self.call("PATCH", &path, who, Some(body)).await
    }

    /// Retires a record of `table` as the manager.
    async fn archive(&self, table: &str, id: &str) {
        let path = format!("/v1/commands/{table}/{id}/archive");
        let (st, j) = self.call("POST", &path, "manager", Some(json!({}))).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }

    fn code(j: &J) -> Option<&str> {
        j["code"].as_str()
    }
}

/// `(status, code)` of a refusal.
fn refused((st, j): &(StatusCode, J)) -> (u16, &str) {
    (st.as_u16(), W::code(j).unwrap_or("none"))
}

/// A list and its values are rows: every member reads them in the declared order, managers alone write them, and
/// another agency neither sees them nor clashes with their codes.
#[tokio::test]
async fn a_tenant_owns_its_lists() {
    let Some(w) = world().await else { return };
    let list =
        json!({ "code": "transport", "label": "Transport", "labels": { "fr": "Transports" } });
    let id = w.create("manager", "option_list", list.clone()).await;
    let bus = json!({ "list_id": id, "code": "bus", "label": "Bus", "sort_order": 2 });
    let bus_id = w.create("manager", "option_value", bus.clone()).await;
    let bike = json!({ "list_id": id, "code": "bike", "label": "Bike", "labels": { "fr": "Vélo", "pt-BR": "Bicicleta" }, "sort_order": 1 });
    w.create("manager", "option_value", bike).await;

    // A list and a value already retired: what `reactivate` starts from.
    let old = json!({ "code": "old", "label": "Old" });
    let old_id = w.create("manager", "option_list", old).await;
    let old = json!({ "list_id": old_id, "code": "old", "label": "Old" });
    let old_value = w.create("manager", "option_value", old).await;
    w.archive("option_values", &old_value).await;
    w.archive("option_lists", &old_id).await;

    let q = fq(&json!({ "field": "list_id", "op": "eq", "value": id }));
    let path = format!("/v1/records/option_value?{q}");
    for who in READERS {
        let (st, j) = w.call("GET", &path, who, None).await;
        assert_eq!(
            (st, codes(&j)),
            (StatusCode::OK, vec!["bike".into(), "bus".into()]),
            "{who}"
        );
        assert_eq!(j["items"][0]["labels"]["fr"], "Vélo", "{who}");
        assert_eq!(j["items"][0]["list_code"], "transport", "{who}");
        for (entity, body) in [("option_list", &list), ("option_value", &bus)] {
            let mut body = body.clone();
            body["code"] = json!("mine");
            let r = w
                .call("POST", &format!("/v1/records/{entity}"), who, Some(body))
                .await;
            assert_eq!(
                r.0,
                StatusCode::FORBIDDEN,
                "{who} creates {entity}: {}",
                r.1
            );
        }
        let r = w
            .patch(who, "option_value", &bus_id, json!({ "label": "x" }))
            .await;
        assert_eq!(r.0, StatusCode::FORBIDDEN, "{who} renames a value: {}", r.1);
        for (table, id, command) in [
            ("option_lists", &id, "archive"),
            ("option_values", &bus_id, "archive"),
            ("option_lists", &old_id, "reactivate"),
            ("option_values", &old_value, "reactivate"),
        ] {
            let path = format!("/v1/commands/{table}/{id}/{command}");
            let r = w.call("POST", &path, who, Some(json!({}))).await;
            assert_eq!(
                r.0,
                StatusCode::FORBIDDEN,
                "{who} {command} {table}: {}",
                r.1
            );
        }
    }

    let (_, j) = w
        .call("GET", "/v1/records/option_value", "other", None)
        .await;
    assert_eq!(codes(&j), Vec::<String>::new(), "another agency's values");
    for (table, id) in [("option_lists", &id), ("option_values", &bus_id)] {
        let path = format!("/v1/commands/{table}/{id}/archive");
        let r = w.call("POST", &path, "other", Some(json!({}))).await;
        assert_eq!(
            r.0,
            StatusCode::NOT_FOUND,
            "another agency archives {table}: {}",
            r.1
        );
    }
    let theirs = w
        .call(
            "POST",
            "/v1/records/option_value",
            "other",
            Some(bus.clone()),
        )
        .await;
    assert_eq!(
        refused(&theirs),
        (404, "field.ref_not_found"),
        "a value in another agency's list"
    );
    w.create("other", "option_list", list.clone()).await;

    let twice = w
        .call("POST", "/v1/records/option_list", "manager", Some(list))
        .await;
    assert_eq!(
        twice.0,
        StatusCode::CONFLICT,
        "one code per list: {}",
        twice.1
    );
    let twice = w
        .call("POST", "/v1/records/option_value", "manager", Some(bus))
        .await;
    assert_eq!(
        twice.0,
        StatusCode::CONFLICT,
        "one code per value of a list: {}",
        twice.1
    );
}

/// What other data relies on stays: a code is a key in one form and never changes, nor does a value's list; a label
/// changes freely, in canonical languages and within its length.
#[tokio::test]
async fn codes_are_fixed_and_labels_are_by_language() {
    let Some(w) = world().await else { return };
    let id = w
        .create(
            "manager",
            "option_list",
            json!({ "code": "diet", "label": "Diet" }),
        )
        .await;
    let v = w
        .create(
            "manager",
            "option_value",
            json!({ "list_id": id, "code": "vegan", "label": "Vegan" }),
        )
        .await;
    let ok = w
        .patch(
            "manager",
            "option_value",
            &v,
            json!({ "label": "Plants", "labels": { "fr": "Végétal" } }),
        )
        .await;
    assert_eq!(
        (ok.0, &ok.1["code"]),
        (StatusCode::OK, &json!("vegan")),
        "{}",
        ok.1
    );
    for body in [json!({ "code": "plants" }), json!({ "list_id": id })] {
        let r = w.patch("manager", "option_value", &v, body.clone()).await;
        assert_eq!(refused(&r), (422, "field.not_updatable"), "{body}");
    }
    let r = w
        .patch("manager", "option_list", &id, json!({ "code": "food" }))
        .await;
    assert_eq!(refused(&r), (422, "field.not_updatable"), "a list's code");
    for code in ["Two words", "UP", "a__b", "-a"] {
        let r = w
            .call(
                "POST",
                "/v1/records/option_list",
                "manager",
                Some(json!({ "code": code, "label": "x" })),
            )
            .await;
        assert_eq!(refused(&r), (422, "field.bad_format"), "{code}");
    }
    for labels in [
        json!({ "french": "x" }),
        json!({ "FR": "x" }),
        json!({ "fr": " " }),
        json!({ "fr": 1 }),
        json!({ "fr": "x".repeat(121) }),
    ] {
        let r = w
            .patch("manager", "option_value", &v, json!({ "labels": labels }))
            .await;
        assert_eq!(refused(&r), (422, "field.schema_mismatch"), "{labels}");
    }
}

/// A retired value stays readable and stays on the record that holds it; no record takes it anew. A retired list
/// takes no new value.
#[tokio::test]
async fn a_retired_choice_is_kept_and_not_taken_anew() {
    let Some(w) = world().await else { return };
    let id = w
        .create(
            "manager",
            "option_list",
            json!({ "code": "club", "label": "Club" }),
        )
        .await;
    w.archive("option_lists", &id).await;
    let late = json!({ "list_id": id, "code": "chess", "label": "Chess" });
    let r = w
        .call("POST", "/v1/records/option_value", "manager", Some(late))
        .await;
    assert_eq!(
        refused(&r),
        (404, "field.ref_not_found"),
        "a value of a retired list"
    );

    let maths = w
        .create(
            "manager",
            "ref_item",
            json!({ "kind": "subject", "code": "math", "label": "Maths" }),
        )
        .await;
    let person = json!({ "kind": "learner", "site_id": w.site, "first_name": "Ada", "last_name": "One", "subject_ids": [maths] });
    let holder = w.create("manager", "individual", person.clone()).await;
    w.archive("ref_items", &maths).await;
    let kept = w
        .patch(
            "manager",
            "individual",
            &holder,
            json!({ "first_name": "Ava", "subject_ids": [maths] }),
        )
        .await;
    assert_eq!(
        (kept.0, &kept.1["subject_ids"]),
        (StatusCode::OK, &json!([maths])),
        "{}",
        kept.1
    );
    let anew = w
        .call("POST", "/v1/records/individual", "manager", Some(person))
        .await;
    assert_eq!(
        refused(&anew),
        (404, "field.ref_not_found"),
        "a retired subject for a new person"
    );
}

/// Before a value is renamed or retired, whoever may edit it reads where it is used: the records they see, the saved
/// views (counted, never named) and the configuration. Nobody else learns that it exists.
#[tokio::test]
async fn a_value_and_a_field_say_where_they_are_used() {
    let Some(w) = world().await else { return };
    let level = json!({ "kind": "level", "code": "l1", "label": "Level one" });
    let level = w.create("manager", "ref_item", level).await;
    for name in ["Ada", "Eve"] {
        let person = json!({ "kind": "learner", "site_id": w.site, "first_name": name, "last_name": "One", "level_ids": [level], "level_id": level });
        w.create("manager", "individual", person).await;
    }
    let view = json!({ "name": "Mine", "definition": { "filter": { "field": "level_id", "op": "in", "values": [level] } } });
    let (st, j) = w
        .call("POST", "/v1/views/individual", "manager", Some(view))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");

    let path = format!("/v1/usage/ref_item/{level}");
    let (st, j) = w.call("GET", &path, "manager", None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let held = |entity: &str, field: &str| {
        let fs = j["fields"].as_array().unwrap();
        fs.iter()
            .find(|f| f["entity"] == entity && f["field"] == field)
            .unwrap_or_else(|| panic!("no {entity}.{field}: {j}"))["records"]
            .clone()
    };
    assert_eq!(held("individual", "level_id"), json!(2));
    assert_eq!(held("individual", "level_ids"), json!(2), "in a list");
    assert_eq!(held("individual", "subject_ids"), json!(0));
    assert_eq!(j["views"], json!(1));
    for who in ["parent", "tutor", "other"] {
        let r = w.call("GET", &path, who, None).await;
        assert_eq!(r.0, StatusCode::NOT_FOUND, "{who}: {}", r.1);
    }

    let field = |f: &str| format!("/v1/usage/occurrence?field={f}");
    let (st, j) = w.call("GET", &field("starts_at"), "coord", None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let uses = j["fields"][0]["uses"].as_array().unwrap();
    let by = json!({ "by": "automation", "name": "session_reminder" });
    assert!(uses.contains(&by), "{j}");
    // A manager edits no session in this pack.
    let r = w.call("GET", &field("starts_at"), "manager", None).await;
    assert_eq!(refused(&r), (403, "access.forbidden"));
    let r = w.call("GET", &field("nope"), "coord", None).await;
    assert_eq!(refused(&r), (422, "field.unknown"));
}

/// A count tells no more than a list: a coordinator counts the people of their site alone, and gets none for a field
/// they do not read on every record.
#[tokio::test]
async fn a_count_tells_only_what_the_caller_sees() {
    let Some(w) = world().await else { return };
    let person = |kind: &str, site: Uuid, more: J| {
        let mut b = json!({ "kind": kind, "site_id": site, "first_name": "Ada", "last_name": "One", "notes": "Seen" });
        let more = more.as_object().unwrap().clone();
        b.as_object_mut().unwrap().extend(more);
        b
    };
    let staff = person("staff", w.site, json!({}));
    let staff = w.create("manager", "individual", staff).await;
    for site in [w.site, w.site_b] {
        let p = person("learner", site, json!({ "managed_by": staff }));
        w.create("manager", "individual", p).await;
    }
    let path = format!("/v1/usage/individual/{staff}");
    for (who, n) in [("manager", 2), ("coord", 1)] {
        let (st, j) = w.call("GET", &path, who, None).await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        let fs = j["fields"].as_array().unwrap();
        let by = fs.iter().find(|f| f["field"] == "managed_by").unwrap();
        assert_eq!(by["records"], json!(n), "{who}: a person of another site");
    }
    let path = "/v1/usage/individual?field=notes";
    for (who, n) in [("manager", json!(3)), ("coord", J::Null)] {
        let (st, j) = w.call("GET", path, who, None).await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        let got = &j["fields"][0]["records"];
        assert_eq!(got, &n, "{who}: a field hidden from the caller");
    }
}

/// What a module holds is not told once it is off: the session it left behind is not counted, and a field of its
/// entity is not described.
#[tokio::test]
async fn a_module_that_is_off_is_not_counted() {
    let Some(w) = world().await else { return };
    let level = json!({ "kind": "level", "code": "l1", "label": "Level one" });
    let level = w.create("manager", "ref_item", level).await;
    let (t, site) = (w.tenant.0, w.site);
    w.db.exec(&format!(
        "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title, starts_at, \
         ends_at, level_ids) VALUES ('{t}', gen_random_uuid(), '{site}', '{}', '{}', 'planned', 'Maths', now(), \
         now() + interval '1 hour', '[\"{level}\"]')",
        w.id["tutor"], w.id["child"],
    ))
    .await;
    let path = format!("/v1/usage/ref_item/{level}");
    let coord = kernel_api::RequestCtx::user(w.tenant, ActorId(w.id["coord"]));
    let mut held = vec![];
    for on in [true, false] {
        if !on {
            w.db.exec(&format!(
                "INSERT INTO config_values (tenant_id, id, key, value) \
                 VALUES ('{t}', gen_random_uuid(), 'modules.enabled', '[]'::jsonb)"
            ))
            .await;
        }
        let (st, j) = w.call("GET", &path, "manager", None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let fs = j["fields"].as_array().unwrap();
        let f = |f: &&J| f["entity"] == "occurrence" && f["field"] == "level_ids";
        held.push(fs.iter().find(f).unwrap()["records"].clone());
        let of =
            w.s.kernel
                .field_usage(&coord, w.s.manifest, "occurrence", "starts_at");
        assert_eq!(of.await.is_ok(), on, "a field of a module that is off");
    }
    assert_eq!(
        held,
        [json!(1), J::Null],
        "a session of a module that is off"
    );
}

/// `edit` alone is not a right to read: a person may still change a deleted report about them by the policies, but no
/// longer sees it, so its usage is not found either.
#[tokio::test]
async fn a_value_its_editor_no_longer_sees_is_not_found() {
    let Some(w) = world().await else { return };
    let id = Uuid::new_v4();
    w.db.exec(&format!(
        "INSERT INTO vsc_reports (tenant_id, id, person_id, site_id, period_starts_on, period_ends_on, status) \
         VALUES ('{}', '{id}', '{}', '{}', '2026-01-01', '2026-01-31', 'to_enter')",
        w.tenant.0, w.id["tutor"], w.site,
    ))
    .await;
    let path = format!("/v1/usage/vsc_report/{id}");
    let (st, j) = w.call("GET", &path, "tutor", None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.db.exec(&format!(
        "UPDATE vsc_reports SET status = 'deleted' WHERE id = '{id}'"
    ))
    .await;
    let r = w.call("GET", &path, "tutor", None).await;
    assert_eq!(
        r.0,
        StatusCode::NOT_FOUND,
        "a report no longer seen: {}",
        r.1
    );
}

/// The views counted for a field are those of its own list: another list may have a field of the same name.
#[tokio::test]
async fn the_views_of_another_list_are_not_counted() {
    let Some(w) = world().await else { return };
    let planned = json!({ "field": "status", "op": "in", "values": ["planned"] });
    let active = json!({ "field": "status", "op": "in", "values": ["active"] });
    for (entity, filter) in [("occurrence", planned), ("individual", active)] {
        let view = json!({ "name": "Mine", "definition": { "filter": filter } });
        let path = format!("/v1/views/{entity}");
        let (st, j) = w.call("POST", &path, "coord", Some(view)).await;
        assert_eq!(st, StatusCode::CREATED, "{entity}: {j}");
    }
    let path = "/v1/usage/occurrence?field=status";
    let (st, j) = w.call("GET", path, "coord", None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["views"], json!(1), "the views of another list");
}
