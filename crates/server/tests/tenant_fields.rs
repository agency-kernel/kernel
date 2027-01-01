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
/// follows the whole network from afar; `other` manages another agency and edits its settings.
const PEOPLE: [&str; 8] = [
    "manager", "coord", "tutor", "parent", "child", "both", "runner", "other",
];
/// Every member who may neither read nor write a definition.
const OTHERS: [&str; 4] = ["coord", "tutor", "parent", "child"];

struct W {
    s: Shared,
    _db: TestDb,
    tok: BTreeMap<&'static str, String>,
    id: BTreeMap<&'static str, Uuid>,
    tenant: TenantId,
    site: Uuid,
    other_site: Uuid,
    other_tenant: TenantId,
}

async fn world() -> Option<W> {
    world_of(manifest::tutoring()).await
}

async fn world_of(man: &'static manifest::Manifest) -> Option<W> {
    world_with(man, |db, clock, _| db.kernel(clock)).await
}

type Start = fn(&TestDb, Arc<dyn Clock>, &manifest::Manifest) -> kernel::Kernel;
/// `world_of`, on the kernel `start` makes: one test needs its catalogue from its own pack, too.
async fn world_with(man: &'static manifest::Manifest, start: Start) -> Option<W> {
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
    // A parent of the child, who may add them as a person.
    db.add_guardian(tenant, ActorId(id["parent"]), site, &[id["child"]])
        .await;
    for (who, unit, role, scope) in [
        ("manager", net, "manager", vec![]),
        ("coord", site, "coordinator", vec![site]),
        ("tutor", site, "tutor", vec![]),
        ("child", site, "learner", vec![]),
        ("both", site, "tutor", vec![]),
        ("both", net, "remote_coordinator", vec![]),
        ("runner", net, "test_admin", vec![]),
    ] {
        db.bootstrap_member(tenant, ActorId(id[who]), unit, role, &scope)
            .await;
    }
    let other_tenant = TenantId(Uuid::new_v4());
    db.add_tenant(other_tenant, true).await;
    let other_site = Uuid::new_v4();
    db.add_org(other_tenant, &[(other_site, None)]).await;
    for role in ["manager", "coordinator"] {
        let who = ActorId(id["other"]);
        db.bootstrap_member(other_tenant, who, other_site, role, &[other_site])
            .await;
    }
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s = Arc::new(AppState {
        // These tests are not about the edge: its rate keys at their declared maximum.
        kernel: Arc::new(server::edge::widest_rates(man).into_iter().fold(
            start(&db, clock.clone(), man).with_manifest(man),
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
        tenant,
        site,
        other_site,
        other_tenant,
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

    /// Saves `doc` as the draft of the other agency's screens: the body that publishes it.
    async fn draft(&self, doc: J) -> J {
        let v = self.call("GET", "/v1/screen-overlays", "other", None).await;
        let body = json!({ "version": v.1["version"], "draft": doc });
        let path = "/v1/screen-overlays/draft";
        let (st, j) = self.call("PUT", path, "other", Some(body)).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        json!({ "version": j["version"], "reason": "filters" })
    }

    async fn publish(&self, doc: J) -> (StatusCode, J) {
        let body = self.draft(doc).await;
        let path = "/v1/screen-overlays/publish";
        self.call("POST", path, "other", Some(body)).await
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

    /// The changes of a tenant's fields that `who` reads in the record's history.
    async fn told(&self, who: &str, id: &str) -> Vec<String> {
        let path = format!("/v1/history/individual/{id}");
        let (st, j) = self.call("GET", &path, who, None).await;
        assert_eq!(st, StatusCode::OK, "{who} history: {j}");
        let entries = j["items"].as_array().or(j["entries"].as_array());
        let mut out = vec![];
        for e in entries.unwrap() {
            for (k, v) in e["inputs"].as_object().into_iter().flatten() {
                out.push(format!("{k} {}", v.as_str().unwrap()));
            }
        }
        out
    }
}

/// A new field is private to who reads the record's internal fields; `read_by` opens it to a role on the rows that role
/// alone lets its holder view, in the record, the list and the history. A field nobody told you of answers as one that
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

    let all = w.told("manager", &own).await;
    assert_eq!(all, ["x.badge set", "x.secret set"]);
    assert_eq!(w.told("both", &own).await, ["x.badge set"]);
    assert!(
        w.told("both", &pupil).await.is_empty(),
        "history of a pupil"
    );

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

/// ADR 038 point 5: a field the agency gives to the person (`by_person`) is read and written by that person, on their own
/// record, acting as themself; off until the agency says so, and the console reads how many records hold a value first.
#[tokio::test]
async fn a_person_answers_the_fields_given_to_them_and_no_other() {
    let Some(w) = world().await else { return };
    let share = w.define("share", "text", json!({})).await;
    w.define("secret", "text", json!({})).await;
    w.define("badge", "text", json!({ "read_by": ["tutor", "parent"] }))
        .await;
    let person =
        |kind: &str, who: &str, x: J| w.create("manager", "individual", w.person(kind, who, x));
    let x = json!({ "share": "staff", "secret": "s", "badge": "b" });
    let own = person("tutor", "both", x.clone()).await;
    let mut theirs = w.person("learner", "child", json!({}));
    theirs.as_object_mut().unwrap().remove("x");
    let child = w.create("parent", "individual", theirs).await;
    let r = w
        .patch("manager", "individual", &child, json!({ "x": x }))
        .await;
    assert_eq!(r.0, StatusCode::OK, "{}", r.1);
    let empty = person("learner", "nobody", json!({ "secret": "s" })).await;
    let on = |x: J| json!({ "x": x });
    let say = json!({ "share": "mine" });
    let unknown = (422, "field.unknown");

    let path = format!("/v1/records/tenant_field/{share}");
    let (_, j) = w.call("GET", &path, "manager", None).await;
    assert_eq!(j["by_person"], false, "GIVEN WITHOUT BEING ASKED: {j}");
    // Off: nobody but the staff knows of it.
    assert_eq!(
        w.read("both", &own).await["x"],
        json!({ "badge": "b" }),
        "READ BEFORE IT IS GIVEN"
    );
    let r = w.patch("both", "individual", &own, on(say.clone())).await;
    assert_eq!(refused(&r), unknown, "WRITTEN BEFORE IT IS GIVEN: {}", r.1);

    // How many people would find a value there: for who may edit them, and of a field they read.
    let count = async |who: &str, field: &str| {
        let path = format!("/v1/usage/individual?field={field}");
        let r = w.call("GET", &path, who, None).await;
        match r.0 {
            StatusCode::OK => r.1["fields"][0]["records"].to_string(),
            _ => W::code(&r.1).unwrap_or("none").to_string(),
        }
    };
    assert_eq!(
        count("manager", "x.share").await,
        "2",
        "HOW MANY HOLD A VALUE"
    );
    assert_eq!(count("manager", "x.secret").await, "3");
    assert_eq!(count("manager", "x.nowhere").await, "field.unknown");
    for who in ["child", "both"] {
        let r = count(who, "x.share").await;
        assert!(r.parse::<i64>().is_err(), "THE COUNT IS TOLD TO {who}: {r}");
    }

    let given = json!({ "by_person": true });
    let r = w.patch("manager", "tenant_field", &share, given).await;
    assert_eq!(r.0, StatusCode::OK, "{}", r.1);

    // Theirs to read, and offered as theirs.
    let mine = json!({ "share": "staff", "badge": "b" });
    assert_eq!(w.read("both", &own).await["x"], mine, "NOT THEIRS TO READ");
    let (_, meta) = w.call("GET", "/v1/meta/individual", "both", None).await;
    let offered: Vec<(&str, bool)> = meta["own_fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["code"].as_str().unwrap(), f["by_person"] == true))
        .collect();
    assert_eq!(offered.len(), 2, "{offered:?}");
    assert!(
        offered.contains(&("share", true)) && offered.contains(&("badge", false)),
        "{offered:?}"
    );
    // A pupil they view is not them.
    for id in [&child, &empty] {
        let j = w.read("both", id).await;
        assert!(
            j["x"].get("share").is_none(),
            "ANOTHER PERSON'S ANSWER IS READ: {j}"
        );
        let r = w.patch("both", "individual", id, on(say.clone())).await;
        assert_eq!(
            refused(&r),
            unknown,
            "ANOTHER PERSON'S ANSWER IS WRITTEN: {}",
            r.1
        );
    }

    // Theirs to write: alone, or beside what else is theirs.
    let r = w.patch("both", "individual", &own, on(say.clone())).await;
    assert_eq!(r.0, StatusCode::OK, "NOT THEIRS TO WRITE: {}", r.1);
    let both = json!({ "phone": "0102", "x": { "share": "again" } });
    let r = w.patch("both", "individual", &own, both).await;
    assert_eq!(r.0, StatusCode::OK, "{}", r.1);
    assert_eq!(w.read("manager", &own).await["x"]["share"], "again");
    // Never beside what is not: a field they only read, one they do not, a field of the pack.
    let r = w
        .patch(
            "both",
            "individual",
            &own,
            on(json!({ "share": "z", "badge": "z" })),
        )
        .await;
    assert_eq!(
        refused(&r),
        (403, "access.forbidden"),
        "A FIELD THEY ONLY READ IS WRITTEN: {}",
        r.1
    );
    let r = w
        .patch(
            "both",
            "individual",
            &own,
            on(json!({ "share": "z", "secret": "z" })),
        )
        .await;
    assert_eq!(refused(&r), unknown, "{}", r.1);
    let r = w
        .patch(
            "both",
            "individual",
            &own,
            json!({ "last_name": "Z", "support_kind": "individual", "x": { "share": "z" } }),
        )
        .await;
    assert_eq!(
        refused(&r),
        (403, "access.forbidden"),
        "A FIELD OF THE STAFF IS WRITTEN: {}",
        r.1
    );
    assert_eq!(w.read("manager", &own).await["x"]["share"], "again");

    // The child answers for themself; a parent does not, neither for them nor beside what a guardian may change.
    let r = w
        .patch("child", "individual", &child, on(json!({ "share": "me" })))
        .await;
    assert_eq!(r.0, StatusCode::OK, "{}", r.1);
    let read = json!({ "read_by": ["parent", "remote_coordinator"] });
    let r = w.patch("manager", "tenant_field", &share, read).await;
    assert_eq!(r.0, StatusCode::OK, "{}", r.1);
    let city = json!({ "city": "Nantes" });
    let r = w.patch("parent", "individual", &child, city).await;
    assert_eq!(r.0, StatusCode::OK, "{}", r.1);
    // A parent reads their child's row as a summary: the field is not there for them, and a write of it alone names
    // nothing a guardian may change. Someone who reads the field as staff and is the child's guardian too is told no.
    w._db
        .add_guardian(w.tenant, ActorId(w.id["both"]), w.site, &[w.id["child"]])
        .await;
    let alone = on(json!({ "share": "p" }));
    let beside = json!({ "city": "Lyon", "x": { "share": "p" } });
    let (forbidden, not_found) = ((403, "access.forbidden"), (404, "record.not_found"));
    let r = w
        .patch("both", "individual", &child, json!({ "city": "Nice" }))
        .await;
    assert_eq!(r.0, StatusCode::OK, "{}", r.1);
    let mut wrong = vec![];
    for (body, by, id, acting, want) in [
        (&beside, "both", &child, false, forbidden),
        (&alone, "both", &child, false, forbidden),
        (&beside, "parent", &child, false, unknown),
        (&alone, "parent", &child, false, not_found),
        (&beside, "parent", &child, true, not_found),
        (&alone, "parent", &child, true, not_found),
        // Their own record, while they act for their child.
        (&alone, "both", &own, true, forbidden),
    ] {
        let path = format!("/v1/records/individual/{id}");
        let (_, cur) = w.call("GET", &path, "manager", None).await;
        let mut body = body.clone();
        body["version"] = cur["version"].clone();
        let mut b = Request::builder()
            .method("PATCH")
            .uri(&path)
            .header("authorization", format!("Bearer {}", w.tok[by]))
            .header("content-type", "application/json");
        if acting {
            b = b.header("x-acting-for", w.id["child"].to_string());
        }
        let req = b.body(Body::from(body.to_string())).unwrap();
        let r = app(w.s.clone()).oneshot(req).await.unwrap();
        let st = r.status();
        let bytes = r.into_body().collect().await.unwrap().to_bytes();
        let j: J = serde_json::from_slice(&bytes).unwrap_or(J::Null);
        let who = match acting {
            false => "A PARENT ANSWERS FOR THEIR CHILD",
            true => "ANSWERED WHILE ACTING FOR SOMEONE",
        };
        let r = (st, j);
        if refused(&r) != want {
            wrong.push(format!("{who}: {by} {body} {} {}", r.0, r.1));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(w.read("manager", &child).await["x"]["share"], "me");

    // Only a person has a person. Taken back, it is the staff's again.
    let mut other = def("own", "text", json!({ "by_person": true }));
    other["entity"] = json!("learner");
    let r = w
        .call("POST", "/v1/records/tenant_field", "manager", Some(other))
        .await;
    let no_person = (422, "tenant_field.no_person");
    assert_eq!(refused(&r), no_person, "GIVEN TO NOBODY: {}", r.1);
    let back = json!({ "by_person": false, "read_by": null });
    let r = w.patch("manager", "tenant_field", &share, back).await;
    assert_eq!(r.0, StatusCode::OK, "{}", r.1);
    assert_eq!(
        w.read("both", &own).await["x"],
        json!({ "badge": "b" }),
        "STILL READ ONCE TAKEN BACK"
    );
}

/// A value has its definition's type and rules, goes with its record (one version, one list of refusals, one preview),
/// and a write changes only the codes it names.
#[tokio::test]
async fn values_are_typed_and_written_with_their_record() {
    let Some(w) = world().await else { return };
    let list = json!({ "code": "sizes", "label": "Sizes" });
    let list = w.create("manager", "option_list", list).await;
    let elsewhere = json!({ "code": "tints", "label": "Tints" });
    let elsewhere = w.create("manager", "option_list", elsewhere).await;
    let mut value = BTreeMap::new();
    for (code, l) in [("s", &list), ("m", &list), ("red", &elsewhere)] {
        let v = json!({ "list_id": l, "code": code, "label": code });
        value.insert(code, w.create("manager", "option_value", v).await);
    }
    let bounds = json!({ "min_value": 0, "max_value": 10 });
    for (code, ty, more) in [
        ("note", "text", json!({ "max_len": 5 })),
        ("story", "long_text", json!({})),
        ("height", "int", bounds.clone()),
        ("rate", "decimal", bounds),
        ("since", "date", json!({})),
        ("vip", "bool", json!({})),
        ("size", "choice", json!({ "list_id": list })),
        ("sizes", "choices", json!({ "list_id": list })),
    ] {
        w.define(code, ty, more).await;
    }
    let (s, m, red) = (&value["s"], &value["m"], &value["red"]);
    let x = json!({
        "note": "hello", "height": 3, "rate": "2.5", "since": "2026-01-31", "vip": false, "size": s, "sizes": [s],
    });
    let id = w
        .create("manager", "individual", w.person("tutor", "tutor", x))
        .await;
    let kept = w.read("manager", &id).await;
    assert_eq!(kept["x"]["rate"], "2.5000", "{kept}");
    assert_eq!(kept["x"]["story"], J::Null, "{kept}");

    for (code, bad, why) in [
        ("note", json!("too long"), "field.too_long"),
        ("note", json!(3), "field.wrong_type"),
        ("height", json!(11), "field.too_large"),
        ("height", json!("tall"), "field.wrong_type"),
        ("rate", json!("-0.1"), "field.too_small"),
        ("rate", json!("0.00001"), "field.decimal_scale"),
        ("since", json!("2026-02-30"), "field.wrong_type"),
        ("vip", json!("maybe"), "field.wrong_type"),
        ("size", json!(red), "field.ref_not_found"),
        ("size", json!("s"), "field.wrong_type"),
        ("sizes", json!([m, red]), "field.ref_not_found"),
        ("sizes", json!([m, m]), "field.repeated_option"),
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

    // A retired choice stays where it is and is not chosen anew.
    w.archive("option_values", s).await;
    let body = w.person("tutor", "both", json!({ "size": s }));
    let path = "/v1/records/individual";
    let r = w.call("POST", path, "manager", Some(body)).await;
    assert_eq!(
        refused(&r),
        (404, "field.ref_not_found"),
        "CHOSEN ANEW: {}",
        r.1
    );
    let r = w
        .patch(
            "manager",
            "individual",
            &id,
            json!({ "x": { "sizes": [s, m] } }),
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

    let both = json!({ "kind": "nobody", "x": { "height": 99 } });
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

/// `required` is asked of the person who creates a record and reads the field there; code that creates one goes
/// through. An agency has a bounded number of active fields.
#[tokio::test]
async fn a_required_field_is_asked_of_a_person() {
    let Some(w) = world().await else { return };
    let id = w.define("badge", "text", json!({ "required": true })).await;
    let path = "/v1/records/individual";
    for x in [json!({}), json!({ "badge": null }), json!({ "badge": "" })] {
        let body = w.person("tutor", "tutor", x);
        let r = w.call("POST", path, "manager", Some(body)).await;
        assert_eq!(refused(&r), (422, "field.missing"), "{}", r.1);
        assert_eq!(r.1["params"]["field"], "x.badge", "{}", r.1);
    }
    let mut silent = w.person("tutor", "tutor", json!({}));
    silent.as_object_mut().unwrap().remove("x");
    let r = w.call("POST", path, "manager", Some(silent)).await;
    assert_eq!(refused(&r), (422, "field.missing"), "x left out: {}", r.1);

    let ctx = kernel_api::RequestCtx::user(w.tenant, ActorId(w.id["manager"]));
    let text = |s: &str| kernel_api::Value::Text(s.into());
    let made = kernel_api::Record::from([
        ("site_id".to_string(), kernel_api::Value::Uuid(w.site)),
        ("first_name".to_string(), text("Ada")),
        ("last_name".to_string(), text("Byrd")),
        ("kind".to_string(), text("tutor")),
    ]);
    let mut other = made.clone();
    let made = kernel_api::Records::create(&*w.s.kernel, &ctx, "individuals", made).await;
    let Some(kernel_api::Value::Uuid(old)) = made.expect("code creates")["id"].clone().into()
    else {
        panic!("no id")
    };
    let old = old.to_string();
    let r = w
        .patch(
            "manager",
            "individual",
            &old,
            json!({ "first_name": "Eve" }),
        )
        .await;
    assert_eq!(
        r.0,
        StatusCode::OK,
        "without a value it stays valid: {}",
        r.1
    );
    // Code that names another of the fields is no person either.
    w.define("note", "text", json!({})).await;
    let x = json!({ "note": "n" });
    other.insert("x".into(), kernel_api::Value::Json(x.clone()));
    let r = kernel_api::Records::create(&*w.s.kernel, &ctx, "individuals", other).await;
    assert!(r.is_ok(), "CODE THAT SENDS ONE: {r:?}");

    // An import leaves it without a value, whatever its rows name.
    let mut rows = vec![w.person("tutor", "nobody", json!({}))];
    rows[0].as_object_mut().unwrap().remove("x");
    for x in [x, json!({ "badge": "" })] {
        rows.push(w.person("tutor", "nobody", x));
    }
    let items: Vec<J> = rows.iter().map(|r| json!({ "fields": r })).collect();
    let bulk = "/v1/bulk/individual/create";
    let body = json!({ "items": items });
    let (st, job) = w.call("POST", bulk, "manager", Some(body)).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    let (st, j) = w.call("POST", "/test/timers/run", "runner", None).await;
    assert!(st.is_success(), "{j}");
    let path = format!("/v1/bulk/individual/jobs/{}", job["id"].as_str().unwrap());
    let (_, job) = w.call("GET", &path, "manager", None).await;
    let done = job["results"].as_array().unwrap();
    assert!(
        done.len() == 3 && done.iter().all(|i| i["outcome"] == "ok"),
        "AN IMPORT: {job}"
    );

    // Someone who may not read the field is not told of it: a parent adds their child.
    let mut child = w.person("learner", "child", json!({}));
    child.as_object_mut().unwrap().remove("x");
    let path = "/v1/records/individual";
    let (st, j) = w.call("POST", path, "parent", Some(child)).await;
    assert_eq!(st, StatusCode::CREATED, "A FIELD THEY DO NOT READ: {j}");
    assert!(!j.to_string().contains("badge"), "{j}");

    let empty = json!({ "x": { "badge": null } });
    let r = w.patch("manager", "individual", &old, empty).await;
    assert_eq!(refused(&r), (422, "field.null_not_allowed"), "{}", r.1);

    for n in 2..50 {
        w.define(&format!("f{n}"), "bool", json!({})).await;
    }
    let one = def("more", "bool", json!({}));
    let path = "/v1/records/tenant_field";
    let r = w.call("POST", path, "manager", Some(one.clone())).await;
    assert_eq!(refused(&r), (422, "tenant_field.too_many"), "{}", r.1);
    // A limit set below what is there stops new fields only.
    let mut lower = w.s.manifest.clone();
    let key = "tenant_fields.per_entity_max".to_string();
    lower.pack_config.insert(key, json!(1));
    let low = w._db.kernel(Arc::new(SystemClock)).with_manifest(&lower);
    let (_, cur) = w
        .call("GET", &format!("{path}/{id}"), "manager", None)
        .await;
    let label = kernel_api::Record::from([
        ("label".to_string(), text("Badge number")),
        (
            "version".to_string(),
            kernel_api::Value::Int(cur["version"].as_i64().unwrap()),
        ),
    ]);
    let at = kernel_api::RecordId(id.parse().unwrap());
    let r = kernel_api::Records::update(&low, &ctx, "tenant_fields", at, label).await;
    assert!(r.is_ok(), "BELOW WHAT IS THERE: {r:?}");
    let more = one.as_object().unwrap().iter().map(|(k, v)| {
        let v = v.as_str().map_or(kernel_api::Value::Null, text);
        (k.clone(), v)
    });
    let more = more.filter(|(_, v)| *v != kernel_api::Value::Null);
    let r = kernel_api::Records::create(&low, &ctx, "tenant_fields", more.collect()).await;
    assert!(
        format!("{r:?}").contains("too_many"),
        "the limit is low: {r:?}"
    );
    w.archive("tenant_fields", &id).await;
    w.create("manager", "tenant_field", one).await;
    let back = format!("/v1/commands/tenant_fields/{id}/reactivate");
    let r = w.call("POST", &back, "manager", Some(json!({}))).await;
    assert_eq!(refused(&r), (422, "tenant_field.too_many"), "{}", r.1);
}

/// An event of a write names the added fields it changed, never their values.
#[tokio::test]
async fn an_event_names_the_changed_fields() {
    let mut man = manifest::tutoring().clone();
    let told = r#"
id: probe
version: 1
label: automation.pair_matched
run_as: reminders
trigger: { record_changed: { entity: individual, fields: [] } }
actions:
  - notify: { id: tell, to: actor_id, channel: in_app, template: message.pair.matched, purpose: session_updates }
"#;
    let probe = serde_yaml_ng::from_str(told).unwrap();
    man.automations.automations.push(probe);
    let Some(w) = world_of(Box::leak(Box::new(man))).await else {
        return;
    };
    w.define("badge", "text", json!({})).await;
    w.define("note", "text", json!({})).await;
    let x = json!({ "badge": "B-17", "note": "same" });
    let id = w
        .create("manager", "individual", w.person("tutor", "tutor", x))
        .await;
    let x = json!({ "x": { "badge": "B-18", "note": "same" } });
    let r = w.patch("manager", "individual", &id, x).await;
    assert_eq!(r.0, StatusCode::OK, "{}", r.1);
    let named = "SELECT count(*) FROM jobs WHERE event->'fields' = '[\"x.badge\"]'";
    assert_eq!(w._db.scalar(named).await, 1, "THE EVENT");
    let value = "SELECT count(*) FROM jobs WHERE event::text LIKE '%B-1%'";
    assert_eq!(w._db.scalar(value).await, 0, "no value");
}

/// The form's description and an export offer a tenant's field to who may read it by a role, and to nobody else: for
/// anyone else its name is as unknown as one that does not exist. A choice is exported by its label.
#[tokio::test]
async fn a_field_is_offered_and_exported_to_who_reads_it() {
    let Some(w) = world().await else { return };
    let list = json!({ "code": "colour", "label": "Colour" });
    let list = w.create("manager", "option_list", list).await;
    let red =
        json!({ "list_id": list, "code": "red", "label": "Red", "labels": { "fr": "Rouge" } });
    let red = w.create("manager", "option_value", red).await;
    let blue = json!({ "list_id": list, "code": "blue", "label": "Blue" });
    let blue = w.create("manager", "option_value", blue).await;
    let size = json!({ "code": "size", "label": "Size" });
    let size = w.create("manager", "option_list", size).await;
    let large = json!({ "list_id": size, "code": "large", "label": "Large" });
    w.create("manager", "option_value", large).await;
    let named = json!({ "read_by": ["tutor"], "labels": { "fr": "Insigne" } });
    w.define("badge", "text", named).await;
    w.define("colour", "choice", json!({ "list_id": list }))
        .await;
    w.define("shades", "choices", json!({ "list_id": list }))
        .await;
    let x = json!({ "badge": "=b1", "colour": red, "shades": [red, blue] });
    let own = w.person("tutor", "both", x.clone());
    w.create("manager", "individual", own).await;
    w.create("manager", "individual", w.person("learner", "nobody", x))
        .await;

    let offered = async |who: &str, q: &str| {
        let path = format!("/v1/meta/individual{q}");
        let (st, j) = w.call("GET", &path, who, None).await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        j["own_fields"].clone()
    };
    let all = offered("manager", "?locale=fr").await;
    assert_eq!(all[0]["name"], "x.badge", "{all}");
    assert_eq!(all[0]["label"], "Insigne", "{all}");
    assert_eq!(
        all[1]["choices"],
        json!({ "entity": "option_value", "by": "list_id", "list": list })
    );
    let texts = |j: &J| -> Vec<(String, bool)> {
        let all = j[1]["options"].as_array().unwrap().iter();
        all.map(|o| (o["label"].as_str().unwrap().into(), o["retired"] == true))
            .collect()
    };
    let mut told = texts(&all);
    told.sort();
    let of_the_list = [("Blue".into(), false), ("Rouge".into(), false)];
    assert_eq!(told, of_the_list, "OPTIONS OF ITS OWN LIST");
    w.archive("option_values", &blue).await;
    let after = texts(&offered("manager", "").await);
    assert!(after.contains(&("Blue".into(), true)), "retired: {after:?}");
    let names = |j: J| -> Vec<String> {
        let all = j.as_array().expect("a list").iter();
        all.map(|f| f["code"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(
        names(offered("coord", "").await),
        ["badge", "colour", "shades"]
    );
    // Of a role that reads it, with no record to read it on: offered, and nothing in it.
    let tutor = names(offered("tutor", "").await);
    assert_eq!(tutor, ["badge"], "BY ROLE, NOT BY ROW");
    assert_eq!(names(offered("both", "").await), ["badge"]);
    for who in ["parent", "child", "other"] {
        assert_eq!(names(offered(who, "").await), [""; 0], "{who}");
    }

    let export = async |who: &str, q: &str| {
        let req = Request::builder()
            .uri(format!("/v1/records/individual/export.csv?{q}"))
            .header("authorization", format!("Bearer {}", w.tok[who]))
            .body(Body::empty())
            .unwrap();
        let r = app(w.s.clone()).oneshot(req).await.unwrap();
        let st = r.status();
        let bytes = r.into_body().collect().await.unwrap().to_bytes();
        (st, String::from_utf8(bytes.to_vec()).unwrap())
    };
    let (st, csv) = export("manager", "fields=x.badge,x.colour,x.shades&locale=fr").await;
    assert_eq!(st, StatusCode::OK, "{csv}");
    let mut lines = csv.lines();
    assert!(lines.next().unwrap().starts_with("\"Insigne\","), "{csv}");
    assert_eq!(
        lines
            .filter(|l| *l == "\"'=b1\",\"Rouge\",\"Rouge; Blue\"")
            .count(),
        2,
        "{csv}"
    );
    let (_, whole) = export("manager", "").await;
    assert!(whole.contains("\"Red\""), "with every column: {whole}");
    let (st, csv) = export("tutor", "fields=x.badge").await;
    assert_eq!(
        (st, csv.matches("b1").count()),
        (StatusCode::OK, 0),
        "{csv}"
    );
    // Two rows are theirs to view, and the field on one of them.
    let (_, csv) = export("both", "fields=x.badge").await;
    assert_eq!(csv.matches("b1").count(), 1, "{csv}");
    assert!(csv.lines().count() > 2, "both rows are there: {csv}");
    let mut told = vec![];
    for code in ["colour", "nowhere"] {
        let (st, j) = export("both", &format!("fields=x.{code}")).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
        told.push(j.replace(code, "-"));
    }
    assert_eq!(told[0], told[1], "hidden and unknown answer alike");
}

/// A list, its count and its export filter by a tenant's field, by its type, on the rows where the caller reads it: a
/// row on which it is hidden matches nothing, not even "is empty" or "not in".
#[tokio::test]
async fn a_list_filters_by_a_field_where_it_is_read() {
    let Some(w) = world().await else { return };
    let list = json!({ "code": "colour", "label": "Colour" });
    let list = w.create("manager", "option_list", list).await;
    let mut value = vec![];
    for code in ["red", "blue"] {
        let v = json!({ "list_id": list, "code": code, "label": code });
        value.push(w.create("manager", "option_value", v).await);
    }
    let (red, blue) = (&value[0], &value[1]);
    let given = json!({ "read_by": ["tutor"] });
    w.define("badge", "text", given.clone()).await;
    w.define("secret", "text", json!({})).await;
    w.define("size", "int", json!({})).await;
    w.define("fee", "decimal", json!({})).await;
    w.define("since", "date", json!({})).await;
    w.define("keen", "bool", json!({})).await;
    w.define("colour", "choice", json!({ "list_id": list }))
        .await;
    w.define("shades", "choices", json!({ "list_id": list }))
        .await;
    let x = json!({ "badge": "Blue_1", "secret": "s", "size": 9, "fee": "10.5", "since": "2026-03-02", "keen": true,
        "colour": red, "shades": [red, blue] });
    let one = w.person("tutor", "both", x);
    let one = w.create("manager", "individual", one).await;
    let y = json!({ "badge": "green", "size": 10, "fee": "9", "keen": false, "colour": blue, "shades": [blue] });
    let two = w.person("learner", "nobody", y);
    let two = w.create("manager", "individual", two).await;

    let ask = async |who: &str, q: String| {
        let (st, j) = w
            .call("GET", &format!("/v1/records/individual?{q}"), who, None)
            .await;
        if st != StatusCode::OK {
            return Err((st, j));
        }
        let rows = j["items"].as_array().unwrap().iter();
        let ids: Vec<String> = rows.map(|r| r["id"].as_str().unwrap().into()).collect();
        let (_, n) = w
            .call(
                "GET",
                &format!("/v1/records/individual/count?{q}"),
                who,
                None,
            )
            .await;
        assert_eq!(n["total"], ids.len(), "the count agrees: {q}");
        Ok(ids)
    };
    let term = |field: &str, op: &str, more: J| {
        let mut f = json!({ "field": format!("x.{field}"), "op": op });
        for (k, v) in more.as_object().unwrap() {
            f[k] = v.clone();
        }
        let text = f.to_string();
        let q: String = text.bytes().map(|b| format!("%{b:02X}")).collect();
        format!("filter={q}")
    };
    // Which of the two people the manager is answered, by type and operator.
    for (field, op, more, hits) in [
        ("badge", "eq", json!({ "value": "green" }), [false, true]),
        (
            "badge",
            "contains",
            json!({ "value": "blue_" }),
            [true, false],
        ),
        (
            "badge",
            "not_in",
            json!({ "values": ["green"] }),
            [true, false],
        ),
        ("secret", "is_not_empty", json!({}), [true, false]),
        ("size", "range", json!({ "from": 10 }), [false, true]),
        ("fee", "range", json!({ "from": "9.5" }), [true, false]),
        ("fee", "eq", json!({ "value": "10.50" }), [true, false]),
        (
            "since",
            "range",
            json!({ "to": "2026-03-03" }),
            [true, false],
        ),
        ("keen", "eq", json!({ "value": false }), [false, true]),
        ("colour", "in", json!({ "values": [red] }), [true, false]),
        (
            "shades",
            "contains_any",
            json!({ "values": [blue] }),
            [true, true],
        ),
        (
            "shades",
            "contains_any",
            json!({ "values": [red] }),
            [true, false],
        ),
    ] {
        let got = ask("manager", term(field, op, more)).await.unwrap();
        assert_eq!(
            [got.contains(&one), got.contains(&two)],
            hits,
            "{field} {op}"
        );
    }
    let path = format!("/v1/usage/option_value/{blue}");
    let (_, used) = w.call("GET", &path, "manager", None).await;
    let used: Vec<_> = used["fields"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["entity"] == "individual")
        .map(|f| (f["field"].as_str().unwrap(), f["records"].as_i64()))
        .collect();
    let held = [("x.colour", Some(1)), ("x.shades", Some(2))];
    assert_eq!(used, held, "the choice held in a tenant field");
    let plain = ask("manager", "f.x.badge=green".into()).await.unwrap();
    assert_eq!(plain, std::slice::from_ref(&two));

    // Beside a related set in one filter, never inside it: there, only the set's own fields are named.
    let green = json!({ "field": "x.badge", "op": "eq", "value": "green" });
    let within = |inner: &J| json!({ "field": "availability", "op": "exists", "where": inner });
    let monday = within(&json!({ "field": "weekday", "op": "eq", "value": "mon" }));
    let filter = |f: J| -> String {
        let q: String = f.to_string().bytes().map(|b| format!("%{b:02X}")).collect();
        format!("filter={q}")
    };
    let either = ask("manager", filter(json!({ "or": [monday, green] }))).await;
    assert_eq!(either.unwrap(), std::slice::from_ref(&two));
    let both = ask("manager", filter(json!({ "and": [green, monday] }))).await;
    assert_eq!(both.unwrap(), [""; 0]);
    let of_set = json!({ "field": "x.badge", "op": "exists", "where": green });
    for (f, code) in [
        (within(&green), "list.not_filterable"),
        (of_set, "filter.bad_operator"),
    ] {
        let (st, j) = ask("manager", filter(f)).await.unwrap_err();
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
        assert!(j.to_string().contains(code), "IN A RELATED SET: {j}");
        assert!(j.to_string().contains("x.badge"), "{j}");
    }

    // Theirs to view are both rows, and the field on their own only.
    assert_eq!(ask("both", String::new()).await.unwrap().len(), 2);
    for (op, more) in [
        ("is_empty", json!({})),
        ("not_in", json!({ "values": ["Blue_1"] })),
        ("eq", json!({ "value": "green" })),
        ("is_not_empty", json!({})),
        ("contains", json!({ "value": "e" })),
    ] {
        let got = ask("both", term("badge", op, more)).await.unwrap();
        assert!(!got.contains(&two), "a hidden value answers {op}");
    }
    let own = term("badge", "contains", json!({ "value": "blue" }));
    assert_eq!(ask("both", own).await.unwrap(), std::slice::from_ref(&one));

    let mut told = vec![];
    for code in ["secret", "nowhere"] {
        let r = ask("both", term(code, "is_empty", json!({})))
            .await
            .unwrap_err();
        assert_eq!(refused(&r), (422, "list.not_filterable"), "{}", r.1);
        told.push(r.1.to_string().replace(code, "-"));
    }
    assert_eq!(told[0], told[1], "hidden and unknown answer alike");
    let r = ask("other", term("badge", "is_empty", json!({}))).await;
    assert_eq!(refused(&r.unwrap_err()), (422, "list.not_filterable"));
    let r = ask("manager", term("size", "contains", json!({ "value": "1" }))).await;
    assert_eq!(refused(&r.unwrap_err()), (422, "filter.bad_operator"));
    let r = ask("manager", term("colour", "eq", json!({ "value": "red" }))).await;
    assert_eq!(refused(&r.unwrap_err()), (422, "filter.bad_value"));

    let (_, meta) = w.call("GET", "/v1/meta/individual", "manager", None).await;
    let ops = &meta["own_fields"][0]["operators"];
    let text = ["eq", "in", "not_in", "contains", "is_empty", "is_not_empty"];
    assert_eq!(ops, &json!(text), "{meta}");

    // An export filters as its list does.
    let q = term("badge", "not_in", json!({ "values": ["nothing"] }));
    let req = Request::builder()
        .uri(format!("/v1/records/individual/export.csv?fields=id&{q}"))
        .header("authorization", format!("Bearer {}", w.tok["both"]))
        .body(Body::empty())
        .unwrap();
    let r = app(w.s.clone()).oneshot(req).await.unwrap();
    let csv = r.into_body().collect().await.unwrap().to_bytes();
    let csv = String::from_utf8(csv.to_vec()).unwrap();
    assert!(csv.contains(&one) && !csv.contains(&two), "exported: {csv}");
}

/// What keeps a filter for later, or runs it for somebody else, does not take a tenant's field: it is refused when it
/// is saved, not when it is read.
#[tokio::test]
async fn a_kept_filter_names_no_field_of_a_tenant() {
    let Some(w) = world().await else { return };
    w.define("keen", "bool", json!({})).await;
    let keen = json!({ "field": "x.keen", "op": "eq", "value": true });
    let view = json!({ "name": "Keen", "definition": { "filter": keen } });
    let r = w.call("POST", "/v1/views/individual", "manager", Some(view));
    let r = r.await;
    assert_eq!(refused(&r), (422, "list.not_filterable"), "A SAVED VIEW");
    for at in ["filter", "part"] {
        let mut m = json!({ "id": "own_keen", "entity": "individual", "measure": "count", "labels": { "en": "Keen" } });
        if at == "part" {
            m["measure"] = json!("share");
        }
        m[at] = keen.clone();
        let body = json!({ "version": 0, "values": { "metrics.own": [m] } });
        let r = w.call("PATCH", "/v1/settings", "other", Some(body)).await;
        assert_eq!(refused(&r), (422, "list.not_filterable"), "A MEASURE: {at}");
    }
}

/// A module that is off is not there: what its records hold in a tenant's field is not counted.
#[tokio::test]
async fn a_choice_in_a_module_that_is_off_is_not_counted() {
    let Some(w) = world().await else { return };
    let list = json!({ "code": "colour", "label": "Colour" });
    let list = w.create("manager", "option_list", list).await;
    let red = json!({ "list_id": list, "code": "red", "label": "Red" });
    let red = w.create("manager", "option_value", red).await;
    let mut d = def("colour", "choice", json!({ "list_id": list }));
    d["entity"] = json!("learner");
    w.create("manager", "tenant_field", d).await;
    let learner = json!({ "site_id": w.site, "first_name": "Ada", "last_name": "Byrd", "level": "middle",
        "x": { "colour": red } });
    w.create("manager", "learner", learner).await;
    let mut held = vec![];
    for on in [true, false] {
        if !on {
            let t = w.tenant.0;
            w._db
                .exec(&format!(
                    "INSERT INTO config_values (tenant_id, id, key, value) \
                 VALUES ('{t}', gen_random_uuid(), 'modules.enabled', '[]'::jsonb)"
                ))
                .await;
        }
        let path = format!("/v1/usage/option_value/{red}");
        let (st, j) = w.call("GET", &path, "manager", None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let fs = j["fields"].as_array().unwrap();
        let f = |f: &&J| f["entity"] == "learner" && f["field"] == "x.colour";
        held.push(fs.iter().find(f).unwrap()["records"].clone());
    }
    assert_eq!(held, [json!(1), J::Null], "A MODULE THAT IS OFF");
}

/// Of an agency's list longer than one read, what may be picked is told before what was retired.
#[tokio::test]
async fn a_long_list_shows_what_may_be_picked_first() {
    let mut man = manifest::tutoring().clone();
    // These stay below what one read holds.
    let under = [
        "command.related_max",
        "kernel.memberships_read_max",
        "tenant_fields.per_entity_max",
    ];
    let under = under.map(|k| (k, 3));
    for (key, n) in [("kernel.list_limit_max", 4)].into_iter().chain(under) {
        let d = man.registry.iter_mut().find(|d| d.key == key);
        d.unwrap().default = json!(n);
    }
    let Some(w) = world_of(Box::leak(Box::new(man))).await else {
        return;
    };
    let list = json!({ "code": "colour", "label": "Colour" });
    let list = w.create("manager", "option_list", list).await;
    for n in 1..=6 {
        let code = format!("c{n}");
        let v = json!({ "list_id": list, "code": code, "label": code, "sort_order": n });
        let id = w.create("manager", "option_value", v).await;
        if n <= 4 {
            w.archive("option_values", &id).await;
        }
    }
    w.define("colour", "choice", json!({ "list_id": list }))
        .await;
    let path = "/v1/filter-catalogue/individual";
    let (st, j) = w.call("GET", path, "manager", None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let all = j["filters"].as_array().unwrap();
    let e = all.iter().find(|e| e["field"] == "x.colour").unwrap();
    let options = e["options"].as_array().unwrap().iter();
    let told: Vec<_> = options.map(|o| (&o["label"], &o["retired"])).collect();
    let (no, yes) = (json!(false), json!(true));
    let of = ["c5", "c6", "c1", "c2"].map(|c| json!(c));
    let want = vec![(&of[0], &no), (&of[1], &no), (&of[2], &yes), (&of[3], &yes)];
    assert_eq!(told, want, "WHAT MAY BE PICKED IS CUT");
}

/// ADR 039: who edits the settings is told every filter the agency may add, by name; its own fields too, and no other
/// agency's.
#[tokio::test]
async fn the_filter_catalogue_is_a_settings_editors() {
    let Some(w) = world().await else { return };
    w.define("badge", "text", json!({ "read_by": ["tutor"] }))
        .await;
    w.define("size", "int", json!({})).await;
    let list = json!({ "code": "colour", "label": "Colour" });
    let list = w.create("manager", "option_list", list).await;
    let value = async |code: &str, label: &str, more: J| {
        let mut v = json!({ "list_id": list, "code": code, "label": label });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        w.create("manager", "option_value", v).await
    };
    let blue = value(
        "blue",
        "Blue",
        json!({ "sort_order": 1, "labels": { "fr": "Bleu" } }),
    )
    .await;
    let red = value("red", "Red", json!({ "sort_order": 2 })).await;
    let path = format!("/v1/records/option_value/{red}/archive");
    let (st, j) = w.call("POST", &path, "manager", Some(json!({}))).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.define("colour", "choice", json!({ "list_id": list }))
        .await;
    let read = async |who: &str| {
        w.call(
            "GET",
            "/v1/filter-catalogue/individual?locale=fr",
            who,
            None,
        )
        .await
    };
    let (st, j) = read("manager").await;
    assert_eq!(st, StatusCode::OK, "{}", j["code"]);
    assert_eq!(
        j["limits"],
        json!({ "per_block": 20, "find_min": 2 }),
        "WHAT A CHOICE IS HELD TO"
    );
    let named = |j: &J, f: &str| {
        let all = j["filters"].as_array().unwrap();
        all.iter().find(|e| e["field"] == f).cloned()
    };
    let kind = named(&j, "kind").unwrap();
    assert_eq!(
        (&kind["group"], &kind["declared"]),
        (&json!("own"), &json!(true))
    );
    assert_eq!(
        (&kind["looks"], &kind["refused"]),
        (&json!(["chips", "list"]), &J::Null)
    );
    assert_eq!(
        kind["options"][1],
        json!({ "value": "learner", "label": "Élève", "retired": false }),
        "THE WORDS OF A CHOICE"
    );
    for e in j["filters"].as_array().unwrap() {
        let chips = e["looks"].as_array().unwrap().contains(&json!("chips"));
        let options = e["options"].as_array().unwrap();
        assert_eq!(chips, !options.is_empty(), "A CHOICE WITHOUT CHOICES: {e}");
        for o in options {
            let label = o["label"].as_str().unwrap();
            assert!(!label.starts_with("option."), "a key, not its text: {e}");
        }
    }
    let colour = named(&j, "x.colour").unwrap();
    assert_eq!(
        colour["options"],
        json!([
            { "value": blue, "label": "Bleu", "retired": false },
            { "value": red, "label": "Red", "retired": true }
        ]),
        "THE AGENCY'S OWN LIST"
    );
    let (_, l) = w
        .call(
            "GET",
            "/v1/filter-catalogue/learner?locale=fr",
            "manager",
            None,
        )
        .await;
    let states = named(&l, "status").unwrap()["options"].clone();
    let states = states
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["value"].clone());
    assert_eq!(
        states.collect::<Vec<_>>(),
        ["active", "archived"],
        "A STATE IS A CHOICE"
    );
    let state = &named(&l, "status").unwrap()["options"][1]["label"];
    assert_eq!(state, &json!("Archivé"), "THE WORDS OF A STATE");
    let reason = named(&j, "exit_reason").unwrap();
    assert_eq!(
        (&reason["internal"], &reason["declared"]),
        (&json!(true), &json!(false))
    );
    assert!(named(&j, "phone").is_none(), "a field of the person's view");
    let far = named(&j, "site_id.name").unwrap();
    assert_eq!(far["group"], "linked");
    assert_ne!(far["through"], "field.common.site", "a text, not its key");
    assert_eq!(named(&j, "children_count").unwrap()["group"], "count");
    assert_eq!(named(&j, "id").unwrap_or_default(), J::Null);
    assert_eq!(named(&j, "tenant_id").unwrap_or_default(), J::Null);
    let badge = named(&j, "x.badge").unwrap();
    assert_eq!(
        (&badge["group"], &badge["internal"]),
        (&json!("agency"), &json!(false))
    );
    let size = named(&j, "x.size").unwrap();
    assert_eq!(
        (&size["looks"], &size["internal"]),
        (&json!(["range"]), &json!(true))
    );

    let (st, theirs) = read("other").await;
    assert_eq!(st, StatusCode::OK, "{}", theirs["code"]);
    assert!(named(&theirs, "kind").is_some());
    assert!(
        named(&theirs, "x.badge").is_none(),
        "another agency's own field"
    );
    for who in ["coord", "tutor", "parent", "child"] {
        let (st, j) = read(who).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "{who} reads the catalogue");
        assert!(j.get("filters").is_none(), "{who}");
        assert!(j.get("limits").is_none(), "{who}");
    }
}

/// ADR 039: a chosen filter is timed on the agency's own data, and one the database cannot answer in time is refused.
#[tokio::test]
async fn a_chosen_filter_is_timed_and_refused_when_it_takes_too_long() {
    let Some(w) = world().await else { return };
    let ask = async |who: &str, field: &str| {
        let path = format!("/v1/filter-catalogue/individual/cost?field={field}");
        let (st, j) = w.call("GET", &path, who, None).await;
        (st, j["cost"].clone(), j["code"].clone())
    };
    for f in [
        "establishment_other",
        "modes",
        "actor_id",
        "managed_by.establishment_other",
        "site_id.name",
        // a count and a lookup the list does not take: read row by row
        "attendance_present",
        "special_needs",
    ] {
        let (st, cost, code) = ask("manager", f).await;
        assert_eq!(st, StatusCode::OK, "{f}: {code}");
        assert!(
            cost == J::Null || cost == "fine" || cost == "slow",
            "{f}: {cost}"
        );
        assert_eq!(
            cost == J::Null,
            matches!(f, "modes" | "actor_id"),
            "NOT TIMED: only what the list takes already is not: {f}"
        );
    }
    for f in ["nothing", "city", "tenant_id", "managed_by.nothing", ""] {
        let (st, _, code) = ask("manager", f).await;
        assert_eq!(
            (st.as_u16(), &code),
            (422, &json!("list.not_filterable")),
            "{f}"
        );
    }
    for who in ["coord", "tutor", "parent", "child"] {
        assert_eq!(
            ask(who, "establishment_other").await.0,
            StatusCode::FORBIDDEN,
            "{who} times a filter"
        );
    }
    // Another session holds the table: the probe waits, and the database stops it at the declared time. Not
    // `individuals`: every request reads the person's status there (k-access-end), long before a probe.
    let learners = async |field: &str| {
        let path = format!("/v1/filter-catalogue/learner/cost?field={field}");
        let (st, j) = w.call("GET", &path, "manager", None).await;
        (st, j["cost"].clone(), j["code"].clone())
    };
    let pause = |ms| tokio::time::sleep(std::time::Duration::from_millis(ms));
    let held = w
        ._db
        .exec("BEGIN; LOCK TABLE learners IN ACCESS EXCLUSIVE MODE; SELECT pg_sleep(9); COMMIT");
    let timed = async {
        pause(700).await;
        let from = std::time::Instant::now();
        let answer = learners("notes").await;
        // The table is free only 8.3 s after the probe began.
        assert!(
            from.elapsed().as_secs() < 7,
            "the probe waited for the table"
        );
        let path = "/v1/records/learner/values?field=level";
        // Four at once: two are read, and stopped in time; the others take no connection from anyone.
        let one = || w.call("GET", path, "manager", None);
        let four = tokio::join!(one(), one(), one(), one());
        let mut codes = [four.0, four.1, four.2, four.3].map(|(st, j)| {
            assert_eq!(st.as_u16(), 503, "{j}");
            j["code"].as_str().unwrap_or_default().to_string()
        });
        codes.sort();
        let (slow, busy) = ("filter.values_too_slow", "filters.busy");
        assert_eq!(codes, [slow, slow, busy, busy], "VALUES READ AT ONCE");
        answer
    };
    // Meanwhile one with an index needs no reading, and a second probe is refused at once instead of taking one more of
    // the connections every agency shares.
    let beside = async {
        pause(1500).await;
        let indexed = learners("last_name").await;
        let from = std::time::Instant::now();
        let second = learners("notes").await;
        (indexed, second, from.elapsed())
    };
    let (_, (st, cost, code), (indexed, second, waited)) = tokio::join!(held, timed, beside);
    assert_eq!(indexed.1, json!("fine"), "INDEXED IS NOT READ: {indexed:?}");
    assert_eq!(
        (second.0, &second.2),
        (StatusCode::SERVICE_UNAVAILABLE, &json!("filters.busy")),
        "TWO PROBES AT ONCE for one agency"
    );
    assert!(waited.as_millis() < 1000, "it waited its turn: {waited:?}");
    assert_eq!(
        (st, cost),
        (StatusCode::OK, json!("refused")),
        "a probe over its time: {code}"
    );
    assert_eq!(learners("notes").await.0, StatusCode::OK, "after it");

    // Requests given up before their answer: the database is still reading for the first, so no other gets a turn, and
    // no second read runs.
    let held = w
        ._db
        .exec("BEGIN; LOCK TABLE learners IN ACCESS EXCLUSIVE MODE; SELECT pg_sleep(4); COMMIT");
    let given_up = async {
        pause(700).await;
        let mut codes = vec![];
        for _ in 0..5 {
            let left = std::time::Duration::from_millis(500);
            let r = tokio::time::timeout(left, learners("notes")).await;
            codes.push(r.map_or(J::Null, |(_, _, code)| code));
        }
        let mut values = vec![];
        for _ in 0..5 {
            let left = std::time::Duration::from_millis(500);
            let path = "/v1/records/learner/values?field=level";
            let r = tokio::time::timeout(left, w.call("GET", path, "manager", None)).await;
            values.push(r.map_or(J::Null, |(_, j)| j["code"].clone()));
        }
        (codes, values)
    };
    let (_, (codes, values)) = tokio::join!(held, given_up);
    let busy = json!("filters.busy");
    assert_eq!(
        codes,
        [&J::Null, &busy, &busy, &busy, &busy].map(J::clone),
        "GIVEN UP, STILL READING"
    );
    assert_eq!(values[..2], [J::Null, J::Null]);
    assert_eq!(
        values[2..],
        vec!["filters.busy"; 3],
        "VALUES GIVEN UP, STILL READ"
    );
    // A read that has answered gives its turn back at once.
    tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
    for _ in 0..4 {
        let path = "/v1/records/learner/values?field=level";
        let (st, j) = w.call("GET", path, "manager", None).await;
        assert_eq!(st, StatusCode::OK, "ONE AFTER ANOTHER: {j}");
    }
}

/// ADR 039 decision 7: the values a filter offers are those of the rows the reader sees, narrowed by the other filters.
#[tokio::test]
async fn a_filter_offers_the_values_of_the_rows_the_reader_sees() {
    let Some(w) = world().await else { return };
    let item = async |kind: &str, code: &str, label: &str| {
        let v = json!({ "kind": kind, "code": code, "label": label });
        w.create("manager", "ref_item", v).await
    };
    let maths = item("subject", "maths", "Maths").await;
    let music = item("subject", "music", "Music").await;
    let boss = w.person("staff", "nobody", json!({}));
    let boss = w.create("manager", "individual", boss).await;
    for (kind, who, more) in [
        (
            "tutor",
            "tutor",
            json!({ "department": "Nord", "subject_ids": [maths, music], "profile_flags": ["minor"], "managed_by": boss }),
        ),
        (
            "tutor",
            "nobody",
            json!({ "department": "Nord", "subject_ids": [maths] }),
        ),
        (
            "learner",
            "nobody",
            json!({ "department": "100% Sud", "locale": "fr" }),
        ),
    ] {
        let mut p = w.person(kind, who, json!({}));
        p.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        w.create("manager", "individual", p).await;
    }
    let ask = async |who: &str, q: &str| {
        let path = format!("/v1/records/individual/values?{q}");
        let (st, j) = w.call("GET", &path, who, None).await;
        let code = j["code"].as_str().unwrap_or_default();
        assert!(st == StatusCode::OK || !code.is_empty(), "{st} {j}");
        if st != StatusCode::OK {
            return (vec![(code.to_string(), String::new(), 0)], false);
        }
        let text = |v: &J| v.as_str().unwrap_or_default().to_string();
        let all = j["values"].as_array().unwrap().iter();
        let all = all.map(|v| {
            (
                text(&v["value"]),
                text(&v["label"]),
                v["count"].as_i64().unwrap(),
            )
        });
        (all.collect(), j["more"].as_bool().unwrap())
    };
    let one = |v: &str, l: &str, n: i64| (v.to_string(), l.to_string(), n);

    let all = vec![one("Nord", "", 2), one("100% Sud", "", 1)];
    assert_eq!(ask("manager", "field=department").await, (all, false));
    // Pages, a search whose signs are plain letters, and the list's other filters.
    let first = ask("manager", "field=department&limit=1").await;
    assert_eq!(first, (vec![one("Nord", "", 2)], true), "a first page");
    let next = ask("manager", "field=department&limit=1&offset=1").await;
    assert_eq!(next, (vec![one("100% Sud", "", 1)], false), "the last page");
    let sud = vec![one("100% Sud", "", 1)];
    assert_eq!(
        ask("manager", "field=department&find=0%25%20s").await.0,
        sud
    );
    assert_eq!(
        ask("manager", "field=department&f.kind=learner").await.0,
        sud
    );
    let one_code = |c: &str| vec![one(c, "", 0)];
    let short = ask("manager", "field=department&find=s").await.0;
    assert_eq!(short, one_code("filter.find_too_short"));

    // Lists of references, by the name of each: one row counts once for each it holds.
    let subjects = vec![one(&maths, "Maths", 2), one(&music, "Music", 1)];
    assert_eq!(ask("manager", "field=subject_ids").await.0, subjects);
    let music = vec![one(&music, "Music", 1)];
    assert_eq!(ask("manager", "field=subject_ids&find=usi").await.0, music);

    // A person who sees only themself: nothing held by the others, neither a value nor a count.
    let own = ask("tutor", "field=department").await.0;
    assert_eq!(own, [one("Nord", "", 1)], "a value of a hidden row");
    // Their row names a person they cannot see.
    let named = ask("manager", "field=managed_by").await.0;
    assert_eq!(named, [one(&boss, "Ada Byrd", 1)]);
    let hidden = ask("tutor", "field=managed_by").await.0;
    assert_eq!(hidden, [], "a hidden person is offered");
    // Internal: the coordinator reads it at their site, which this row is of; `both` sees the row, and not the field.
    for who in ["manager", "coord"] {
        let r = ask(who, "field=profile_flags").await.0;
        assert_eq!(r, [one("minor", "", 1)], "{who}");
    }
    for who in ["both", "tutor"] {
        assert_eq!(
            ask(who, "field=profile_flags").await.0,
            [],
            "{who} is offered an internal value"
        );
    }
    // first_name: a text the list searches and does not filter.
    for f in ["first_name", "nothing", "created_at", "actor_id", ""] {
        let r = ask("manager", &format!("field={f}")).await.0;
        assert_eq!(r, one_code("list.not_filterable"), "{f}");
    }
    for q in ["field=kind&find=tut", "field=status&find=act"] {
        let r = ask("manager", q).await.0;
        let no = one_code("filter.not_searchable");
        assert_eq!(r, no, "A CODE IS NOT WHAT IS READ: {q}");
    }
    let path = "/v1/records/engagement/values?field=auto_paused&find=tr";
    let (_, j) = w.call("GET", path, "manager", None).await;
    assert_eq!(j["code"], "filter.not_searchable", "YES OR NO: {j}");
    // Who reads a summary of their child is refused the other fields, as by the list.
    w._db
        .exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, actor_id, department)
             VALUES ('{}', gen_random_uuid(), '{}', 'Lea', 'Byrd', 'learner', 'active', '{}', 'Est')",
            w.tenant.0, w.site, w.id["child"]
        ))
        .await;
    let kind = ask("parent", "field=kind").await.0;
    assert_eq!(
        kind,
        [one("learner", "", 1)],
        "the parent reads their child"
    );
    let out = ask("parent", "field=department").await.0;
    assert_eq!(out, one_code("list.summary_only"), "OUTSIDE THE SUMMARY");

    // Sixty values used once each, on rows whose list is no list: a page holds the declared most, and the pages follow
    // one order.
    w._db
        .exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, department, subject_ids)
             SELECT '{}', gen_random_uuid(), '{}', 'A', 'B', 'staff', 'active', 'D' || lpad((n * 37 % 60)::text, 2, '0'),
               'null'::jsonb FROM generate_series(0, 59) n",
            w.tenant.0, w.site
        ))
        .await;
    let page = async |q: &str| {
        let (v, more) = ask("manager", &format!("field=department&f.kind=staff&{q}")).await;
        (v.into_iter().map(|x| x.0).collect::<Vec<_>>(), more)
    };
    let named: Vec<String> = (0..60).map(|n| format!("D{n:02}")).collect();
    let (most, more) = page("limit=500").await;
    assert_eq!((most.len(), more), (50, true), "THE LARGEST PAGE");
    for n in [0, 20, 40] {
        let got = page(&format!("limit=20&offset={n}")).await.0;
        assert_eq!(got, named[n..n + 20], "ONE ORDER from {n}");
    }
    let r = ask("manager", "field=subject_ids&f.kind=staff").await.0;
    assert_eq!(r, [], "rows whose list is no list");
}

/// ADR 039 decisions 2, 9: the filters an agency chooses are kept in its screen document; a publish checks each against
/// the catalogue, the agency's records and their cost, and names every refusal at once.
#[tokio::test]
async fn a_publish_checks_every_filter_an_agency_chose() {
    let Some(w) = world().await else { return };
    let own = json!({ "entity": "learner", "code": "size", "type": "int", "label": "Size" });
    w.create("other", "tenant_field", own).await;
    let doc = |items: J| {
        let f = json!({ "page": "page.learners", "node": "filters", "items": items });
        json!({ "format": "screen-overlays/1", "filters": [f] })
    };
    let publish = async |doc: J| w.publish(doc).await;
    let good = doc(json!([
        { "id": "f_level", "field": "level", "look": "chips", "op": "in", "values": { "pick": ["high", "middle"] },
          "default": ["high"], "locked": true, "labels": { "en": "School year" }, "roles": ["coordinator"] },
        { "id": "f_site", "field": "site_id", "look": "search", "op": "in", "values": { "pick": [w.other_site] },
          "devices": ["web"], "place": "more" },
        { "id": "f_group", "field": "group_id", "look": "list", "op": "eq", "values": "in_use", "parent": "f_site" },
        { "id": "f_name", "field": "first_name", "look": "text", "op": "contains", "default": "a" },
        { "id": "f_born", "field": "birth_date", "look": "dates", "op": "range", "default": { "from": "2015-01-01" } },
        { "id": "f_new", "field": "created_at", "look": "date_shortcuts", "op": "relative", "default": { "span": "last_days", "n": 7 } },
        { "id": "f_unit", "field": "site_id.name", "look": "text", "op": "contains" },
        { "id": "f_size", "field": "x.size", "look": "range", "op": "range", "default": { "from": 3 } },
    ]));
    let (st, j) = publish(good.clone()).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["live"]["filters"], good["filters"], "kept as it was sent");
    assert_eq!(j["slow_filters"], json!([]));

    let item = |field: &str, look: &str, op: &str, more: J| {
        let mut x = json!({ "id": "f", "field": field, "look": look, "op": op });
        let more = more.as_object().unwrap().clone();
        x.as_object_mut().unwrap().extend(more);
        x
    };
    let level = |more: J| item("level", "chips", "in", more);
    let (field, form) = ("ui.overlay.filter_field", "ui.overlay.format");
    let (value, id) = ("filter.bad_value", "ui.overlay.unknown_id");
    for (x, code) in [
        (item("nothing", "text", "contains", json!({})), field),
        (item("tenant_id", "list", "in", json!({})), field),
        (item("x.nothing", "text", "contains", json!({})), field),
        (
            item("level", "range", "range", json!({})),
            "ui.overlay.filter_look",
        ),
        (
            item("level", "chips", "contains", json!({})),
            "ui.overlay.filter_operator",
        ),
        (
            item("first_name", "text", "in", json!({})),
            "ui.overlay.filter_operator",
        ),
        (
            level(json!({ "values": { "pick": ["nope"] } })),
            "filter.not_an_option",
        ),
        (
            level(json!({ "values": { "pick": ["high", "high"] } })),
            form,
        ),
        (
            level(json!({ "values": { "pick": ["high"] }, "default": ["middle"] })),
            form,
        ),
        (level(json!({ "locked": true })), form),
        (level(json!({ "default": "high" })), value),
        (level(json!({ "devices": ["fridge"] })), id),
        (level(json!({ "roles": ["nobody"] })), id),
        (level(json!({ "labels": { "xx": "A" } })), id),
        (
            level(json!({ "labels": { "en": " " } })),
            "ui.overlay.label_length",
        ),
        (
            level(json!({ "parent": "gone" })),
            "ui.overlay.filter_parent",
        ),
        (level(json!({ "parent": "f" })), "ui.overlay.filter_parent"),
        (level(json!({ "id": "F 1" })), form),
        (
            level(json!({ "labels": { "en": "a".repeat(500) } })),
            "ui.overlay.label_length",
        ),
        // Every text of another record's field: nothing to list.
        (item("site_id.name", "list", "in", json!({})), form),
        // Further back than a list takes.
        (
            item(
                "created_at",
                "date_shortcuts",
                "relative",
                json!({ "default": { "span": "this_month", "back": 200 } }),
            ),
            value,
        ),
        (
            item(
                "birth_date",
                "dates",
                "range",
                json!({ "default": { "from": "soon" } }),
            ),
            value,
        ),
        (
            item("site_id.name", "list", "in", json!({ "values": "in_use" })),
            form,
        ),
        (
            item(
                "x.size",
                "range",
                "range",
                json!({ "default": { "from": "big" } }),
            ),
            value,
        ),
        // A start value names no other field or operator than its filter's.
        (
            item(
                "birth_date",
                "dates",
                "range",
                json!({ "default": { "from": "2020-01-01", "field": "email" } }),
            ),
            value,
        ),
        (
            item(
                "birth_date",
                "dates",
                "range",
                json!({ "default": { "from": "2020-01-01", "op": "in" } }),
            ),
            value,
        ),
        (
            item(
                "first_name",
                "list",
                "in",
                json!({ "values": { "pick": [" "] } }),
            ),
            form,
        ),
        // A site of another agency is refused as one that does not exist.
        (
            item(
                "site_id",
                "list",
                "in",
                json!({ "values": { "pick": [w.site] } }),
            ),
            "ui.overlay.filter_value",
        ),
        (
            item(
                "site_id",
                "list",
                "in",
                json!({ "default": [Uuid::new_v4()] }),
            ),
            "ui.overlay.filter_value",
        ),
    ] {
        let (st, j) = publish(doc(json!([x]))).await;
        let got = (st.as_u16(), j["code"].as_str().unwrap_or_default());
        assert_eq!(got, (422, code), "{x}: {j}");
    }
    // One more than the catalogue says is refused, and that many is not.
    let (_, j) = w
        .call("GET", "/v1/filter-catalogue/learner", "manager", None)
        .await;
    let most = j["limits"]["per_block"].as_u64().unwrap();
    let mut many: Vec<J> = (0..=most)
        .map(|i| level(json!({ "id": format!("f{i}") })))
        .collect();
    let (_, j) = publish(doc(json!(many))).await;
    assert_eq!(j["code"], "ui.overlay.too_many_filters", "{j}");
    let away = json!({ "page": "page.learners", "node": "list", "items": [] });
    let away = json!({ "format": "screen-overlays/1", "filters": [away] });
    assert_eq!(
        publish(away).await.1["code"],
        id,
        "a table holds no filters"
    );

    let mut twice = doc(json!([]));
    twice["filters"] = json!([twice["filters"][0], twice["filters"][0]]);
    let (_, j) = publish(twice).await;
    assert_eq!(
        (&j["code"], &j["params"]["path"]),
        (&json!(form), &json!("filters.1")),
        "one block twice"
    );
    let (_, j) = publish(doc(json!([level(json!({})), level(json!({}))]))).await;
    let got = (&j["code"], &j["params"]["path"]);
    let want = (&json!(form), &json!("filters.0.items.1.id"));
    assert_eq!(got, want, "one id twice");

    // Every refusal at once, each with its place, also two of one kind on one field.
    let nope = |id: &str, look: &str| {
        let more = json!({ "id": id, "values": { "pick": ["nope"] } });
        item("level", look, "in", more)
    };
    let (_, j) = publish(doc(json!([nope("a", "chips"), nope("b", "list")]))).await;
    let all = j["errors"].as_array().unwrap().iter();
    let all: Vec<_> = all.map(|r| r["params"]["path"].as_str()).collect();
    let want = [Some("filters.0.items.0"), Some("filters.0.items.1")];
    assert_eq!(all, want, "EACH WITH ITS PLACE: {j}");
    let a = item("level", "chips", "in", json!({ "id": "a", "parent": "b" }));
    let b = item("mode", "chips", "in", json!({ "id": "b", "parent": "a" }));
    let c = item("nothing", "text", "contains", json!({ "id": "c" }));
    let (_, j) = publish(doc(json!([a, b, c]))).await;
    let all = j["errors"].as_array().unwrap().iter();
    let all: Vec<_> = all.map(|r| r["params"]["path"].as_str().unwrap()).collect();
    assert_eq!(
        all,
        [0, 1, 2].map(|i| format!("filters.0.items.{i}")),
        "{j}"
    );
    let live = w.call("GET", "/v1/screen-overlays", "other", None).await.1;
    assert_eq!(
        live["live"]["filters"], good["filters"],
        "a refused publish changes nothing"
    );

    // Filters the agency's own data makes too slow: one field, timed once and named at each.
    let by = |id: &str, op: &str| item("email", "text", op, json!({ "id": id }));
    let body = w
        .draft(doc(json!([by("a", "contains"), by("b", "eq")])))
        .await;
    let held = w
        ._db
        .exec("BEGIN; LOCK TABLE learners IN ACCESS EXCLUSIVE MODE; SELECT pg_sleep(5); COMMIT");
    let sent = async {
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        let path = "/v1/screen-overlays/publish";
        w.call("POST", path, "other", Some(body)).await
    };
    let (_, (st, j)) = tokio::join!(held, sent);
    let got = (st.as_u16(), &j["code"]);
    assert_eq!(got, (422, &json!("ui.overlay.filter_slow")), "{j}");
    assert_eq!(j["errors"].as_array().map(Vec::len), Some(2), "{j}");
    many.pop();
    let (st, j) = publish(doc(json!(many))).await;
    assert_eq!(st, StatusCode::OK, "AS MANY AS THE CATALOGUE SAYS: {j}");
}

/// A slow filter is published and named, and nothing is timed for a publish that is refused as it is asked.
#[tokio::test]
async fn a_slow_filter_is_published_with_a_warning() {
    let mut man = manifest::tutoring().clone();
    for (key, ms) in [("filters.slow_ms", 1), ("filters.refused_ms", 10000)] {
        let d = man.registry.iter_mut().find(|d| d.key == key);
        d.unwrap().default = json!(ms);
    }
    let Some(w) = world_of(Box::leak(Box::new(man))).await else {
        return;
    };
    let by = |id: &str, op: &str| json!({ "id": id, "field": "email", "look": "text", "op": op });
    let f = json!({ "page": "page.learners", "node": "filters", "items": [by("a", "contains"), by("b", "eq")] });
    let good = json!({ "format": "screen-overlays/1", "filters": [f] });
    let mut wrong = good.clone();
    wrong["filters"][0]["items"][0]["op"] = json!("range");
    let body = w.draft(good.clone()).await;
    let freed = std::sync::atomic::AtomicBool::new(false);
    let held = async {
        w._db
            .exec("BEGIN; LOCK TABLE learners IN ACCESS EXCLUSIVE MODE; SELECT pg_sleep(4); COMMIT")
            .await;
        freed.store(true, std::sync::atomic::Ordering::SeqCst);
    };
    let path = "/v1/screen-overlays/publish";
    let sent = async {
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        let mut old = body.clone();
        old["version"] = json!(body["version"].as_i64().unwrap() - 1);
        let mut mute = body.clone();
        mute["reason"] = json!(" ");
        let refused = async |asked: J, code: &str| {
            let (_, j) = w.call("POST", path, "other", Some(asked)).await;
            assert_eq!(j["code"], code, "{j}");
            let waited = freed.load(std::sync::atomic::Ordering::SeqCst);
            assert!(!waited, "TIMED FOR NOTHING: {code}");
        };
        refused(old, "record.stale").await;
        refused(mute, "field.missing").await;
        refused(w.draft(wrong).await, "ui.overlay.filter_operator").await;
        let body = w.draft(good).await;
        w.call("POST", path, "other", Some(body)).await
    };
    let ((), (st, j)) = tokio::join!(held, sent);
    assert_eq!(st, StatusCode::OK, "{j}");
    let both = json!(["filters.0.items.0", "filters.0.items.1"]);
    assert_eq!(j["slow_filters"], both, "SLOW, AND NAMED AT EACH");
}

/// An agency's own policies may hide a record from the person who publishes: chosen in a filter, it answers as a record
/// that does not exist.
#[tokio::test]
async fn a_publish_does_not_tell_a_record_hidden_from_the_publisher() {
    let Some(w) = world().await else { return };
    let v = json!({ "kind": "subject", "code": "old", "label": "Old" });
    let hidden = w.create("other", "ref_item", v).await;
    let publish = async |id: &str| {
        let x = json!({ "id": "f", "field": "subject_ids", "look": "list", "op": "contains_any", "values": { "pick": [id] } });
        let f = json!({ "page": "page.sessions", "node": "filters", "items": [x] });
        w.publish(json!({ "format": "screen-overlays/1", "filters": [f] }))
            .await
    };
    let (st, j) = publish(&hidden).await;
    assert_eq!(st, StatusCode::OK, "seen, it is taken: {j}");
    let base = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packs/tutoring/access/policies.cedar"),
    )
    .unwrap();
    let closed = format!(
        "{base}\n@id(\"test-no-old-items\")\nforbid (principal, action == Action::\"view\", resource is RefItem) when {{ resource.status == \"archived\" }};\n"
    );
    w.set_policies(w.other_tenant, &closed).await;
    w._db
        .exec(&format!(
            "UPDATE ref_items SET status = 'archived' WHERE id = '{hidden}'"
        ))
        .await;
    let (st, told) = publish(&hidden).await;
    let none = publish(&Uuid::new_v4().to_string()).await;
    assert_eq!(none.1["code"], "ui.overlay.filter_value", "{}", none.1);
    assert_eq!((st, &told), (none.0, &none.1), "A HIDDEN RECORD IS TOLD");
}

/// A field the pack marks sensitive is refused by a publish, with the reason.
#[tokio::test]
async fn a_publish_refuses_a_sensitive_field() {
    let mut man = manifest::tutoring().clone();
    let b = man.blueprints.iter_mut().find(|b| b.entity == "learner");
    let access = b.unwrap().access.as_mut().unwrap();
    access.sensitive.push("email".into());
    let Some(w) = world_of(Box::leak(Box::new(man))).await else {
        return;
    };
    let email = json!({ "id": "f", "field": "email", "look": "text", "op": "contains" });
    let f = json!({ "page": "page.learners", "node": "filters", "items": [email] });
    let doc = json!({ "format": "screen-overlays/1", "filters": [f] });
    let (_, j) = w.publish(doc).await;
    let got = (&j["code"], &j["params"]["why"]);
    let want = (&json!("ui.overlay.filter_field"), &json!("sensitive"));
    assert_eq!(got, want, "A SENSITIVE FIELD: {j}");
}

/// A publish refuses a choice its field cannot hold: a value of another list, or none at all.
#[tokio::test]
async fn a_publish_refuses_a_choice_of_another_list() {
    let Some(w) = world().await else { return };
    let publish = async |page: &str, x: J| {
        let f = json!({ "page": page, "node": "filters", "items": [x] });
        w.publish(json!({ "format": "screen-overlays/1", "filters": [f] }))
            .await
    };
    let mut lists = vec![];
    for code in ["colour", "size"] {
        let list = w
            .create(
                "other",
                "option_list",
                json!({ "code": code, "label": code }),
            )
            .await;
        let v = json!({ "list_id": list, "code": "one", "label": "One" });
        lists.push((list, w.create("other", "option_value", v).await));
    }
    let own = json!({ "entity": "learner", "code": "colour", "type": "choice", "label": "Colour", "list_id": lists[0].0 });
    w.create("other", "tenant_field", own).await;
    let mut items = vec![];
    for kind in ["subject", "level"] {
        let v = json!({ "kind": kind, "code": kind, "label": kind });
        items.push(w.create("other", "ref_item", v).await);
    }
    let gone = Uuid::new_v4().to_string();
    let mut wrong = vec![];
    for (page, field, op, pick, good) in [
        ("page.learners", "x.colour", "in", &lists[0].1, true),
        ("page.learners", "x.colour", "in", &lists[1].1, false),
        ("page.learners", "x.colour", "in", &gone, false),
        (
            "page.sessions",
            "subject_ids",
            "contains_any",
            &items[0],
            true,
        ),
        (
            "page.sessions",
            "subject_ids",
            "contains_any",
            &items[1],
            false,
        ),
        ("page.reports", "feeling_id", "in", &lists[0].1, false),
    ] {
        let x = json!({ "id": "f", "field": field, "look": "list", "op": op, "values": { "pick": [pick] } });
        let (st, j) = publish(page, x).await;
        let taken = st == StatusCode::OK;
        if taken != good || !(taken || j["code"] == "ui.overlay.filter_value") {
            wrong.push(format!("{field} {pick}: {st} {j}"));
        }
    }
    let wrong = wrong.join("; ");
    assert!(wrong.is_empty(), "A CHOICE OF ANOTHER LIST: {wrong}");
}

/// ADR 039 decision 5: a published filter lets that agency's list take its field, in every read of the list, until it is
/// published without it.
#[tokio::test]
async fn a_published_filter_enables_its_field_for_that_agency_only() {
    let Some(w) = world().await else { return };
    let learner = async |who: &str, site: Uuid, name: &str| {
        let email = format!("{}@example.test", name.to_lowercase());
        let body = json!({ "site_id": site, "first_name": name, "last_name": "Byrd", "level": "high", "notes": email });
        w.create(who, "learner", body).await
    };
    let ada = learner("other", w.other_site, "Ada").await;
    learner("other", w.other_site, "Bea").await;
    learner("manager", w.site, "Ada").await;
    let term = |op: &str, v: &str| {
        let t = json!({ "field": "notes", "op": op, "value": v }).to_string();
        let t = t
            .replace('{', "%7B")
            .replace('}', "%7D")
            .replace('"', "%22");
        format!("filter={t}")
    };
    let reads = [
        "/v1/records/learner?f.notes=ada@example.test".to_string(),
        format!("/v1/records/learner?{}", term("contains", "ada@")),
        format!(
            "/v1/records/learner/count?{}",
            term("eq", "ada@example.test")
        ),
        "/v1/records/learner/values?field=notes".to_string(),
        "/v1/records/learner/export.csv?f.notes=ada@example.test".to_string(),
    ];
    let view = json!({ "name": "Ada", "definition": { "filter": { "field": "notes", "op": "contains", "value": "ada" } } });
    let views = "/v1/views/learner";
    let refused = async |who: &str, when: &str| {
        // Who may publish the filters chooses from the values before a publish: see `values_to_choose_from`.
        let drafts = who == "other";
        for p in reads.iter().filter(|p| !drafts || !p.contains("/values?")) {
            let (st, j) = w.call("GET", p, who, None).await;
            let code = match p.contains("contains") {
                true => "filter.not_searchable",
                false => "list.not_filterable",
            };
            let got = (st.as_u16(), &j["code"]);
            assert_eq!(got, (422, &json!(code)), "{when}: {who} {p}: {j}");
        }
        let (st, _) = w.call("POST", views, who, Some(view.clone())).await;
        assert_eq!(st.as_u16(), 422, "{when}: {who} saves a view");
    };
    let publish = async |items: J| {
        let v = w.call("GET", "/v1/screen-overlays", "other", None).await.1;
        let f = json!({ "page": "page.learners", "node": "filters", "items": items });
        let doc = json!({ "format": "screen-overlays/1", "filters": [f] });
        let body = json!({ "version": v["version"], "draft": doc });
        let (st, j) = w
            .call("PUT", "/v1/screen-overlays/draft", "other", Some(body))
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let body = json!({ "version": j["version"], "reason": "filters" });
        body
    };
    let live = async |body: J| {
        let (st, j) = w
            .call("POST", "/v1/screen-overlays/publish", "other", Some(body))
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
    };

    let email = json!([{ "id": "f_mail", "field": "notes", "look": "text", "op": "contains" }]);
    refused("coord", "another agency's filter").await;
    let body = publish(email).await;
    refused("other", "a draft enables nothing").await;
    live(body).await;
    let read = async |p: &str| {
        let (st, j) = w.call("GET", p, "other", None).await;
        assert_eq!(st, StatusCode::OK, "{p}: {j}");
        j
    };
    for p in &reads[..2] {
        let j = read(p).await;
        let ids: Vec<_> = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| &r["id"])
            .collect();
        assert_eq!(ids, [&json!(ada)], "{p}");
    }
    assert_eq!(read(&reads[2]).await["total"], 1);
    assert_eq!(read(&reads[3]).await["values"].as_array().unwrap().len(), 2);
    let (st, j) = w.call("GET", &reads[4], "other", None).await;
    assert_eq!(st, StatusCode::OK, "the export: {j}");
    // Filtering only: a count by the field would list every value beside its number.
    for by in ["by", "distinct"] {
        let path = format!("/v1/records/learner/count?{by}=notes");
        let (st, j) = w.call("GET", &path, "other", None).await;
        let got = (st.as_u16(), &j["code"]);
        let want = json!("list.not_filterable");
        assert_eq!(got, (422, &want), "a filter opens grouping, {by}: {j}");
    }
    let found = read("/v1/records/learner?q=example.test").await;
    assert_eq!(
        found["items"],
        json!([]),
        "the free search keeps the pack's fields"
    );
    let (st, saved) = w.call("POST", views, "other", Some(view.clone())).await;
    assert_eq!(st, StatusCode::CREATED, "{saved}");
    let served = read(views).await;
    let one = &served["items"][0];
    assert_eq!(
        (&one["degraded"], &one["definition"]["filter"]["field"]),
        (&json!([]), &json!("notes")),
        "A LIVE FILTER DROPPED from a saved view: {served}"
    );
    let path = format!("{views}/{}", saved["id"].as_str().unwrap());
    let body = json!({ "definition": { "filter": { "field": "notes", "op": "eq", "value": "bea@example.test" } } });
    let (st, j) = w.call("PATCH", &path, "other", Some(body)).await;
    assert_eq!(st, StatusCode::OK, "A CHANGED VIEW REFUSED: {j}");
    refused("coord", "another agency's filter").await;

    let body = publish(json!([])).await;
    live(body).await;
    refused("other", "published without it").await;
    let after = read(views).await;
    let kept = &after["items"][0];
    assert_eq!(
        kept["degraded"][0]["code"], "view.filter_dropped",
        "{after}"
    );
}

/// Who may publish the agency's filters reads the values of a field no filter shows yet, to choose from them; the list
/// itself stays closed, and nobody else is told a value.
#[tokio::test]
async fn values_to_choose_from_before_a_filter_is_published() {
    let Some(w) = world().await else { return };
    let n = |site, note: &str| json!({ "site_id": site, "first_name": "Ann", "last_name": "Low", "level": "middle", "notes": note });
    w.create("manager", "learner", n(w.site, "Red")).await;
    w.create("other", "learner", n(w.other_site, "Blue")).await;
    let ask = async |who: &str, q: &str| {
        let path = format!("/v1/records/learner/values?{q}");
        let (st, j) = w.call("GET", &path, who, None).await;
        let values = j["values"].as_array().into_iter().flatten();
        let values: Vec<J> = values.map(|v| v["value"].clone()).collect();
        (st.as_u16(), values, j["code"].clone())
    };
    let given = |v: &str| (200, vec![json!(v)], J::Null);
    let refused = (422, vec![], json!("list.not_filterable"));
    assert_eq!(
        ask("other", "field=notes").await,
        given("Blue"),
        "TO CHOOSE FROM"
    );
    assert_eq!(ask("other", "field=notes&find=blu").await, given("Blue"));
    assert_eq!(ask("other", "field=notes&find=red").await.1, [] as [J; 0]);
    for who in ["manager", "coord", "tutor", "both"] {
        assert_eq!(
            ask(who, "field=notes").await,
            refused,
            "{who} IS TOLD VALUES"
        );
    }
    for f in ["tenant_id", "id", "nothing", "site_id.name"] {
        let got = ask("other", &format!("field={f}")).await;
        assert_eq!(got, refused, "NOT OFFERED: {f}");
    }
    let path = "/v1/records/learner?f.notes=Blue";
    let (st, j) = w.call("GET", path, "other", None).await;
    let got = (st.as_u16(), &j["code"]);
    assert_eq!(got, (422, &refused.2), "THE LIST OPENED: {j}");
}

/// A field no filter may show gives no value beside a published filter either, and an admin whose agency took the
/// settings away from them is told none.
#[tokio::test]
async fn values_to_choose_from_keep_the_catalogue_and_the_settings() {
    let refused = (422, json!("list.not_filterable"));
    let ask = async |w: &W, q: &str| {
        let path = format!("/v1/records/learner/values?{q}");
        let (st, j) = w.call("GET", &path, "other", None).await;
        (st.as_u16(), j["code"].clone())
    };
    let ann = |w: &W| json!({ "site_id": w.other_site, "first_name": "Ann", "last_name": "Low", "level": "middle", "notes": "Blue", "email": "ann@example.test" });

    let mut man = manifest::tutoring().clone();
    let b = man.blueprints.iter_mut().find(|b| b.entity == "learner");
    b.unwrap()
        .access
        .as_mut()
        .unwrap()
        .sensitive
        .push("email".into());
    let Some(w) = world_of(Box::leak(Box::new(man))).await else {
        return;
    };
    w.create("other", "learner", ann(&w)).await;
    let notes = json!([{ "id": "f_notes", "field": "notes", "look": "text", "op": "eq" }]);
    let f = json!({ "page": "page.learners", "node": "filters", "items": notes });
    let doc = json!({ "format": "screen-overlays/1", "filters": [f] });
    let (st, j) = w.publish(doc).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(ask(&w, "field=notes&f.notes=Blue").await, (200, J::Null));
    let got = ask(&w, "field=email&f.notes=Blue").await;
    assert_eq!(got, refused, "A FIELD NOT OFFERED, BESIDE ONE THAT IS");

    // The agency's own access rules leave its admin the reading of the settings alone.
    let pack = &manifest::tutoring().policies;
    let edit = "@id(\"admins-edit-settings\")\npermit (principal, action in [Action::\"view\", Action::\"edit\"],";
    assert!(pack.contains(edit));
    let set = pack.replace(edit, &edit.replace(", Action::\"edit\"", ""));
    let Some(w) = world().await else { return };
    w.create("other", "learner", ann(&w)).await;
    assert_eq!(ask(&w, "field=notes").await, (200, J::Null));
    w.set_policies(w.other_tenant, &set).await;
    let body = json!({ "version": 0, "draft": { "format": "screen-overlays/1", "filters": [] } });
    let path = "/v1/screen-overlays/draft";
    let (st, j) = w.call("PUT", path, "other", Some(body)).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{j}");
    let got = ask(&w, "field=notes").await;
    assert_eq!(got, refused, "WHO MAY NOT EDIT THE SETTINGS");
}

/// A looked-up name may be looked inside once it is published, also where the pack filters by it already, and a figure
/// keeps the pack's filters (ADR 039 decision 5).
#[tokio::test]
async fn a_published_text_filter_on_a_looked_up_name_is_taken_and_no_figure_opens() {
    let Some(w) = world().await else { return };
    let get = async |p: String| {
        let (st, j) = w.call("GET", &p, "other", None).await;
        (st.as_u16(), j["code"].as_str().unwrap_or("").to_string())
    };
    let inside = |f: &str| {
        let t = format!("%7B%22field%22:%22{f}%22,%22op%22:%22contains%22,%22value%22:%22a%22%7D");
        format!("/v1/records/occurrence?filter={t}")
    };
    let figure = "/v1/metrics/occurrence/hours_done?f.programme_label=x";
    let names = ["programme_label", "legacy_id"];
    for f in names {
        let got = get(inside(f)).await;
        assert_eq!(got, (422, "filter.not_searchable".into()), "{f}: no filter");
    }
    let one =
        |f: &str| json!({ "id": format!("f_{f}"), "field": f, "look": "text", "op": "contains" });
    let f = json!({ "page": "page.sessions", "node": "filters", "items": names.map(one) });
    let v = w.call("GET", "/v1/screen-overlays", "other", None).await.1;
    let doc = json!({ "format": "screen-overlays/1", "filters": [f] });
    let body = json!({ "version": v["version"], "draft": doc });
    let put = "/v1/screen-overlays/draft";
    let (st, j) = w.call("PUT", put, "other", Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let body = json!({ "version": j["version"], "reason": "filters" });
    let post = "/v1/screen-overlays/publish";
    let (st, j) = w.call("POST", post, "other", Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for f in names {
        assert_eq!(get(inside(f)).await.0, 200, "PUBLISHED IN VAIN: {f}");
    }
    let plain = "/v1/records/occurrence?f.programme_label=x".to_string();
    assert_eq!(get(plain).await.0, 200);
    let got = get(figure.into()).await;
    assert_eq!(got, (422, "list.not_filterable".into()), "A FIGURE OPENED");
}

/// ADR 039 decision 6: a filter on a field of a linked record reads it inside the reader's view of that record. One they
/// cannot see matches nothing, whatever the operator.
#[tokio::test]
async fn a_filter_through_a_reference_tells_nothing_of_a_hidden_record() {
    let Some(mut w) = world().await else { return };
    let units = w
        .call("GET", "/v1/records/org_unit", "manager", None)
        .await
        .1;
    let units = units["items"].as_array().unwrap();
    let id_of = |name: &str| {
        let u = units.iter().find(|u| u["name"] == name).unwrap();
        u["id"].as_str().unwrap().to_string()
    };
    let (net, south) = (id_of("Network"), id_of("South site"));
    let chief = ActorId(Uuid::new_v4());
    let net: Uuid = net.parse().unwrap();
    w._db.bootstrap_admin(w.tenant, chief, net, &[net]).await;
    let token = w.s.auth.issue(w.tenant, chief, 3600).unwrap();
    w.tok.insert("chief", token);

    let cohort = async |site: &str, name: &str| {
        let body = json!({ "site_id": site, "name": name });
        w.create("manager", "cohort", body).await
    };
    let red = cohort(&south, "Red").await;
    let blue = cohort(&w.site.to_string(), "Blue").await;
    for (name, group) in [("Ada", json!(red)), ("Bea", json!(blue)), ("Cyd", J::Null)] {
        let body =
            json!({ "site_id": w.site, "first_name": name, "last_name": "Byrd", "level": "high" });
        let id = w.create("manager", "learner", body).await;
        // Written as an older record holds it: today a learner joins a group of their own site only.
        if let Some(group) = group.as_str() {
            let set = format!("UPDATE learners SET group_id = '{group}' WHERE id = '{id}'");
            w._db.exec(&set).await;
        }
    }
    let ask = async |who: &str, op: &str, value: J| {
        let mut t = json!({ "field": "group_id.name", "op": op });
        match op {
            "in" | "not_in" => t["values"] = value,
            "is_empty" | "is_not_empty" => {}
            _ => t["value"] = value,
        }
        let t = t.to_string();
        let t = t
            .replace('{', "%7B")
            .replace('}', "%7D")
            .replace('"', "%22");
        let path = format!("/v1/records/learner?filter={t}");
        let (st, j) = w.call("GET", &path, who, None).await;
        if st != StatusCode::OK {
            return vec![j["code"].as_str().unwrap().to_string()];
        }
        let all = j["items"].as_array().unwrap().iter();
        all.map(|r| r["first_name"].as_str().unwrap().to_string())
            .collect()
    };
    let refused = ["list.not_filterable"];
    assert_eq!(ask("manager", "eq", json!("Blue")).await, refused, "before");

    let item = json!({ "id": "f", "field": "group_id.name", "look": "text", "op": "contains" });
    let f = json!({ "page": "page.learners", "node": "filters", "items": [item] });
    let doc = json!({ "format": "screen-overlays/1", "filters": [f] });
    let body = Some(json!({ "version": 0, "draft": doc }));
    let (st, j) = w
        .call("PUT", "/v1/screen-overlays/draft", "chief", body)
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let body = Some(json!({ "version": j["version"], "reason": "filters" }));
    let (st, j) = w
        .call("POST", "/v1/screen-overlays/publish", "chief", body)
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");

    let none: [&str; 0] = [];
    for (op, value, manager, coord) in [
        ("eq", json!("Blue"), &["Bea"][..], &["Bea"][..]),
        ("contains", json!("ed"), &["Ada"], &none),
        ("in", json!(["Red", "Blue"]), &["Ada", "Bea"], &["Bea"]),
        ("not_in", json!(["Blue"]), &["Ada"], &none),
        (
            "is_empty",
            J::Null,
            &["filter.bad_operator"],
            &["filter.bad_operator"],
        ),
        (
            "is_not_empty",
            J::Null,
            &["filter.bad_operator"],
            &["filter.bad_operator"],
        ),
    ] {
        assert_eq!(ask("manager", op, value.clone()).await, manager, "{op}");
        let got = ask("coord", op, value).await;
        assert_eq!(got, coord, "{op}: a hidden group is told");
    }
    let path = "/v1/records/learner/count?f.group_id.name=Red";
    let count = async |who: &str| w.call("GET", path, who, None).await.1["total"].clone();
    assert_eq!(
        (count("manager").await, count("coord").await),
        (json!(1), json!(0))
    );
    assert_eq!(
        ask("other", "eq", json!("Blue")).await,
        refused,
        "another agency"
    );
}

/// ADR 039 decision 6: who may read a linked record as a summary only is told nothing by a filter through it, what it
/// shows of itself included.
#[tokio::test]
async fn a_filter_through_a_summary_matches_nothing() {
    let Some(w) = world().await else { return };
    let site = w.other_site;
    let body =
        json!({ "site_id": site, "first_name": "Ada", "last_name": "Byrd", "level": "high" });
    w.create("other", "learner", body).await;
    let path = format!("/v1/records/org_unit/{site}");
    let name = w.call("GET", &path, "other", None).await.1["name"].clone();
    let name = name.as_str().unwrap().replace(' ', "%20");

    let item = |id: &str, f: &str, look: &str, op: &str| json!({ "id": id, "field": f, "look": look, "op": op });
    let f = json!({ "page": "page.learners", "node": "filters", "items": [
        item("a", "site_id.name", "text", "contains"), item("b", "site_id.parent_id", "list", "in") ] });
    let r = w
        .publish(json!({ "format": "screen-overlays/1", "filters": [f] }))
        .await;
    assert_eq!(r.0, StatusCode::OK, "{}", r.1);

    let total = async |q: &str| {
        let path = format!("/v1/records/learner/count?{q}");
        let (st, j) = w.call("GET", &path, "other", None).await;
        assert_eq!(st, StatusCode::OK, "{q}: {j}");
        j["total"].as_i64().unwrap()
    };
    let by_name = format!("f.site_id.name={name}");
    assert_eq!(total(&by_name).await, 1);
    // A seen record whose field is empty is not one of the values: kept.
    let apart = format!(
        "filter=%7B%22field%22:%22site_id.parent_id%22,%22op%22:%22not_in%22,%22values%22:[%22{}%22]%7D",
        Uuid::new_v4()
    );
    assert_eq!(total(&apart).await, 1, "a seen record with an empty field");
    assert_eq!(
        total("f.site_id.parent_id=").await,
        0,
        "AN EMPTY ID read every row"
    );
    // The field may be empty, and who asks sees the unit: still refused, or a hidden unit is told from none.
    let empty = "/v1/records/learner?filter=%7B%22field%22:%22site_id.parent_id%22,%22op%22:%22is_empty%22%7D";
    let j = w.call("GET", empty, "other", None).await.1;
    assert_eq!(
        j["code"], "filter.bad_operator",
        "EMPTINESS of a linked field"
    );
    // Every other read of the list takes it too; the field itself stays closed, and so does a second step.
    let mut answers = vec![];
    for path in [
        format!("export.csv?{by_name}"),
        format!("values?field=level&{by_name}"),
        "values?field=site_id.name".into(),
        "count?by=site_id.name".into(),
        "count?f.site_id.parent_id.name=x".into(),
    ] {
        let path = format!("/v1/records/learner/{path}");
        answers.push(w.call("GET", &path, "other", None).await.0.as_u16());
    }
    assert_eq!(answers, [200, 200, 422, 422, 422]);
    let view = json!({ "name": "Ada", "definition": { "filter": { "field": "site_id.name", "op": "contains", "value": "a" } } });
    let (st, j) = w
        .call("POST", "/v1/views/learner", "other", Some(view))
        .await;
    assert_eq!(st.as_u16(), 422, "a saved view: {j}");

    w.add_policies(
        w.other_tenant,
        r#"
@id("probe-no-unit")
forbid (principal, action == Action::"view", resource is OrgUnitRecord);
@id("probe-unit-summary")
permit (principal in Role::"manager", action == Action::"view_summary", resource is OrgUnitRecord)
when { resource.tenant == principal.tenant };
"#,
    )
    .await;
    let (_, j) = w.call("GET", "/v1/records/learner", "other", None).await;
    assert!(
        j["items"][0]["site_label"].is_string(),
        "the summary is read: {j}"
    );
    for q in [by_name, apart] {
        assert_eq!(total(&q).await, 0, "A SUMMARY matched: {q}");
    }
}

/// A published filter through a reference to a module's record is as unknown as any field once the module is off.
#[tokio::test]
async fn a_filter_through_a_module_that_is_off_is_unknown() {
    let mut man = manifest::tutoring().clone();
    // In the shipped pack every module needs the ones it refers to, so the case is built.
    let reporting = man.modules.iter_mut().find(|m| m.id == "reporting");
    reporting.unwrap().needs.modules.clear();
    let Some(w) = world_of(Box::leak(Box::new(man))).await else {
        return;
    };
    let item = json!({ "id": "a", "field": "occurrence_id.status", "look": "list", "op": "in" });
    let f = json!({ "page": "page.reports", "node": "filters", "items": [item] });
    let r = w
        .publish(json!({ "format": "screen-overlays/1", "filters": [f] }))
        .await;
    assert_eq!(r.0, StatusCode::OK, "{}", r.1);
    let path = "/v1/records/report_section?f.occurrence_id.status=planned";
    let ask = async || {
        let (st, j) = w.call("GET", path, "other", None).await;
        (st.as_u16(), j["code"].clone())
    };
    assert_eq!(ask().await, (200, J::Null));
    w._db
        .exec(&format!(
            "INSERT INTO config_values (tenant_id, id, key, value) \
             VALUES ('{}', gen_random_uuid(), 'modules.enabled', '[\"reporting\"]'::jsonb)",
            w.other_tenant.0
        ))
        .await;
    assert_eq!(
        ask().await,
        (422, json!("list.not_filterable")),
        "A LINK INTO A MODULE THAT IS OFF"
    );
}

impl W {
    /// Signs in `chief`, who may publish the agency's screens; answers the South site, which `coord` never sees.
    async fn chief(&mut self) -> Uuid {
        let (_, j) = self
            .call("GET", "/v1/records/org_unit", "manager", None)
            .await;
        let unit = |name: &str| -> Uuid {
            let all = j["items"].as_array().unwrap().iter();
            let u = all.clone().find(|u| u["name"] == name).unwrap();
            u["id"].as_str().unwrap().parse().unwrap()
        };
        let (net, who) = (unit("Network"), ActorId(Uuid::new_v4()));
        self._db
            .bootstrap_admin(self.tenant, who, net, &[net])
            .await;
        let token = self.s.auth.issue(self.tenant, who, 3600).unwrap();
        self.tok.insert("chief", token);
        self.id.insert("chief", who.0);
        unit("South site")
    }

    async fn publish_as_chief(&self, filters: J) {
        let (_, j) = self.call("GET", "/v1/screen-overlays", "chief", None).await;
        let doc = json!({ "format": "screen-overlays/1", "filters": filters });
        let body = Some(json!({ "version": j["version"], "draft": doc }));
        let (st, j) = self
            .call("PUT", "/v1/screen-overlays/draft", "chief", body)
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let body = Some(json!({ "version": j["version"], "reason": "filters" }));
        let (st, j) = self
            .call("POST", "/v1/screen-overlays/publish", "chief", body)
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }

    /// Makes `set` the policies of `tenant`, stored as a published version is. Publishing translates the whole set for
    /// every role first: most of a minute here, and the tests of the publish itself hold that check.
    async fn set_policies(&self, tenant: TenantId, set: &str) {
        let (tenant, id) = (tenant.0, Uuid::new_v4());
        let sql = format!(
            "INSERT INTO access_policies (tenant_id, id, version, source) VALUES ('{tenant}', '{id}', 1, $set${set}$set$)"
        );
        self._db.exec(&sql).await;
    }

    /// `set_policies`: the pack's and `more`.
    async fn add_policies(&self, tenant: TenantId, more: &str) {
        let set = format!("{}\n{more}", self.s.manifest.policies);
        self.set_policies(tenant, &set).await;
    }

    /// Puts `filters` live as an earlier release accepted them: nothing checks them against today's pack.
    async fn accepted_before(&self, filters: J) {
        self.publish_as_chief(json!([])).await;
        let doc = json!({ "format": "screen-overlays/1", "filters": filters });
        self._db
            .exec(&format!("UPDATE ui_overlays SET live = '{doc}'"))
            .await;
    }

    /// The filters `who` is given on the pages of `entity`.
    async fn given(&self, who: &str, entity: &str) -> J {
        let path = format!("/v1/screens/{entity}/live?locale=fr");
        let (st, j) = self.call("GET", &path, who, None).await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        j["filters"].clone()
    }
}

/// The ids of the filters of a page's first block.
fn ids(f: &J) -> Vec<String> {
    let all = f[0]["items"].as_array().expect("a block").iter();
    all.map(|x| x["id"].as_str().unwrap().to_string()).collect()
}

/// ADR 039: a page carries only the filters for the reader's roles and device, on fields they may read, with the values
/// they see. What is left out is never told; the pack's filters show when nothing is set, and an earlier document put
/// back brings its own.
#[tokio::test]
async fn a_reader_is_given_the_filters_of_their_role_device_and_rights() {
    let Some(mut w) = world().await else { return };
    let south = json!(w.chief().await);
    let north = json!(w.site);
    let served = async |who: &str, on: &str| -> J {
        let path = format!("/v1/screens/learner/live?locale=fr{on}");
        let (st, j) = w.call("GET", &path, who, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let path = format!("/v1/screens/learner?route=route.learners&locale=fr{on}");
        let (st, page) = w.call("GET", &path, who, None).await;
        assert_eq!(st, StatusCode::OK, "{page}");
        assert_eq!(page["filters"], j["filters"], "both answers");
        j["filters"].clone()
    };
    assert_eq!(
        served("manager", "").await,
        json!([]),
        "the pack's own show"
    );

    let first = json!([{ "page": "page.learners", "node": "filters", "items": [
        { "id": "notes", "field": "notes", "look": "text", "op": "contains" },
        { "id": "site", "field": "site_id", "look": "list", "op": "in", "values": { "pick": [south, north] },
          "default": [south], "locked": true, "parent": "notes" },
        { "id": "south", "field": "site_id", "look": "list", "op": "in", "values": { "pick": [south] } },
        { "id": "level", "field": "level", "look": "chips", "op": "in", "roles": ["coordinator"],
          "labels": { "en": "Stage", "fr": "Palier" } },
        { "id": "group", "field": "group_id.name", "look": "text", "op": "contains", "devices": ["mobile"], "parent": "site" },
        { "id": "mode", "field": "mode", "look": "chips", "op": "in", "parent": "notes" },
    ] }]);
    w.publish_as_chief(first.clone()).await;
    let boss = served("manager", "&platform=mobile").await;
    assert_eq!(
        ids(&boss),
        ["notes", "site", "south", "group", "mode"],
        "{boss}"
    );
    let items = &boss[0]["items"];
    assert_eq!(items[1]["values"], json!({ "pick": [south, north] }));
    assert_eq!(items[1]["default"], json!([south]));
    assert_eq!(
        (&items[1]["locked"], &items[1]["parent"]),
        (&json!(true), &json!("notes"))
    );
    assert_eq!(items[3]["entity"], "cohort", "{boss}");
    let coord = served("coord", "&platform=mobile").await;
    let all = [&boss, &coord].map(|f| f[0]["items"].as_array().unwrap());
    for x in all.into_iter().flatten() {
        let told: Vec<&str> = x.as_object().unwrap().keys().map(String::as_str).collect();
        let known = [
            "id", "field", "look", "op", "values", "default", "locked", "parent", "label", "entity",
        ];
        let kept = told.iter().all(|k| known.contains(k));
        assert!(kept, "WHOM A FILTER IS FOR IS TOLD: {x}");
    }
    assert!(ids(&coord).contains(&"level".to_string()), "{coord}");
    assert_ne!(items[3]["label"], "field.cohort.name", "{boss}");
    for on in ["", "&platform=web"] {
        let got = ids(&served("manager", on).await);
        assert_eq!(
            got,
            ["notes", "site", "south", "mode"],
            "a filter of another device {on}"
        );
    }
    let (st, j) = w
        .call(
            "GET",
            "/v1/screens/learner/live?platform=watch",
            "manager",
            None,
        )
        .await;
    assert_eq!(
        (st.as_u16(), &j["code"]),
        (422, &json!("config.unknown_target")),
        "{j}"
    );

    // A tutor reads notes on no record: the filter is not told, nor named as the parent of another.
    let got = served("tutor", "&platform=mobile").await;
    let told = "an internal field for who reads it on no row";
    assert_eq!(ids(&got), ["mode"], "{told}: {got}");
    let parent = &got[0]["items"][0]["parent"];
    assert_eq!(parent, &J::Null, "a parent the reader is not served");

    // A coordinator of the north reads notes on some records, so it is offered, and never sees the south.
    let got = served("coord", "&platform=mobile").await;
    assert_eq!(
        ids(&got),
        ["notes", "site", "level", "group", "mode"],
        "of what a reader may not see: {got}"
    );
    let items = &got[0]["items"];
    let site = &items[1];
    assert_eq!(
        site["values"],
        json!({ "pick": [north] }),
        "of what a reader may not see: {got}"
    );
    assert_eq!(
        (&site["default"], &site["locked"], &site["parent"]),
        (&J::Null, &J::Null, &json!("notes")),
        "A LIST THAT STARTS ON A HIDDEN RECORD"
    );
    assert_eq!(items[2]["label"], "Palier", "{got}");
    assert!(!got.to_string().contains(south.as_str().unwrap()), "{got}");
    assert_eq!(served("other", "").await, json!([]), "another agency");

    w.publish_as_chief(json!([{ "page": "page.learners", "node": "filters", "items": [] }]))
        .await;
    let none = served("manager", "").await;
    assert_eq!(ids(&none), [""; 0], "an agency that wants no filter");
    w.publish_as_chief(json!([])).await;
    assert_eq!(
        served("manager", "").await,
        json!([]),
        "the pack's own again"
    );
    w.publish_as_chief(first).await;
    assert_eq!(
        served("manager", "&platform=mobile").await,
        boss,
        "the earlier filters are back"
    );

    // A pack upgrade took a field away: the filter is skipped and told to the settings' editors.
    let old = "UPDATE ui_overlays SET live = jsonb_set(live, '{filters,0,items,0,field}', '\"shoe_size\"')";
    w._db.exec(old).await;
    let got = served("manager", "").await;
    assert_eq!(
        ids(&got),
        ["site", "south", "mode"],
        "a field that is gone: {got}"
    );
    assert_eq!(got[0]["items"][0]["parent"], J::Null);
    let (st, j) = w.call("GET", "/v1/records/learner", "manager", None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, j) = w.call("GET", "/v1/screen-overlays", "chief", None).await;
    assert_eq!(j["stale"], json!(["filters.0.items.0"]), "{j}");
    assert_eq!(j["draft_stale"], json!([]));
}

/// ADR 039 decision 7: a filter on a count or a lookup is told only to who reads what it is made of: they would learn
/// that it exists, from a control that finds nothing.
#[tokio::test]
async fn a_count_or_a_lookup_is_given_to_who_reads_what_it_is_made_of() {
    let filters = json!([
        { "page": "page.sessions", "node": "filters", "items": [
            { "id": "old", "field": "legacy_id", "look": "text", "op": "eq" },
            { "id": "mode", "field": "delivery_mode", "look": "chips", "op": "in" } ] },
        { "page": "page.reports", "node": "filters", "items": [
            { "id": "scores", "field": "score_count", "look": "range", "op": "range" },
            { "id": "status", "field": "status", "look": "chips", "op": "in" } ] },
    ]);
    let Some(mut w) = world().await else { return };
    w.chief().await;
    w.publish_as_chief(filters.clone()).await;
    for (who, entity, want) in [
        ("manager", "occurrence", &["old", "mode"][..]),
        ("tutor", "occurrence", &["mode"]),
        ("coord", "occurrence", &["mode"]),
        ("manager", "report_section", &["scores", "status"]),
        ("tutor", "report_section", &["scores", "status"]),
        ("parent", "report_section", &["status"]),
    ] {
        let got = ids(&w.given(who, entity).await);
        assert_eq!(got, want, "MADE OF WHAT {who} NEVER READS: {entity}");
    }

    // The scores are now counted by a field the pack marks internal, which a tutor reads on none of them.
    let mut man = manifest::tutoring().clone();
    let sections = man.blueprint("report_section").unwrap();
    let count = sections.read_model.counts.iter();
    let by = count
        .clone()
        .find(|c| c.name == "score_count")
        .unwrap()
        .by
        .clone();
    let scores = man
        .blueprints
        .iter_mut()
        .find(|b| b.entity == "report_score");
    let access = scores.unwrap().access.as_mut().unwrap();
    access.internal.push(by);
    let Some(mut w) = world_of(Box::leak(Box::new(man))).await else {
        return;
    };
    w.chief().await;
    w.accepted_before(filters).await;
    let got = ids(&w.given("tutor", "report_section").await);
    assert_eq!(got, ["status"], "COUNTED BY AN INTERNAL FIELD");

    // A lookup found by a field of the listed record itself: internal there, whoever reads the record it leads to.
    let filters = json!([{ "page": "page.sessions", "node": "filters", "items": [
        { "id": "school", "field": "site_label", "look": "text", "op": "contains" },
        { "id": "mode", "field": "delivery_mode", "look": "chips", "op": "in" } ] }]);
    let open = manifest::tutoring().clone();
    let mut shut = open.clone();
    let sessions = shut
        .blueprints
        .iter_mut()
        .find(|b| b.entity == "occurrence");
    let access = sessions.unwrap().access.as_mut().unwrap();
    access.internal.push("site_id".into());
    let both = ["school", "mode"];
    for (man, want) in [(open, &both[..]), (shut, &both[1..])] {
        let Some(mut w) = world_of(Box::leak(Box::new(man))).await else {
            return;
        };
        w.chief().await;
        w.accepted_before(filters.clone()).await;
        let got = ids(&w.given("tutor", "occurrence").await);
        assert_eq!(got, want, "LOOKED UP BY AN INTERNAL FIELD");
    }
}

/// ADR 039 decision 10: a filter that a pack upgrade broke is left out of the page, or cut to what still holds, and the
/// settings' editors are told where. A record or a field of the agency that is gone reads like one the editor may not
/// see, or the settings would tell which records exist.
#[tokio::test]
async fn a_filter_the_pack_broke_is_left_out_and_its_place_is_told() {
    let mut man = manifest::tutoring().clone();
    let learner = man.blueprints.iter_mut().find(|b| b.entity == "learner");
    let access = learner.unwrap().access.as_mut().unwrap();
    access.sensitive.push("email".into());
    let mut second = man.ui.pages["page.learners"].clone();
    second.id = "page.second".into();
    man.ui.pages.insert(second.id.clone(), second);
    let Some(mut w) = world_of(Box::leak(Box::new(man))).await else {
        return;
    };
    let south = w.chief().await;
    w.define("secret", "text", json!({ "entity": "learner" }))
        .await;
    let site = |id: &str, on: J| {
        let mut x = json!({ "id": id, "field": "site_id", "look": "list", "op": "in" });
        x.as_object_mut()
            .unwrap()
            .extend(on.as_object().unwrap().clone());
        x
    };
    let mode = json!({ "id": "mode", "field": "mode", "look": "chips", "op": "in" });
    let email = json!({ "id": "email", "field": "email", "look": "text", "op": "contains" });
    let items = json!([
        email,
        { "id": "misfit", "field": "level", "look": "chips", "op": "range" },
        { "id": "code", "field": "level", "look": "chips", "op": "in", "values": { "pick": ["gone", "high"] } },
        site("starts", json!({ "op": "eq", "default": south, "locked": true })),
        site("south", json!({ "values": { "pick": [south] } })),
        site("nowhere", json!({ "values": { "pick": [Uuid::new_v4()] } })),
        { "id": "own", "field": "x.gone", "look": "text", "op": "contains" },
        mode,
        { "id": "secret", "field": "x.secret", "look": "text", "op": "contains" },
    ]);
    let block =
        |page: &str, node: &str, items: J| json!({ "page": page, "node": node, "items": items });
    w.accepted_before(json!([
        block("page.learners", "filters", items),
        block("page.gone", "filters", json!([mode])),
        block("page.learners", "gone", json!([mode])),
        block("page.second", "filters", json!([mode])),
    ]))
    .await;

    let got = w.given("chief", "learner").await;
    let all = ["code", "starts", "south", "mode", "secret"];
    assert_eq!(ids(&got), all, "WHAT THE PACK BROKE IS SERVED: {got}");
    let code = &got[0]["items"][0]["values"];
    assert_eq!(code, &json!({ "pick": ["high"] }), "A CODE THAT IS GONE");
    assert_eq!(got[0]["items"][1]["default"], json!(south));
    let pages: Vec<&J> = got.as_array().unwrap().iter().map(|f| &f["page"]).collect();
    assert_eq!(pages, ["page.learners", "page.second"], "{got}");
    let one = "/v1/screens/learner?route=route.learners";
    let (_, j) = w.call("GET", one, "chief", None).await;
    let blocks = j["filters"].as_array().unwrap();
    assert_eq!(blocks.len(), 1, "THE FILTERS OF ANOTHER PAGE: {j}");
    // The one that starts on a site the reader never sees starts empty, and can be cleared.
    let got = w.given("coord", "learner").await;
    assert_eq!(ids(&got), ["code", "starts", "mode", "secret"], "{got}");
    let starts = &got[0]["items"][1];
    let cut = (&starts["default"], &starts["locked"]);
    assert_eq!(cut, (&J::Null, &J::Null), "A HIDDEN START: {got}");

    // From here on a coordinator reads no internal field of a pupil: `x.secret` is there, and not for them.
    w.add_policies(
        w.tenant,
        r#"
@id("probe-no-internal")
forbid (principal in Role::"coordinator", action == Action::"view_internal", resource is Learner);
"#,
    )
    .await;
    let stale = json!([
        "filters.0.items.0",
        "filters.0.items.1",
        "filters.0.items.2",
        "filters.1.page",
        "filters.2.node"
    ]);
    for (who, unseen) in [
        ("chief", &[5, 6, 8][..]),
        ("coord", &[3, 4, 5, 6, 8]),
        ("manager", &[5, 6]),
    ] {
        let (_, j) = w.call("GET", "/v1/screen-overlays", who, None).await;
        assert_eq!(j["stale"], stale, "WHAT THE PACK BROKE, TO {who}: {j}");
        let unseen: Vec<String> = unseen
            .iter()
            .map(|i| format!("filters.0.items.{i}"))
            .collect();
        assert_eq!(
            j["unseen_filters"],
            json!(unseen),
            "GONE OR HIDDEN, TO {who}"
        );
        assert_eq!(j["draft_stale"], json!([]));
        assert_eq!(j["draft_unseen_filters"], json!([]));
    }
    // A draft says the same of itself, as it is saved and as it is read.
    let (_, j) = w.call("GET", "/v1/screen-overlays", "chief", None).await;
    let gone = site("nowhere", json!({ "values": { "pick": [Uuid::new_v4()] } }));
    let draft = json!({ "format": "screen-overlays/1",
        "filters": [block("page.learners", "filters", json!([email, gone]))] });
    let body = json!({ "version": j["version"], "draft": draft });
    let path = "/v1/screen-overlays/draft";
    let (st, saved) = w.call("PUT", path, "chief", Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{saved}");
    let (_, read) = w.call("GET", "/v1/screen-overlays", "chief", None).await;
    for j in [saved, read] {
        let told = (&j["draft_stale"], &j["draft_unseen_filters"]);
        let want = (&json!(["filters.0.items.0"]), &json!(["filters.0.items.1"]));
        assert_eq!(told, want, "THE DRAFT: {j}");
        assert_eq!(j["stale"], stale, "{j}");
    }
}

/// ADR 039 decision 6: a reader who reads some rows as a summary is given only the filters on what a summary shows, since
/// the list refuses the others.
#[tokio::test]
async fn a_summary_reader_is_given_the_filters_of_the_summary() {
    let Some(got) = given_to_a_summary_reader(false).await else {
        return;
    };
    assert_eq!(got, ["kind"], "A FILTER THE SUMMARY REFUSES");
    let got = given_to_a_summary_reader(true).await.unwrap();
    assert_eq!(
        got,
        ["kind", "hours"],
        "A FILTER THE LIST ANSWERS IS NOT GIVEN"
    );
}

/// What a coordinator is given who reads their site's people in full and every other as a summary, where the list
/// refuses a field outside it, or sets those rows aside (`beside`).
async fn given_to_a_summary_reader(beside: bool) -> Option<Vec<String>> {
    let mut man = manifest::tutoring().clone();
    let person = man.blueprints.iter_mut().find(|b| b.entity == "individual");
    person.unwrap().access.as_mut().unwrap().summary_beside = beside;
    let mut people = man.ui.pages["page.learners"].clone();
    (people.id, people.entity) = ("page.people".into(), "individual".into());
    man.ui.pages.insert(people.id.clone(), people);
    let mut w = world_with(Box::leak(Box::new(man)), |db, clock, m| {
        db.kernel_on(clock, m)
    })
    .await?;
    w.chief().await;
    w.publish_as_chief(
        json!([{ "page": "page.people", "node": "filters", "items": [
        { "id": "kind", "field": "kind", "look": "chips", "op": "in" },
        { "id": "hours", "field": "hours_target", "look": "range", "op": "range" },
    ] }]),
    )
    .await;
    let both = ["kind", "hours"];
    assert_eq!(ids(&w.given("coord", "individual").await), both);
    w.add_policies(
        w.tenant,
        r#"
@id("probe-people-summary")
permit (principal in Role::"coordinator", action == Action::"view_summary", resource is Individual)
when { resource.tenant == principal.tenant };
"#,
    )
    .await;
    let got = ids(&w.given("coord", "individual").await);
    assert_eq!(ids(&w.given("manager", "individual").await), both);
    Some(got)
}

/// An agency's rules on its own fields, end to end (ADR 033 decision 17): saved with the settings, told in the form's
/// description with the code each choice is compared by, and held on a write.
#[tokio::test]
async fn an_agencys_rule_on_its_own_field_is_saved_told_and_held() {
    let mut man = manifest::tutoring().clone();
    let person = man.blueprints.iter_mut().find(|b| b.entity == "individual");
    person.unwrap().agency_rules = Some(manifest::form_rules_agency::AgencyRules::Open);
    let man = Box::leak(Box::new(man));
    let start: Start = |db, clock, m| db.kernel_on(clock, m);
    let Some(w) = world_with(man, start).await else {
        return;
    };
    let add = async |entity: &str, body: J| w.create("other", entity, body).await;
    let list = add("option_list", json!({ "code": "size", "label": "Size" })).await;
    let large = json!({ "list_id": list, "code": "large", "label": "Grande" });
    let large = add("option_value", large).await;
    let size = def("size", "choice", json!({ "list_id": list }));
    add("tenant_field", size).await;
    add("tenant_field", def("badge", "text", json!({}))).await;
    let (_, settings) = w.call("GET", "/v1/settings", "other", None).await;
    let ask = "record.x.size == 'large'";
    let rule = json!({ "id": "a", "entity": "individual", "fields": ["x.badge"], "required": ask });
    // The page asks first, with the condition as it draws it, and saves the rule it gets back (decision 21).
    let tree = json!({ "read": "record.x.size", "op": "==", "value": "large" });
    let mut sent = rule.clone();
    sent["required"] = tree.clone();
    let path = "/v1/settings/form-rules/check";
    let check =
        json!({ "rules": [sent], "form": { "entity": "individual", "role": "coordinator" } });
    let (st, mut j) = w.call("POST", path, "other", Some(check)).await;
    assert_eq!(st, StatusCode::OK, "OWN RULE CHECKED {j}");
    let form = j.as_object_mut().unwrap().remove("form").unwrap();
    let tried = &form["fields"]["x.badge"]["required"];
    assert_eq!(tried, ask, "OWN RULE TRIED {form}");
    let drawn = json!([{ "rule": "a", "property": "required", "text": ask, "tree": tree }]);
    let want = json!({ "rules": [rule], "refusals": [], "conditions": drawn, "added": ["a"], "changed": [], "dropped": [] });
    assert_eq!(j, want, "OWN RULE CHECKED");
    let wrong = json!({ "rules": [{ "id": "a", "entity": "individual", "fields": ["x.gone"], "required": ask }] });
    let (_, j) = w.call("POST", path, "other", Some(wrong)).await;
    let told =
        json!({ "code": "config.form_rule_unknown", "params": { "rule": "a", "field": "x.gone" } });
    assert_eq!(j["refusals"], json!([told]), "OWN RULE REFUSED {j}");
    let (st, _) = w
        .call("POST", path, "other", Some(json!({ "set": [] })))
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "OWN RULE BODY");
    let more = json!({ "entity": "individual", "role": "coordinator", "more": 1 });
    let (st, _) = w
        .call("POST", path, "other", Some(json!({ "form": more })))
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "OWN RULE BODY FORM");
    // A second rule in force, which the draft below drops.
    let never = "record.x.badge == 'never'";
    let other =
        json!({ "id": "b", "entity": "individual", "fields": ["x.size"], "required": never });
    let change = json!({ "version": settings["version"], "reason": "asked by the agency", "values": { "forms.agency_rules": [rule, other] } });
    let (st, j) = w.call("PATCH", "/v1/settings", "other", Some(change)).await;
    assert_eq!(st, StatusCode::OK, "OWN RULE SAVED {j}");

    let (_, meta) = w.call("GET", "/v1/meta/individual", "other", None).await;
    let of = |name: &str| {
        let all = meta["own_fields"].as_array().unwrap();
        all.iter().find(|f| f["name"] == name).unwrap().clone()
    };
    assert_eq!(of("x.badge")["form"]["required"], ask, "OWN RULE TOLD");
    assert_eq!(of("x.size")["options"][0]["code"], "large", "OWN CODE TOLD");

    let mut new = w.person("learner", "nobody", json!({ "size": large }));
    new["site_id"] = json!(w.other_site);
    let path = "/v1/records/individual";
    let r = w.call("POST", path, "other", Some(new.clone())).await;
    assert_eq!(refused(&r), (422, "form.field_required"), "{}", r.1);
    assert_eq!(r.1["params"]["field"], "x.badge", "{}", r.1);
    new["x"]["badge"] = json!("First");
    let r = w.call("POST", path, "other", Some(new)).await;
    assert!(r.0.is_success(), "OWN RULE HELD {}", r.1);

    // Without rules, the check answers the draft against the rules in force: `a` changed, `b` dropped.
    let (_, settings) = w.call("GET", "/v1/settings", "other", None).await;
    let mut asks = rule.clone();
    asks["required"] = json!("true");
    let draft =
        json!({ "base_version": settings["version"], "changes": { "forms.agency_rules": [asks] } });
    let (st, j) = w
        .call("PUT", "/v1/settings/draft", "other", Some(draft))
        .await;
    assert_eq!(st, StatusCode::OK, "OWN RULE DRAFT SAVED {j}");
    let path = "/v1/settings/form-rules/check";
    let (st, j) = w.call("POST", path, "other", Some(json!({}))).await;
    assert_eq!(st, StatusCode::OK, "OWN RULE DRAFT ASKED {j}");
    assert_eq!(j["rules"], json!([asks]), "OWN RULE DRAFT CHECKED {j}");
    let told = |k: &str| j[k].clone();
    let got = (told("added"), told("changed"), told("dropped"));
    let want = (json!([]), json!(["a"]), json!(["b"]));
    assert_eq!(got, want, "OWN RULE DRAFT DIFFERS {j}");
}
