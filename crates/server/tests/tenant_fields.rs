//! The definitions of the fields a tenant adds (ADR 038: `tenant_field.yaml`) over HTTP on a real database: managers
//! alone read and write them, another agency sees none, what a stored value means is fixed at creation, and a
//! definition that contradicts its type is refused. Their values are read by who reads the record's internal fields and
//! by the roles a definition names, on those roles' own rows. Every refusal follows the positive case on the same data.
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

/// `coord`, `tutor`, `parent` and `child` are at the site, the manager on the network; `both` is a tutor there and
/// follows the whole network from afar; `other` manages another agency.
const PEOPLE: [&str; 7] = [
    "manager", "coord", "tutor", "parent", "child", "both", "other",
];
/// Every member who may neither read nor write a definition.
const OTHERS: [&str; 4] = ["coord", "tutor", "parent", "child"];

struct W {
    s: Shared,
    _db: TestDb,
    tok: BTreeMap<&'static str, String>,
    id: BTreeMap<&'static str, Uuid>,
    site: Uuid,
    other_site: Uuid,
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
        ("both", site, "tutor", vec![]),
        ("both", net, "remote_coordinator", vec![]),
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
        // These tests are not about the edge: its rate keys at their declared maximum.
        kernel: Arc::new(server::edge::widest_rates(man).into_iter().fold(
            db.kernel(clock.clone()).with_manifest(man),
            |k, (key, v)| k.with_platform_setting(key, v).unwrap(),
        )),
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
        _db: db,
        tok,
        id,
        site,
        other_site,
    })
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

/// Managers add a field, change what may change, retire it and bring it back. Nobody else learns that it exists: a
/// definition is not theirs to read, whatever its `read_by`.
#[tokio::test]
async fn managers_alone_define_fields() {
    let Some(w) = world().await else { return };
    let badge = json!({
        "entity": "individual", "code": "badge", "type": "text", "label": "Badge",
        "labels": { "fr": "Badge" }, "max_len": 20, "read_by": ["coordinator", "tutor", "parent", "learner"],
    });
    let id = w.create("manager", "tenant_field", badge.clone()).await;
    let old = json!({ "entity": "individual", "code": "old", "type": "date", "label": "Old" });
    let old = w.create("manager", "tenant_field", old).await;
    w.archive("tenant_fields", &old).await;

    let list = "/v1/records/tenant_field";
    let one = format!("{list}/{id}");
    let (st, j) = w.call("GET", list, "manager", None).await;
    assert_eq!((st, codes(&j).len()), (StatusCode::OK, 2), "{j}");
    for who in OTHERS.into_iter().chain(["other"]) {
        let (_, j) = w.call("GET", list, who, None).await;
        assert!(
            j["items"].as_array().is_none_or(Vec::is_empty),
            "{who} lists: {j}"
        );
        let r = w.call("GET", &one, who, None).await;
        assert_eq!(r.0, StatusCode::NOT_FOUND, "{who} reads: {}", r.1);
        let r = w
            .patch(who, "tenant_field", &id, json!({ "label": "x" }))
            .await;
        assert_eq!(r.0, StatusCode::NOT_FOUND, "{who} renames: {}", r.1);
        for (id, command) in [(&id, "archive"), (&old, "reactivate")] {
            let path = format!("/v1/commands/tenant_fields/{id}/{command}");
            let r = w.call("POST", &path, who, Some(json!({}))).await;
            assert_eq!(r.0, StatusCode::NOT_FOUND, "{who} {command}: {}", r.1);
        }
    }
    for who in OTHERS {
        let r = w.call("POST", list, who, Some(badge.clone())).await;
        assert_eq!(r.0, StatusCode::FORBIDDEN, "{who} creates: {}", r.1);
    }
    // Codes are each agency's own.
    let mut theirs = badge.clone();
    theirs["read_by"] = J::Null;
    w.create("other", "tenant_field", theirs).await;

    let r = w
        .patch(
            "manager",
            "tenant_field",
            &id,
            json!({ "label": "Card", "read_by": ["tutor"] }),
        )
        .await;
    assert_eq!((r.0, &r.1["label"]), (StatusCode::OK, &json!("Card")));
    let path = format!("/v1/commands/tenant_fields/{old}/reactivate");
    let r = w.call("POST", &path, "manager", Some(json!({}))).await;
    assert_eq!(r.0, StatusCode::OK, "{}", r.1);
}

/// What a stored value means never changes, a code is never given twice (a retired field keeps its own), and a
/// definition holds only the rules its type has.
#[tokio::test]
async fn a_definition_is_fixed_and_coherent() {
    let Some(w) = world().await else { return };
    let list = json!({ "code": "sizes", "label": "Sizes" });
    let list = w.create("manager", "option_list", list).await;
    let size = def("size", "choice", json!({ "list_id": list }));
    let id = w.create("manager", "tenant_field", size.clone()).await;
    w.create(
        "manager",
        "tenant_field",
        def("height", "int", json!({ "min_value": 0, "max_value": 250 })),
    )
    .await;
    // The same code on another entity is another field.
    let mut other = size.clone();
    other["entity"] = json!("learner");
    w.create("manager", "tenant_field", other).await;

    for (field, value) in [
        ("entity", json!("learner")),
        ("code", json!("taille")),
        ("type", json!("text")),
        ("list_id", J::Null),
    ] {
        let r = w
            .patch("manager", "tenant_field", &id, json!({ field: value }))
            .await;
        assert_eq!(
            refused(&r),
            (422, "field.not_updatable"),
            "{field}: {}",
            r.1
        );
    }
    w.archive("tenant_fields", &id).await;
    let path = "/v1/records/tenant_field";
    let r = w.call("POST", path, "manager", Some(size)).await;
    assert_eq!(
        r.0,
        StatusCode::CONFLICT,
        "a retired field keeps its code: {}",
        r.1
    );

    for (body, code) in [
        (def("a", "choice", json!({})), "tenant_field.list"),
        (
            def("a", "text", json!({ "list_id": list })),
            "tenant_field.list",
        ),
        (
            def("a", "text", json!({ "min_value": 1 })),
            "tenant_field.bounds",
        ),
        (
            def("a", "int", json!({ "min_value": 2, "max_value": 1 })),
            "tenant_field.bounds",
        ),
        (
            def("a", "int", json!({ "max_len": 5 })),
            "tenant_field.length",
        ),
        (def("a", "formula", json!({})), "field.not_an_option"),
        (def("badge-number", "text", json!({})), "field.bad_format"),
        (def("in", "text", json!({})), "field.bad_format"),
    ] {
        let r = w.call("POST", path, "manager", Some(body.clone())).await;
        assert_eq!(refused(&r), (422, code), "{body}: {}", r.1);
    }
    let mut closed = def("a", "text", json!({}));
    closed["entity"] = json!("series");
    let r = w.call("POST", path, "manager", Some(closed)).await;
    assert_eq!(refused(&r), (422, "field.not_an_option"), "{}", r.1);
}

/// A field of the entity `individual`.
fn def(code: &str, ty: &str, more: J) -> J {
    let mut b = json!({ "entity": "individual", "code": code, "type": ty, "label": code });
    let more = more.as_object().unwrap().clone();
    b.as_object_mut().unwrap().extend(more);
    b
}

impl W {
    async fn define(&self, code: &str, ty: &str, more: J) -> String {
        self.create("manager", "tenant_field", def(code, ty, more))
            .await
    }

    /// The body of a person of `kind` at the site, signed in as `who`, with a tenant's fields `x`.
    fn person(&self, kind: &str, who: &str, x: J) -> J {
        json!({
            "site_id": self.site, "first_name": "Ada", "last_name": "Byrd", "kind": kind,
            "actor_id": self.id.get(who), "x": x,
        })
    }

    async fn read(&self, who: &str, id: &str) -> J {
        let path = format!("/v1/records/individual/{id}");
        let (st, j) = self.call("GET", &path, who, None).await;
        assert_eq!(st, StatusCode::OK, "{who} reads {id}: {j}");
        j
    }

    /// The same record as the list serves it.
    async fn listed(&self, who: &str, id: &str) -> J {
        let (_, j) = self.call("GET", "/v1/records/individual", who, None).await;
        let rows = j["items"].as_array().unwrap();
        rows.iter().find(|r| r["id"] == id).expect("listed").clone()
    }
}

/// A new field is private to who reads the record's internal fields; `read_by` opens it to a role on the rows that role
/// alone lets its holder view, in the record and in the list. A field nobody told you of answers as one that
/// does not exist.
#[tokio::test]
async fn a_field_is_read_by_who_is_given_it_and_nobody_else() {
    let Some(w) = world().await else { return };
    let badge = w
        .define("badge", "text", json!({ "read_by": ["tutor"] }))
        .await;
    w.define("secret", "text", json!({})).await;
    let x = json!({ "badge": "b1", "secret": "s1" });
    let own = w
        .create(
            "manager",
            "individual",
            w.person("tutor", "both", x.clone()),
        )
        .await;
    let pupil = w
        .create(
            "manager",
            "individual",
            w.person("learner", "nobody", x.clone()),
        )
        .await;

    for who in ["manager", "coord"] {
        for id in [&own, &pupil] {
            assert_eq!(w.read(who, id).await["x"], x, "{who}");
            assert_eq!(w.listed(who, id).await["x"], x, "{who} lists");
        }
    }
    // Both rows are theirs to view, one as a tutor and one from afar.
    let mine = json!({ "badge": "b1" });
    assert_eq!(
        w.read("both", &own).await["x"],
        mine,
        "both reads their own"
    );
    assert_eq!(w.listed("both", &own).await["x"], mine);
    for j in [w.read("both", &pupil).await, w.listed("both", &pupil).await] {
        assert!(j.get("x").is_none(), "a role opens its own rows only: {j}");
    }

    // Their own profile is theirs to edit, and a tenant's field is not part of it.
    let send = |x: J| json!({ "phone": "0102", "x": x });
    let r = w
        .patch("both", "individual", &own, json!({ "phone": "0101" }))
        .await;
    assert_eq!(r.0, StatusCode::OK, "{}", r.1);
    let r = w
        .patch("both", "individual", &own, send(json!({ "badge": "z" })))
        .await;
    assert_eq!(r.0, StatusCode::FORBIDDEN, "a self edit: {}", r.1);
    let mut answers = vec![];
    for code in ["secret", "nowhere"] {
        let r = w
            .patch("both", "individual", &own, send(json!({ code: "z" })))
            .await;
        assert_eq!(refused(&r), (422, "field.unknown"), "{code}: {}", r.1);
        answers.push(r.1.to_string().replace(code, "-"));
    }
    assert_eq!(answers[0], answers[1], "hidden and unknown answer alike");

    // Another agency has its own fields only.
    let mut theirs = w.person("staff", "other", json!({ "badge": "b1" }));
    theirs["site_id"] = json!(w.other_site);
    let r = w
        .call("POST", "/v1/records/individual", "other", Some(theirs))
        .await;
    assert_eq!(refused(&r), (422, "field.unknown"), "{}", r.1);

    // Retired, it is gone from the record and the values stay for its return.
    w.archive("tenant_fields", &badge).await;
    assert_eq!(
        w.read("manager", &own).await["x"],
        json!({ "secret": "s1" })
    );
    assert!(w.read("both", &own).await.get("x").is_none());
    let r = w
        .patch(
            "manager",
            "individual",
            &own,
            json!({ "x": { "badge": "b2" } }),
        )
        .await;
    assert_eq!(refused(&r), (422, "field.unknown"), "{}", r.1);
    let r = w
        .patch(
            "manager",
            "individual",
            &own,
            json!({ "x": { "secret": null } }),
        )
        .await;
    assert_eq!(r.0, StatusCode::OK, "{}", r.1);
    let path = format!("/v1/commands/tenant_fields/{badge}/reactivate");
    let r = w.call("POST", &path, "manager", Some(json!({}))).await;
    assert_eq!(r.0, StatusCode::OK, "{}", r.1);
    let back = json!({ "badge": "b1", "secret": null });
    assert_eq!(w.read("manager", &own).await["x"], back);
}

/// A value has its definition's type, goes with its record (one version, one list of refusals, one preview),
/// and a write changes only the codes it names.
#[tokio::test]
async fn values_are_typed_and_written_with_their_record() {
    let Some(w) = world().await else { return };
    for (code, ty, more) in [
        ("note", "text", json!({})),
        ("story", "long_text", json!({})),
        ("height", "int", json!({})),
        ("rate", "decimal", json!({})),
        ("since", "date", json!({})),
        ("vip", "bool", json!({})),
    ] {
        w.define(code, ty, more).await;
    }
    let x = json!({
        "note": "hello", "height": 3, "rate": "2.5", "since": "2026-01-31", "vip": false,
    });
    let id = w
        .create("manager", "individual", w.person("tutor", "tutor", x))
        .await;
    let kept = w.read("manager", &id).await;
    assert_eq!(kept["x"]["rate"], "2.5000", "{kept}");
    assert_eq!(kept["x"]["story"], J::Null, "{kept}");

    for (code, bad, why) in [
        ("note", json!(3), "field.wrong_type"),
        ("height", json!("tall"), "field.wrong_type"),
        ("rate", json!("0.00001"), "field.decimal_scale"),
        ("since", json!("2026-02-30"), "field.wrong_type"),
        ("vip", json!("maybe"), "field.wrong_type"),
        (
            "story",
            json!("x".repeat(17_000)),
            "tenant_field.values_too_large",
        ),
    ] {
        let r = w
            .patch("manager", "individual", &id, json!({ "x": { code: bad } }))
            .await;
        assert_eq!(W::code(&r.1), Some(why), "{code}: {}", r.1);
    }
    assert_eq!(w.read("manager", &id).await, kept, "a refused write");

    let r = w
        .patch(
            "manager",
            "individual",
            &id,
            json!({ "x": { "height": 4 } }),
        )
        .await;
    assert_eq!(r.0, StatusCode::OK, "{}", r.1);
    assert_eq!(r.1["x"]["note"], "hello", "the others are kept: {}", r.1);
    let next = kept["version"].as_i64().unwrap() + 1;
    assert_eq!(r.1["version"], next, "a new version of the record");
    let path = format!("/v1/records/individual/{id}");
    let stale = json!({ "version": kept["version"], "x": { "note": "late" } });
    let r = w.call("PATCH", &path, "manager", Some(stale)).await;
    assert_eq!(r.0, StatusCode::CONFLICT, "{}", r.1);

    let both = json!({ "kind": "nobody", "x": { "height": "tall" } });
    let r = w.patch("manager", "individual", &id, both).await;
    let all = r.1.to_string();
    assert!(
        all.contains("field.not_an_option") && all.contains("x.height"),
        "one list of refusals: {all}"
    );
    let r = w
        .patch("manager", "individual", &id, json!({ "x": {} }))
        .await;
    assert_eq!(W::code(&r.1), Some("record.nothing_to_change"));
    let version = w.read("manager", &id).await["version"].clone();
    let draft = json!({ "version": version, "x": { "note": "draft" } });
    let r = w
        .call(
            "PATCH",
            &format!("{path}?dry_run=true"),
            "manager",
            Some(draft),
        )
        .await;
    assert_eq!(r.1["record"]["x"]["note"], "draft", "{}", r.1);
    assert_eq!(w.read("manager", &id).await["x"]["note"], "hello");
    let closed = json!({ "code": "c", "label": "c", "x": {} });
    let r = w
        .call("POST", "/v1/records/option_list", "manager", Some(closed))
        .await;
    assert_eq!(refused(&r), (422, "field.unknown"), "{}", r.1);
}
