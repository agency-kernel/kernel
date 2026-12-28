//! Lists of references (G79: a field holding several reference items of one kind) over HTTP on a real database, on
//! the people directory's `subject_ids` (`ref: ref_item`, `ref_where: { kind: subject }`, `rules: { multiple: true }`).
//! A list of subjects is created, read back and changed; an item of another kind, an id nobody holds and another
//! agency's item are refused alike (`field.ref_not_found`, 404 like a single reference), and a repeated id is refused; the list filter "contains any of" finds the people naming one of the items and matches
//! nothing for an id the reader cannot see. List rows name the items (G-PCA-6), each under the reader's own view.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const FIELD: &str = "subject_ids";

/// The tutoring pack: `individual.subject_ids` is a list of reference items of kind `subject` (and `level_ids` of
/// kind `level`), writable on create and update, filterable.
fn manifest() -> &'static manifest::Manifest {
    manifest::tutoring()
}

/// A list whose target has a narrower view than reference items: the tutoring pack plus `peer_ids` on `individual`,
/// a list of other people (`ref: individual`). A coordinator sees only the people of their own sites, so a person of
/// another site is an id they cannot see, inside their own agency (test only: the column is added by the test).
const PEERS: &str = "peer_ids";
fn with_peers() -> &'static manifest::Manifest {
    let path = "packs/tutoring/blueprints/individual.yaml";
    let field = "  - { name: volunteer_roles,";
    let added = "  - { name: peer_ids, type: json, nullable: true, label: field.individual.subject_ids, ref: individual, rules: { multiple: true } }\n  - { name: volunteer_roles,";
    let mut files: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    let f = files.iter_mut().find(|(p, _)| p == path).expect(path);
    assert!(f.1.contains(field));
    f.1 = f.1.replacen(field, added, 1);
    // writable on create and update, and filterable (each list names `subject_ids, level_ids, entered_on`)
    assert!(f.1.contains("level_ids, entered_on"));
    f.1 =
        f.1.replace("level_ids, entered_on", "level_ids, peer_ids, entered_on");
    // and named on list reads (G-PCA-6)
    let labels = "    - { name: level_labels,";
    assert!(f.1.contains(labels));
    f.1 = f.1.replacen(
        labels,
        "    - { name: peer_labels, of: peer_ids, label: field.individual.subject_labels }\n    - { name: level_labels,",
        1,
    );
    f.1 = manifest::erase::decided(&f.1);
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: files
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .expect("pack with a list of people");
    Box::leak(Box::new(m))
}

/// The tutoring pack with at most two subjects and one mode on a person (`max_count`).
fn with_counts() -> &'static manifest::Manifest {
    let mut files: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    let path = "packs/tutoring/blueprints/individual.yaml";
    let f = files.iter_mut().find(|(p, _)| p == path).expect(path);
    for (name, max) in [("subject_ids", 2), ("modes", 1)] {
        let at = f.1.find(&format!("  - {{ name: {name},")).expect(name);
        let rules = at + f.1[at..].find("multiple: true").unwrap();
        f.1.insert_str(rules, &format!("max_count: {max}, "));
    }
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: files
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .expect("pack with counted lists");
    Box::leak(Box::new(m))
}

struct W {
    s: Shared,
    site: Uuid,
    site_b: Uuid,
    manager: String,
    other_manager: String,
    /// A coordinator of `site` only: sees the people of `site`, not those of `site_b`.
    coordinator: String,
    /// A tenant-wide coordinator (the pack's admin role) as a kernel caller, to publish the tenant's policies.
    as_admin: RequestCtx,
    db: TestDb,
}

async fn world() -> Option<W> {
    world_on(manifest()).await
}

async fn world_on(man: &'static manifest::Manifest) -> Option<W> {
    let db = TestDb::new().await?;
    if man
        .blueprint("individual")
        .is_some_and(|b| b.fields.iter().any(|f| f.name == PEERS))
    {
        db.exec(&format!("ALTER TABLE individuals ADD COLUMN {PEERS} jsonb"))
            .await;
    }
    let (tenant, other) = (TenantId(Uuid::new_v4()), TenantId(Uuid::new_v4()));
    let (site, other_site) = (Uuid::new_v4(), Uuid::new_v4());
    let (m, om, co) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let (net, site_b) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    db.add_org(
        tenant,
        &[(net, None), (site, Some(net)), (site_b, Some(net))],
    )
    .await;
    db.bootstrap_member(tenant, ActorId(m), net, "manager", &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(co), site, "coordinator", &[site])
        .await;
    let admin = Uuid::new_v4();
    db.bootstrap_member(tenant, ActorId(admin), net, "coordinator", &[net])
        .await;
    db.add_tenant(other, true).await;
    db.add_org(other, &[(other_site, None)]).await;
    db.bootstrap_member(other, ActorId(om), other_site, "manager", &[])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let kernel = Arc::new(
        server::edge::widest_rates(man)
            .into_iter()
            .fold(db.kernel_on(clock.clone(), man), |k, (key, v)| {
                k.with_platform_setting(key, v).unwrap()
            }),
    );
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
    let manager = s.auth.issue(tenant, ActorId(m), 3600).unwrap();
    let other_manager = s.auth.issue(other, ActorId(om), 3600).unwrap();
    let coordinator = s.auth.issue(tenant, ActorId(co), 3600).unwrap();
    Some(W {
        s,
        site,
        site_b,
        manager,
        other_manager,
        coordinator,
        as_admin: RequestCtx::user(tenant, ActorId(admin)),
        db,
    })
}

impl W {
    async fn call(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (StatusCode, J) {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"));
        if body.is_some() {
            req = req.header("content-type", "application/json");
        }
        let req = req
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        let res = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }
    /// A reference item of `kind`, made by `tok`'s manager; its id.
    async fn item(&self, tok: &str, kind: &str, code: &str) -> String {
        let (st, j) = self
            .call(
                "POST",
                "/v1/records/ref_item",
                tok,
                Some(json!({ "kind": kind, "code": code, "label": format!("Item {code}") })),
            )
            .await;
        assert_eq!(st, StatusCode::CREATED, "{kind} {code}: {j}");
        j["id"].as_str().unwrap().to_string()
    }
    async fn person(&self, last: &str, subjects: J) -> (StatusCode, J) {
        self.call(
            "POST",
            "/v1/records/individual",
            &self.manager,
            Some(
                json!({ "site_id": self.site, "first_name": "Tia", "last_name": last,
                         "kind": "tutor", FIELD: subjects }),
            ),
        )
        .await
    }
    /// Column `col` of `last`'s row in the people list `tok` reads (read-model columns are on list rows only).
    async fn listed(&self, tok: &str, last: &str, col: &str) -> J {
        let (_, j) = self.call("GET", "/v1/records/individual", tok, None).await;
        let rows = j["items"].as_array().unwrap().iter();
        rows.filter(|r| r["last_name"] == last)
            .map(|r| r[col].clone())
            .next()
            .unwrap()
    }
    /// Last names of the people the manager lists with `filter`.
    async fn names(&self, filter: J) -> Vec<String> {
        self.names_as(&self.manager, filter).await
    }
    /// Last names of the people `tok` lists with `filter`.
    async fn names_as(&self, tok: &str, filter: J) -> Vec<String> {
        let q = urlencode(&filter.to_string());
        let (st, j) = self
            .call(
                "GET",
                &format!("/v1/records/individual?filter={q}&sort=last_name"),
                tok,
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{filter}: {j}");
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["last_name"].as_str().unwrap().to_string())
            .collect()
    }
}

/// G-PCA-6, a reader whose view of the target is Never (REV-1): the tenant forbids coordinators to view reference
/// items. The coordinator still lists the person, and reads each id of the list with a null name; the manager reads
/// the name.
#[tokio::test]
async fn a_reader_who_sees_no_item_reads_ids_without_names() {
    let Some(w) = world().await else { return };
    let maths = w.item(&w.manager, "subject", "maths").await;
    let (st, j) = w.person("Ess", json!([maths])).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let base = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packs/tutoring/access/policies.cedar"),
    )
    .unwrap();
    let closed = format!(
        "{base}\n@id(\"test-no-ref-items\")\nforbid (principal in Role::\"coordinator\", action == Action::\"view\", resource is RefItem);\n"
    );
    w.s.kernel
        .publish_policies(&w.as_admin, &closed)
        .await
        .expect("the admin publishes");
    let named = |label: J| json!([{ "id": maths, "label": label }]);
    assert_eq!(
        w.listed(&w.coordinator, "Ess", "subject_labels").await,
        named(J::Null),
        "an item named to a reader who sees no item"
    );
    assert_eq!(
        w.listed(&w.manager, "Ess", "subject_labels").await,
        named(json!("Item maths"))
    );
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// G79 write side: three subjects are saved and read back in order, then changed; an item of another kind is refused
/// at the field, exactly as an id nobody holds and another agency's subject are; a repeated id is refused; nothing
/// refused was written.
#[tokio::test]
async fn a_list_of_subjects_takes_subjects_only() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let (maths, french, history) = (
        w.item(&m, "subject", "maths").await,
        w.item(&m, "subject", "french").await,
        w.item(&m, "subject", "history").await,
    );
    let level = w.item(&m, "level", "middle").await;
    let theirs = w.item(&w.other_manager, "subject", "maths").await;

    let (st, j) = w.person("Three", json!([maths, french, history])).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let id = j["id"].as_str().unwrap().to_string();
    let (st, j) = w
        .call("GET", &format!("/v1/records/individual/{id}"), &m, None)
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        j[FIELD],
        json!([maths, french, history]),
        "read back in order"
    );
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/individual/{id}"),
            &m,
            Some(json!({ FIELD: [history, maths], "version": j["version"] })),
        )
        .await;
    assert_eq!(
        (st, &j[FIELD]),
        (StatusCode::OK, &json!([history, maths])),
        "{j}"
    );
    // G-PCA-6: list rows name the items, in the list's order.
    let named =
        json!([{ "id": history, "label": "Item history" }, { "id": maths, "label": "Item maths" }]);
    assert_eq!(w.listed(&m, "Three", "subject_labels").await, named);

    // An unknown id, another kind, another agency's subject: one answer, at the field.
    let unknown = w.person("Unknown", json!([maths, Uuid::new_v4()])).await;
    assert_eq!(
        (
            unknown.0,
            unknown.1["code"].as_str(),
            unknown.1["params"]["field"].as_str()
        ),
        (
            StatusCode::NOT_FOUND,
            Some("field.ref_not_found"),
            Some(FIELD)
        ),
        "an id nobody holds is refused at the list field: {}",
        unknown.1
    );
    let wrong_kind = w.person("Wrongkind", json!([maths, level])).await;
    assert_eq!(
        wrong_kind, unknown,
        "an item of another kind answers like an id nobody holds"
    );
    let foreign = w.person("Foreign", json!([theirs])).await;
    assert_eq!(
        foreign, unknown,
        "another agency's subject answers like an id nobody holds"
    );
    // The same check on an update.
    let (_, cur) = w
        .call("GET", &format!("/v1/records/individual/{id}"), &m, None)
        .await;
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/individual/{id}"),
            &m,
            Some(json!({ FIELD: [level], "version": cur["version"] })),
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::NOT_FOUND, Some("field.ref_not_found")),
        "an update to an item of another kind: {j}"
    );

    let (st, j) = w.person("Twice", json!([maths, maths])).await;
    assert_eq!(
        (st, j["code"].as_str(), j["params"]["field"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("field.repeated_option"),
            Some(FIELD)
        ),
        "a repeated id is refused as repeated: {j}"
    );
    // The levels list takes levels and refuses a subject.
    let lv = |ids: J| {
        let site = w.site;
        let m = m.clone();
        let w = &w;
        async move {
            w.call(
                "POST",
                "/v1/records/individual",
                &m,
                Some(json!({ "site_id": site, "first_name": "Lev", "last_name": "Levels", "kind": "tutor", "level_ids": ids })),
            )
            .await
        }
    };
    let (st, j) = lv(json!([level])).await;
    assert_eq!(st, StatusCode::CREATED, "a level in the levels list: {j}");
    let (st, j) = lv(json!([maths])).await;
    assert_eq!(
        (st, j["code"].as_str(), j["params"]["field"].as_str()),
        (
            StatusCode::NOT_FOUND,
            Some("field.ref_not_found"),
            Some("level_ids")
        ),
        "a subject in the levels list: {j}"
    );
    // Nothing refused was written; an empty list and no list are fine.
    assert_eq!(w.person("Empty", json!([])).await.0, StatusCode::CREATED);
    assert_eq!(w.person("Null", J::Null).await.0, StatusCode::CREATED);
    let all = w
        .names(json!({ "field": "kind", "op": "eq", "value": "tutor" }))
        .await;
    assert_eq!(
        all,
        ["Empty", "Levels", "Null", "Three"],
        "nothing refused was written"
    );
}

/// A list holds at most what its field says (`max_count`), references and options alike, when a record is made and when
/// it is changed; as many as that is taken.
#[tokio::test]
async fn a_list_holds_no_more_than_its_field_says() {
    let Some(w) = world_on(with_counts()).await else {
        return;
    };
    let m = w.manager.clone();
    let mut subjects = vec![];
    for code in ["ma", "ph", "ch"] {
        subjects.push(w.item(&m, "subject", code).await);
    }
    let code = |j: &J| (j["code"].clone(), j["params"].clone());
    let many = |field: &str, max: i64| {
        (
            json!("field.too_many"),
            json!({ "field": field, "max": max }),
        )
    };
    let (st, j) = w.person("Two", json!(subjects[..2])).await;
    assert_eq!(st, StatusCode::CREATED, "as many as it may hold: {j}");
    let path = format!("/v1/records/individual/{}", j_id(&j));
    let (st, j) = w.person("Three", json!(subjects)).await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "TOO MANY REFERENCES: {j}"
    );
    assert_eq!(code(&j), many(FIELD, 2));
    let change = async |body: J| {
        let (_, cur) = w.call("GET", &path, &m, None).await;
        let mut b = body;
        b["version"] = cur["version"].clone();
        w.call("PATCH", &path, &m, Some(b)).await
    };
    let (st, j) = change(json!({ FIELD: subjects })).await;
    assert_eq!(
        (st, code(&j)),
        (StatusCode::UNPROCESSABLE_ENTITY, many(FIELD, 2)),
        "{j}"
    );
    let (st, j) = change(json!({ "modes": ["remote", "in_person"] })).await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "TOO MANY OPTIONS: {j}"
    );
    assert_eq!(code(&j), many("modes", 1));
    let (st, j) = change(json!({ "modes": ["remote"] })).await;
    assert_eq!(st, StatusCode::OK, "{j}");
}

/// G79 filter side: the meta serves "contains any of" for the list (and its target), the filter finds the people
/// naming any of the ids, and an id the reader cannot see (another agency's) matches nothing.
#[tokio::test]
async fn contains_any_finds_the_people_naming_one_of_the_items() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let (maths, french, history) = (
        w.item(&m, "subject", "maths").await,
        w.item(&m, "subject", "french").await,
        w.item(&m, "subject", "history").await,
    );
    let theirs = w.item(&w.other_manager, "subject", "maths").await;
    for (last, subjects) in [
        ("Ana", json!([maths])),
        ("Ben", json!([french, history])),
        ("Cy", json!([history])),
        ("Dee", J::Null),
    ] {
        assert_eq!(w.person(last, subjects).await.0, StatusCode::CREATED);
    }
    let (st, meta) = w.call("GET", "/v1/meta/individual", &m, None).await;
    assert_eq!(st, StatusCode::OK);
    let fm = meta["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == FIELD)
        .cloned()
        .unwrap();
    assert_eq!(fm["ref"], json!("ref_item"), "the list names its target");
    assert_eq!(
        meta["list"]["operators"][FIELD],
        json!(["contains_any", "is_empty", "is_not_empty"])
    );

    let any = |ids: J| json!({ "field": FIELD, "op": "contains_any", "values": ids });
    assert_eq!(
        w.names(any(json!([maths, history]))).await,
        ["Ana", "Ben", "Cy"]
    );
    assert_eq!(w.names(any(json!([french]))).await, ["Ben"]);
    assert_eq!(
        w.names(any(json!([Uuid::new_v4()]))).await,
        Vec::<String>::new()
    );
    assert_eq!(
        w.names(any(json!([theirs]))).await,
        Vec::<String>::new(),
        "another agency's item matches nothing"
    );
    let (st, j) = w
        .call(
            "GET",
            &format!(
                "/v1/records/individual?filter={}",
                urlencode(&any(json!(["maths"])).to_string())
            ),
            &m,
            None,
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("filter.bad_value")),
        "the list filter takes ids: {j}"
    );
}

/// G79 access (review of round 1): a list whose target the writer or reader sees only in part. A coordinator of site
/// A sees the people of site A, not those of site B, in the same agency. Writing a site-B person into a list answers
/// exactly like an id nobody holds; a row naming a site-B person (written by the manager, who sees both) is not found
/// by the coordinator's "contains any of" on that id, again like an id nobody holds; and a view shared with the
/// coordinator never hands them that id.
#[tokio::test]
async fn an_item_the_writer_or_reader_cannot_see_answers_like_an_unknown_one() {
    let Some(w) = world_on(with_peers()).await else {
        return;
    };
    let (m, c) = (w.manager.clone(), w.coordinator.clone());
    let at = |site: Uuid, last: &str, peers: J| {
        let m = m.clone();
        let w = &w;
        let last = last.to_string();
        async move {
            let (st, j) = w
                .call(
                    "POST",
                    "/v1/records/individual",
                    &m,
                    Some(
                        json!({ "site_id": site, "first_name": "Pia", "last_name": last,
                                 "kind": "tutor", PEERS: peers }),
                    ),
                )
                .await;
            assert_eq!(st, StatusCode::CREATED, "{last}: {j}");
            j
        }
    };
    let ana = at(w.site, "Ana", J::Null).await;
    let bo = at(w.site_b, "Bo", J::Null).await;
    let (ana_id, bo_id) = (ana["id"].as_str().unwrap(), bo["id"].as_str().unwrap());
    let (st, _) = w
        .call("GET", &format!("/v1/records/individual/{bo_id}"), &c, None)
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "the coordinator cannot see Bo");

    // Write side: the coordinator changes Cy (site A). Ana is taken; Bo answers like an id nobody holds.
    let cy = at(w.site, "Cy", J::Null).await;
    let cy_id = cy["id"].as_str().unwrap();
    let patch = |peers: J| {
        let c = c.clone();
        let w = &w;
        async move {
            let (_, cur) = w
                .call("GET", &format!("/v1/records/individual/{cy_id}"), &c, None)
                .await;
            w.call(
                "PATCH",
                &format!("/v1/records/individual/{cy_id}"),
                &c,
                Some(json!({ PEERS: peers, "version": cur["version"] })),
            )
            .await
        }
    };
    let (st, j) = patch(json!([ana_id])).await;
    assert_eq!(
        (st, &j[PEERS]),
        (StatusCode::OK, &json!([ana_id])),
        "a person the coordinator sees is taken: {j}"
    );
    let unknown = patch(json!([ana_id, Uuid::new_v4()])).await;
    assert_eq!(
        (
            unknown.0,
            unknown.1["code"].as_str(),
            unknown.1["params"]["field"].as_str()
        ),
        (
            StatusCode::NOT_FOUND,
            Some("field.ref_not_found"),
            Some(PEERS)
        ),
        "{}",
        unknown.1
    );
    let unseen = patch(json!([ana_id, bo_id])).await;
    assert_eq!(
        unseen, unknown,
        "a person the writer cannot see answers like an id nobody holds"
    );
    let (_, now) = w
        .call("GET", &format!("/v1/records/individual/{cy_id}"), &m, None)
        .await;
    assert_eq!(now[PEERS], json!([ana_id]), "nothing refused was written");

    // Filter side: the manager writes Dee (site A) naming Bo. The manager finds Dee by Bo; the coordinator, who sees
    // Dee but not Bo, finds nobody, as for an id nobody holds, and still finds Cy by Ana.
    at(w.site, "Dee", json!([bo_id])).await;
    // Read side (G-PCA-6): each name under the reader's own view. The coordinator reads Bo's id with a null name.
    let peer = |id: &str, label: J| json!([{ "id": id, "label": label }]);
    assert_eq!(
        w.listed(&m, "Dee", "peer_labels").await,
        peer(bo_id, json!("Pia Bo"))
    );
    // The export writes the names alone, and only those the reader sees (G-PCW-38).
    let export = async |tok: &str| {
        let req = Request::builder()
            .uri("/v1/records/individual/export.csv?fields=last_name,peer_labels&sort=last_name")
            .header("authorization", format!("Bearer {tok}"))
            .body(Body::empty())
            .unwrap();
        let res = app(w.s.clone()).oneshot(req).await.unwrap();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        String::from_utf8_lossy(&bytes).to_string()
    };
    let csv = export(&m).await;
    assert!(
        csv.contains(r#""Dee","Pia Bo""#),
        "the names of a list: {csv}"
    );
    let csv = export(&c).await;
    assert!(
        csv.contains(r#""Dee","""#) && csv.contains(r#""Cy","Pia Ana""#),
        "a hidden peer is an empty cell: {csv}"
    );
    let hidden = w.listed(&c, "Dee", "peer_labels").await;
    assert_eq!(hidden, peer(bo_id, J::Null), "hidden peer named");
    assert_eq!(
        w.listed(&c, "Cy", "peer_labels").await,
        peer(ana_id, json!("Pia Ana"))
    );
    assert_eq!(
        w.listed(&m, "Ana", "peer_labels").await,
        J::Null,
        "no list, no names"
    );
    let any = |ids: J| json!({ "field": PEERS, "op": "contains_any", "values": ids });
    assert_eq!(w.names(any(json!([bo_id]))).await, ["Dee"]);
    assert_eq!(w.names_as(&c, any(json!([ana_id]))).await, ["Cy"]);
    assert_eq!(
        w.names_as(&c, any(json!([Uuid::new_v4()]))).await,
        Vec::<String>::new()
    );
    assert_eq!(
        w.names_as(&c, any(json!([bo_id]))).await,
        Vec::<String>::new(),
        "an item the reader cannot see matches nothing, like an id nobody holds"
    );

    // A view shared with the coordinator: the manager's filter names Bo and Ana; the coordinator gets Ana and a
    // reason, and Bo's id appears nowhere in the response.
    let (st, v) = w
        .call(
            "POST",
            "/v1/views/individual",
            &m,
            Some(json!({ "name": "Peers", "definition": {"filter":
                {"field": PEERS, "op": "contains_any", "values": [bo_id, ana_id]}}})),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    w.db.exec(&format!(
        "UPDATE saved_views SET role = 'coordinator' WHERE id = '{}'",
        v["id"].as_str().unwrap()
    ))
    .await;
    let (st, cv) = w.call("GET", "/v1/views/individual", &c, None).await;
    assert_eq!(st, StatusCode::OK, "{cv}");
    assert!(
        !cv.to_string().contains(bo_id),
        "a shared view gave its reader the id of a person they cannot see: {cv}"
    );
    let view = &cv["items"][0];
    assert_eq!(
        view["definition"]["filter"],
        json!({"field": PEERS, "op": "contains_any", "values": [ana_id]})
    );
    assert_eq!(view["degraded"][0]["code"], json!("view.value_hidden"));
}

/// G88: a person's school level is one reference item of kind level (`ref_where` on a single reference): a level is
/// taken, a subject or another agency's level answers like an id nobody holds, on create and update. Profile flags
/// and the kind of support are closed lists; all four read back and filter.
#[tokio::test]
async fn a_school_level_takes_one_level_of_the_writer_s_agency() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let level = w.item(&m, "level", "grade_6").await;
    let maths = w.item(&m, "subject", "maths").await;
    let theirs = w.item(&w.other_manager, "level", "grade_6").await;
    let create = |extra: J| {
        let site = w.site;
        let m = m.clone();
        let w = &w;
        async move {
            let mut body = json!({ "site_id": site, "first_name": "Sol", "last_name": "School", "kind": "learner" });
            body.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            w.call("POST", "/v1/records/individual", &m, Some(body))
                .await
        }
    };
    let (st, j) = create(
        json!({ "level_id": level, "profile_flags": ["minor"], "support_kind": "collective" }),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "a level, flags and a kind of support: {j}"
    );
    assert_eq!(
        (&j["level_id"], &j["profile_flags"], &j["support_kind"]),
        (&json!(level), &json!(["minor"]), &json!("collective")),
        "{j}"
    );
    for (what, id) in [
        ("a subject as a level", &maths),
        ("another agency's level", &theirs),
    ] {
        let (st, j) = create(json!({ "level_id": id })).await;
        assert_eq!(
            (st, j["code"].as_str(), j["params"]["field"].as_str()),
            (
                StatusCode::NOT_FOUND,
                Some("field.ref_not_found"),
                Some("level_id")
            ),
            "{what}: {j}"
        );
    }
    // Update: the same check.
    let id = j_id(&create(json!({})).await.1);
    let (_, cur) = w
        .call("GET", &format!("/v1/records/individual/{id}"), &m, None)
        .await;
    let (st, j) = w
        .call(
            "PATCH",
            &format!("/v1/records/individual/{id}"),
            &m,
            Some(json!({ "level_id": maths, "version": cur["version"] })),
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::NOT_FOUND, Some("field.ref_not_found")),
        "an update to a subject as a level: {j}"
    );
    for (bad, field) in [
        (json!({ "profile_flags": ["adult"] }), "profile_flags"),
        (json!({ "support_kind": "solo" }), "support_kind"),
    ] {
        let (st, j) = create(bad.clone()).await;
        assert_eq!(
            (st, j["params"]["field"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(field)),
            "a value outside the closed list {bad}: {j}"
        );
    }
    // Filterable: the people at that level.
    assert_eq!(
        w.names(json!({ "field": "level_id", "op": "eq", "value": level }))
            .await,
        ["School"],
        "filtered by level"
    );
}

fn j_id(j: &J) -> String {
    j["id"].as_str().unwrap().to_string()
}

/// G-PCW-26: a person's school level and programme read as names on the people list, sorted by name, each under the
/// reader's own view: a reader who may not see reference items reads the level's id with a null name.
#[tokio::test]
async fn a_person_s_level_and_programme_read_as_names() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let (b6, a5) = (
        w.item(&m, "level", "b_grade_6").await,
        w.item(&m, "level", "a_grade_5").await,
    );
    let (st, prog) = w
        .call(
            "POST",
            "/v1/records/programme",
            &m,
            Some(json!({ "label": "Saturday club" })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{prog}");
    for (last, level) in [("Ann", &b6), ("Bob", &a5)] {
        let body = json!({ "site_id": w.site, "first_name": "Sol", "last_name": last, "kind": "learner",
                           "level_id": level, "programme_id": prog["id"] });
        let (st, j) = w
            .call("POST", "/v1/records/individual", &m, Some(body))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
    }
    assert_eq!(
        (
            w.listed(&m, "Ann", "level_label").await,
            w.listed(&m, "Ann", "programme_label").await
        ),
        (json!("Item b_grade_6"), json!("Saturday club")),
        "PERSON LABELS: the level and programme are not named"
    );
    let (st, j) = w
        .call("GET", "/v1/records/individual?sort=level_label", &m, None)
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let order: Vec<&str> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["last_name"].as_str())
        .filter(|n| ["Ann", "Bob"].contains(n))
        .collect();
    assert_eq!(
        order,
        ["Bob", "Ann"],
        "PERSON LABELS: not sorted by the level's name"
    );
    let base = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packs/tutoring/access/policies.cedar"),
    )
    .unwrap();
    let closed = format!(
        "{base}\n@id(\"test-no-ref-items\")\nforbid (principal in Role::\"coordinator\", action == Action::\"view\", resource is RefItem);\n"
    );
    w.s.kernel
        .publish_policies(&w.as_admin, &closed)
        .await
        .expect("the admin publishes");
    assert_eq!(
        w.listed(&w.coordinator, "Ann", "level_label").await,
        J::Null,
        "PERSON LABELS: a level named to a reader who sees no reference item"
    );
}
