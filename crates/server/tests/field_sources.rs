//! Dependent choices (ADR 035: `source.live`, `source.depends`) over HTTP on a real database. The tutoring pack takes
//! no source yet, so the test adds choices to `individual`: an activity of the chosen activity type (one, and a list), a
//! label by the person's kind and the caller's role, one by the role alone, one by the record's department, and another
//! person of that department.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, Record, RecordId, Records, RequestCtx, TenantId, Uuid, Value};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// The added fields: name, column type, declaration.
const FIELDS: [(&str, &str, &str); 19] = [
    (
        "act_type_id",
        "uuid",
        "type: uuid, ref: ref_item, ref_where: { kind: activity_type }",
    ),
    (
        "act_id",
        "uuid",
        "type: uuid, ref: ref_item, ref_where: { kind: activity }, source: { live: [active], depends: [{ on: act_type_id, match: link_id }] }",
    ),
    (
        "act_ids",
        "jsonb",
        "type: json, ref: ref_item, rules: { multiple: true }, source: { live: [active], depends: [{ on: act_type_id, match: link_id }] }",
    ),
    (
        "tag_id",
        "uuid",
        "type: uuid, ref: ref_item, source: { depends: [{ on: kind, match: cycle, map: { tutor: [pro], learner: [kid] } }, { on: $roles, match: modes, or_empty: true, map: { manager: [remote], coordinator: [in_person] } }] }",
    ),
    // Only the manager's role has a line in the map.
    (
        "badge_id",
        "uuid",
        "type: uuid, ref: ref_item, source: { depends: [{ on: $roles, match: modes, or_empty: true, map: { manager: [remote] } }] }",
    ),
    (
        "kit_id",
        "uuid",
        "type: uuid, ref: ref_item, source: { depends: [{ on: department, match: cycle, or_empty: true }] }",
    ),
    (
        "pair_id",
        "uuid",
        "type: uuid, ref: ref_item, source: { depends: [{ on: department, match: cycle, or_empty: true }, { on: act_type_id, match: link_id }] }",
    ),
    (
        "peer_id",
        "uuid",
        "type: uuid, ref: individual, source: { depends: [{ on: department, match: department, when_empty: any }], search: { min_length: 2, sort: last_name }, auto_select: true }",
    ),
    (
        "crew_id",
        "uuid",
        "type: uuid, ref: partner, source: { other: crew_other, fill: [{ pick: $label, to: crew_name }, { pick: city, to: crew_town }, { join: [address_line1, address_line2], with: ', ', to: crew_street }, { pick: kind, map: { sport_club: sport }, else: other, to: crew_kind }, { split: description, on: ' ', to: [crew_first, crew_last] }] }",
    ),
    ("crew_first", "text", "type: text, rules: { max_len: 10 }"),
    ("crew_other", "text", "type: text"),
    ("crew_last", "text", "type: text, rules: { max_len: 10 }"),
    // Both a person's own to choose: one brings the server's copy, the other fills a field that is staff's.
    (
        "own_id",
        "uuid",
        "type: uuid, ref: ref_item, source: { fill: [{ pick: code, to: own_code }] }",
    ),
    (
        "pen_id",
        "uuid",
        "type: uuid, ref: ref_item, source: { fill: [{ pick: code, to: pen_code }] }",
    ),
    ("pen_code", "text", "type: text"),
    // Two more of a person's own, whose copy a record rule and a form rule read next to a hidden field.
    (
        "nib_id",
        "uuid",
        "type: uuid, ref: ref_item, source: { fill: [{ pick: code, to: nib_code }] }",
    ),
    (
        "ink_id",
        "uuid",
        "type: uuid, ref: ref_item, source: { fill: [{ pick: code, to: ink_code }] }",
    ),
    (
        "pal_id",
        "uuid",
        "type: uuid, ref: individual, source: { fill: [{ pick: first_name, to: pal_name }] }",
    ),
    // The parent a create copies from (`create.copy`): fixed at creation.
    ("boss_id", "uuid", "type: uuid, ref: individual"),
];
/// The copies `crew_id`, then `own_id`, `pal_id`, `nib_id` and `ink_id`, brings that no caller writes.
const LOCKED: [&str; 8] = [
    "crew_name",
    "crew_town",
    "crew_street",
    "crew_kind",
    "own_code",
    "pal_name",
    "nib_code",
    "ink_code",
];

fn manifest() -> &'static manifest::Manifest {
    let path = "packs/tutoring/blueprints/individual.yaml";
    let mut files: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    let f = files.iter_mut().find(|(p, _)| p == path).expect(path);
    f.1 = manifest::form_rules::without_rules(&f.1);
    let (before, writes) = ("  - { name: volunteer_roles,", "level_ids, entered_on");
    assert!(f.1.contains(before) && f.1.contains(writes));
    let added: String = FIELDS
        .iter()
        .map(|(n, _, d)| {
            format!("  - {{ name: {n}, nullable: true, label: field.individual.level_id, {d} }}\n")
        })
        .chain(LOCKED.map(|n| {
            format!("  - {{ name: {n}, type: text, nullable: true, label: field.individual.level_id }}\n")
        }))
        .collect();
    let names = FIELDS.map(|(n, _, _)| n).join(", ");
    f.1 = f.1.replacen(before, &format!("{added}{before}"), 1);
    f.1 =
        f.1.replace(writes, &format!("level_ids, {names}, entered_on"));
    let (create, update) = f.1.split_once("\nupdate:\n").expect("both lists");
    f.1 = format!(
        "{create}\nupdate:\n{}",
        update.replacen(", boss_id,", ",", 1)
    );
    let lock = "locks:\n";
    assert!(f.1.contains(lock));
    let town = "  - { fields: [crew_town], when: \"record.first_name == 'Held'\", refused: individual.kind_locked_while_linked }\n";
    f.1 = f.1.replacen(lock, &format!("{lock}{town}"), 1);
    let rel = "\nrelations:\n";
    assert!(f.1.contains(rel));
    let rules = "
form_rules:
  - { id: needs, fields: [crew_town], required: \"record.first_name == 'Needs'\" }
  - { id: hides, fields: [crew_first], visible: \"record.department != 'Hides'\", when_hidden: clear }
  - { id: ink, fields: [notes], required: \"record.ink_code == 'swim'\" }
  - { id: gone, fields: [crew_id], visible: \"record.department != 'Gone'\", when_hidden: clear }";
    f.1 = f.1.replacen(rel, &format!("{rules}{rel}"), 1);
    // A person's own choices, a choice copied from who follows them, and a command that makes one.
    for (line, more) in [
        (
            "\nrules:\n",
            "\nrules:\n  - { require: \"record.nib_code == null || record.notes != 'watch'\", refused: individual.exit_before_entry, on_set: [nib_code] }\n",
        ),
        (
            "\nrelations:\n",
            "\nrelations:\n  boss: { entity: individual, on: boss_id, read: kernel }\n",
        ),
        (
            "\nupdate:\n",
            "\n  copy: { crew_id: boss.crew_id, pal_id: boss.pal_id }\nupdate:\n",
        ),
        (
            "\ncommands:\n",
            "\ncommands:\n  join: { label: command.individual.onboarding_step, by: [user], module_only: true, fields: [crew_id] }\n",
        ),
    ] {
        assert_eq!(f.1.matches(line).count(), 1, "{line}");
        f.1 = f.1.replacen(line, more, 1);
    }
    // The person's own fields gain the choices, found by the `self_update:` key and not by the whole line, so a field
    // that another branch adds to that line breaks nothing (kmob #242).
    let own: Vec<usize> =
        f.1.match_indices("\n  self_update:")
            .map(|(i, _)| i + 1)
            .collect();
    assert_eq!(
        own.len(),
        1,
        "one self_update line in the individual blueprint"
    );
    let fields = own[0] + f.1[own[0]..].find("fields: [").expect("self_update fields");
    let end = fields
        + f.1[fields..]
            .find(']')
            .expect("the end of the self_update fields");
    f.1.insert_str(end, ", own_id, pen_id, nib_id, ink_id");
    f.1 = manifest::erase::decided(&f.1);
    // Out of the pack only managers add people; here coordinators do too, who see fewer people than a manager.
    let config = files
        .iter_mut()
        .find(|(_, t)| t.contains("people.create_teaching_roles: [manager]"))
        .unwrap();
    config.1 = config.1.replacen(
        "people.create_teaching_roles: [manager]",
        "people.create_teaching_roles: [manager, coordinator]",
        1,
    );
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: files
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .expect("pack with dependent choices");
    Box::leak(Box::new(m))
}

struct W {
    s: Shared,
    tenant: TenantId,
    manager_id: Uuid,
    site: Uuid,
    site_b: Uuid,
    manager: String,
    other_manager: String,
    /// A coordinator of `site` only: sees the people of `site`, not those of `site_b`.
    coordinator: String,
    db: TestDb,
}

async fn world() -> Option<W> {
    let man = manifest();
    let db = TestDb::new().await?;
    for (n, ty, _) in FIELDS {
        db.exec(&format!("ALTER TABLE individuals ADD COLUMN {n} {ty}"))
            .await;
    }
    for n in LOCKED {
        db.exec(&format!("ALTER TABLE individuals ADD COLUMN {n} text"))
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
        tenant,
        manager_id: m,
        site,
        site_b,
        manager,
        other_manager,
        coordinator,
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
    /// A reference item with `body` over its kind and code; its id.
    async fn item(&self, tok: &str, kind: &str, code: &str, body: J) -> String {
        let mut b = json!({ "kind": kind, "code": code, "label": code });
        b.as_object_mut()
            .unwrap()
            .extend(body.as_object().unwrap().clone());
        let (st, j) = self
            .call("POST", "/v1/records/ref_item", tok, Some(b))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{kind} {code}: {j}");
        j["id"].as_str().unwrap().to_string()
    }
    /// Creates a person of `site` with `body`, as the manager.
    async fn person(&self, site: Uuid, body: J) -> (StatusCode, J) {
        let mut b =
            json!({ "site_id": site, "first_name": "Tia", "last_name": "Dep", "kind": "tutor" });
        b.as_object_mut()
            .unwrap()
            .extend(body.as_object().unwrap().clone());
        self.call("POST", "/v1/records/individual", &self.manager, Some(b))
            .await
    }
    /// A club whose description fills a first and a last name; its id.
    async fn club(&self, name: &str, description: &str) -> String {
        let b = json!({ "kind": "sport_club", "name": name, "description": description });
        let (st, j) = self
            .call("POST", "/v1/records/partner", &self.manager, Some(b))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        j["id"].as_str().unwrap().to_string()
    }
    /// The command that chooses `club` for `person`, as a module runs it; the person after it.
    async fn join(&self, person: &J, club: &str) -> J {
        let ctx = RequestCtx::user(self.tenant, ActorId(self.manager_id));
        let id = RecordId(person["id"].as_str().unwrap().parse().unwrap());
        let cur = Records::get(&*self.s.kernel, &ctx, "individuals", id)
            .await
            .unwrap();
        let club = Value::Uuid(club.parse().unwrap());
        let fields = Record::from([
            ("version".to_string(), cur["version"].clone()),
            ("crew_id".to_string(), club),
        ]);
        let run = self
            .s
            .kernel
            .command(&ctx, "individuals", id, "join", Record::new(), fields);
        run.await.expect("the command");
        let path = format!("/v1/records/individual/{}", id.0);
        self.call("GET", &path, &self.manager, None).await.1
    }
    /// Changes `person` (its newest version) with `body`.
    async fn change(&self, tok: &str, person: &J, mut body: J) -> (StatusCode, J) {
        let path = format!("/v1/records/individual/{}", person["id"].as_str().unwrap());
        let (_, cur) = self.call("GET", &path, tok, None).await;
        body["version"] = cur["version"].clone();
        self.call("PATCH", &path, tok, Some(body)).await
    }
}

/// `(status, code, params)` of a refusal.
fn refusal((st, j): &(StatusCode, J)) -> (u16, &str, &J) {
    (
        st.as_u16(),
        j["code"].as_str().unwrap_or("none"),
        &j["params"],
    )
}

#[tokio::test]
async fn a_choice_outside_its_parent_answers_like_an_id_nobody_holds() {
    let Some(w) = world().await else { return };
    let m = &w.manager;
    let sport = w.item(m, "activity_type", "sport", json!({})).await;
    let art = w.item(m, "activity_type", "art", json!({})).await;
    let judo = w
        .item(m, "activity", "judo", json!({ "link_id": sport }))
        .await;
    let clay = w
        .item(m, "activity", "clay", json!({ "link_id": art }))
        .await;
    let theirs = w
        .item(&w.other_manager, "activity", "judo", json!({}))
        .await;

    let ok = w
        .person(
            w.site,
            json!({ "act_type_id": sport, "act_id": judo, "act_ids": [judo] }),
        )
        .await;
    assert_eq!(ok.0, StatusCode::CREATED, "{}", ok.1);
    let unknown = w
        .person(
            w.site,
            json!({ "act_type_id": sport, "act_id": Uuid::new_v4() }),
        )
        .await;
    let field = json!({ "field": "act_id" });
    assert_eq!(refusal(&unknown), (404, "field.ref_not_found", &field));
    // The check runs on the stored row, so the rollback must take the trail and the events with it.
    let written = "SELECT (SELECT count(*) FROM trail) + (SELECT count(*) FROM jobs)";
    let before = w.db.scalar(written).await;
    let outside = w
        .person(w.site, json!({ "act_type_id": sport, "act_id": clay }))
        .await;
    assert_eq!(outside, unknown, "an activity of another type");
    let foreign = w
        .person(w.site, json!({ "act_type_id": sport, "act_id": theirs }))
        .await;
    assert_eq!(foreign, unknown, "another agency's activity");
    let orphan = w.person(w.site, json!({ "act_id": judo })).await;
    assert_eq!(orphan, unknown, "a choice without its parent");
    let mixed = w
        .person(
            w.site,
            json!({ "act_type_id": sport, "act_ids": [judo, clay] }),
        )
        .await;
    assert_eq!(
        refusal(&mixed),
        (404, "field.ref_not_found", &json!({ "field": "act_ids" })),
        "one item of a list outside its parent"
    );
    assert_eq!(
        w.db.scalar(written).await,
        before,
        "a refused choice leaves no trail and fires nothing"
    );
}

#[tokio::test]
async fn a_parent_changed_under_a_kept_choice_is_refused_until_it_is_cleared() {
    let Some(w) = world().await else { return };
    let m = &w.manager;
    let sport = w.item(m, "activity_type", "sport", json!({})).await;
    let art = w.item(m, "activity_type", "art", json!({})).await;
    let judo = w
        .item(m, "activity", "judo", json!({ "link_id": sport }))
        .await;
    let clay = w
        .item(m, "activity", "clay", json!({ "link_id": art }))
        .await;
    let (st, p) = w
        .person(w.site, json!({ "act_type_id": sport, "act_id": judo }))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{p}");
    let outdated = w.change(m, &p, json!({ "act_type_id": art })).await;
    assert_eq!(
        refusal(&outdated),
        (
            422,
            "field.choice_outdated",
            &json!({ "field": "act_id", "on": "act_type_id" })
        ),
        "a kept choice of the old parent"
    );
    // Two parents change at once, and the choice still fits the first one declared.
    let set = json!({ "department": "North", "act_type_id": sport, "pair_id": judo });
    let (st, q) = w.person(w.site, set).await;
    assert_eq!(st, StatusCode::CREATED, "{q}");
    let both = json!({ "department": "South", "act_type_id": art });
    assert_eq!(
        w.change(m, &q, both).await.1["params"],
        json!({ "field": "pair_id", "on": "act_type_id" }),
        "names the parent that no longer fits"
    );
    // A write that leaves the parent alone does not ask again; the choice moves or clears with its parent.
    let other = w.change(m, &p, json!({ "first_name": "Zoe" })).await;
    assert_eq!(other.0, StatusCode::OK, "{}", other.1);
    let moved = w
        .change(m, &p, json!({ "act_type_id": art, "act_id": clay }))
        .await;
    assert_eq!(moved.0, StatusCode::OK, "{}", moved.1);
    let cleared = w
        .change(m, &p, json!({ "act_type_id": null, "act_id": null }))
        .await;
    assert_eq!(cleared.0, StatusCode::OK, "{}", cleared.1);
}

#[tokio::test]
async fn a_retired_choice_stays_on_its_record_and_is_refused_to_a_new_one() {
    let Some(w) = world().await else { return };
    let m = &w.manager;
    let sport = w.item(m, "activity_type", "sport", json!({})).await;
    let judo = w
        .item(m, "activity", "judo", json!({ "link_id": sport }))
        .await;
    let yoga = w
        .item(m, "activity", "yoga", json!({ "link_id": sport }))
        .await;
    let with = json!({ "act_type_id": sport, "act_id": judo, "act_ids": [judo] });
    let (st, p) = w.person(w.site, with.clone()).await;
    assert_eq!(st, StatusCode::CREATED, "{p}");
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/ref_item/{judo}/archive"),
            m,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let fresh = w.person(w.site, with).await;
    assert_eq!(
        refusal(&fresh),
        (404, "field.ref_not_found", &json!({ "field": "act_id" })),
        "a retired choice on a new record"
    );
    let kept = w
        .change(m, &p, json!({ "act_id": judo, "act_ids": [judo, yoga] }))
        .await;
    assert_eq!(
        kept.0,
        StatusCode::OK,
        "a retired choice already held: {}",
        kept.1
    );
}

#[tokio::test]
async fn a_hidden_kept_choice_answers_alike_whether_it_fits_or_not() {
    let Some(w) = world().await else { return };
    let mut answers = vec![];
    for department in ["North", "South"] {
        // A person of the other site, whom the coordinator of `site` cannot see.
        let (st, far) = w
            .person(w.site_b, json!({ "department": department }))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{far}");
        // Set while the record names no department: any person fits.
        let (st, p) = w.person(w.site, json!({ "peer_id": far["id"] })).await;
        assert_eq!(st, StatusCode::CREATED, "{p}");
        let own = w
            .change(&w.manager, &p, json!({ "department": department }))
            .await;
        assert_eq!(own.0, StatusCode::OK, "who sees the person: {}", own.1);
        let (st, p) = w.person(w.site, json!({ "peer_id": far["id"] })).await;
        assert_eq!(st, StatusCode::CREATED, "{p}");
        answers.push(
            w.change(&w.coordinator, &p, json!({ "department": "North" }))
                .await,
        );
    }
    let on = json!({ "field": "peer_id", "on": "department" });
    assert_eq!(
        refusal(&answers[0]),
        (422, "field.choice_outdated", &on),
        "a hidden person who fits"
    );
    assert_eq!(answers[0], answers[1], "a hidden person who does not fit");
}

#[tokio::test]
async fn the_kind_and_the_callers_role_narrow_the_choices() {
    let Some(w) = world().await else { return };
    let m = &w.manager;
    let tag = |code: &'static str, cycle: &'static str, modes: J| {
        let w = &w;
        async move {
            w.item(m, "theme", code, json!({ "cycle": cycle, "modes": modes }))
                .await
        }
    };
    let remote = tag("remote", "pro", json!(["remote"])).await;
    let onsite = tag("onsite", "pro", json!(["in_person"])).await;
    let any = tag("any", "pro", J::Null).await;
    let kid = tag("kid", "kid", J::Null).await;
    let (st, p) = w.person(w.site, json!({ "tag_id": remote })).await;
    assert_eq!(st, StatusCode::CREATED, "{p}");
    let not_found = json!({ "field": "tag_id" });
    for (what, tok, id, ok) in [
        (
            "a mode of the coordinator, by the manager",
            m,
            &onsite,
            false,
        ),
        (
            "a mode of the coordinator, by them",
            &w.coordinator,
            &onsite,
            true,
        ),
        // Held already: the coordinator's role does not undo what the record holds.
        ("an unrelated edit", &w.coordinator, &onsite, true),
        (
            "a mode of the manager, by the coordinator",
            &w.coordinator,
            &remote,
            false,
        ),
        ("no mode set", m, &any, true),
        ("a cycle of another kind of person", m, &kid, false),
    ] {
        let r = w
            .change(tok, &p, json!({ "tag_id": id, "first_name": "Ed" }))
            .await;
        if ok {
            assert_eq!(r.0, StatusCode::OK, "{what}: {}", r.1);
        } else {
            assert_eq!(
                refusal(&r),
                (404, "field.ref_not_found", &not_found),
                "{what} must be refused"
            );
        }
    }
    // A value with no line in the map allows nothing.
    let staff = w
        .person(w.site, json!({ "kind": "staff", "tag_id": any }))
        .await;
    assert_eq!(refusal(&staff), (404, "field.ref_not_found", &not_found));

    // The meta serves the filter, with the caller's own values and never the map by role.
    let read = |tok: String| {
        let w = &w;
        async move {
            let (st, j) = w.call("GET", "/v1/meta/individual", &tok, None).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            let fields = j["fields"].as_array().unwrap().clone();
            let of =
                move |n: &str| fields.iter().find(|f| f["name"] == n).unwrap()["source"].clone();
            (of("tag_id"), of("peer_id"), of("programme_id"))
        }
    };
    let (tag, peer, plain) = read(w.coordinator.clone()).await;
    assert_eq!(
        tag["depends"][1],
        json!({ "match": "modes", "values": ["in_person"], "or_empty": true })
    );
    assert_eq!(tag["depends"][0]["map"]["tutor"], json!(["pro"]));
    assert_eq!(peer["search"]["min_length"], json!(2));
    assert_eq!(peer["depends"][0]["when_empty"], json!("any"));
    assert_eq!(plain, J::Null, "a field without a source");
    assert_eq!(
        read(m.clone()).await.0["depends"][1]["values"],
        json!(["remote"])
    );
}

/// `or_empty` widens what a set parent, or a role with a line in the map, allows. It opens nothing where the parent is
/// empty or the role has no line: a target that names no value of its own is then refused like any other.
#[tokio::test]
async fn an_empty_parent_or_a_role_with_no_line_allows_nothing() {
    let Some(w) = world().await else { return };
    let m = &w.manager;
    let open = w.item(m, "theme", "open", json!({})).await; // no mode, no cycle
    let set = json!({ "department": "North", "kit_id": open, "badge_id": open });
    let (st, p) = w.person(w.site, set).await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "a set parent and a mapped role: {p}"
    );

    let r = w.person(w.site, json!({ "kit_id": open })).await;
    assert_eq!(
        refusal(&r),
        (404, "field.ref_not_found", &json!({ "field": "kit_id" })),
        "an empty parent allows no choice"
    );
    let (st, p) = w.person(w.site, json!({})).await;
    assert_eq!(st, StatusCode::CREATED, "{p}");
    let r = w
        .change(&w.coordinator, &p, json!({ "badge_id": open }))
        .await;
    assert_eq!(
        refusal(&r),
        (404, "field.ref_not_found", &json!({ "field": "badge_id" })),
        "a role with no line allows nothing"
    );
}

/// The copies of a person's club, in the order of [`LOCKED`], then the two parts of its contact.
fn copies(p: &J) -> J {
    let of = |n: &str| p[n].clone();
    let locked: Vec<J> = LOCKED[..4].iter().map(|n| of(n)).collect();
    json!([locked, of("crew_first"), of("crew_last")])
}

/// One choice writes several fields, once: each operation, the copies a caller may not send, those they may, and a
/// later change of the chosen record or of the person that leaves them alone.
#[tokio::test]
async fn a_choice_fills_the_fields_it_declares() {
    let Some(w) = world().await else { return };
    let m = &w.manager;
    let club = |name: &str, body: J| {
        let mut b = json!({ "kind": "sport_club", "name": name });
        b.as_object_mut()
            .unwrap()
            .extend(body.as_object().unwrap().clone());
        w.call("POST", "/v1/records/partner", m, Some(b))
    };
    let (st, north) = club("North Club", json!({ "city": "Rivertown", "address_line1": "1 Quay", "address_line2": "Hall B", "description": "Ada May Lee" })).await;
    assert_eq!(st, StatusCode::CREATED, "{north}");
    let (_, south) = club("South Club", json!({ "description": "Ada Overlongname" })).await;
    let north_copies = json!([
        ["North Club", "Rivertown", "1 Quay, Hall B", "sport"],
        "Ada",
        "May Lee"
    ]);

    let (st, p) = w.person(w.site, json!({ "crew_id": north["id"] })).await;
    assert_eq!(
        (st, copies(&p)),
        (StatusCode::CREATED, north_copies.clone()),
        "{p}"
    );

    // A locked copy is the server's alone; an editable one is kept as sent.
    let forged = json!({ "crew_id": north["id"], "crew_town": "Elsewhere" });
    let r = w.person(w.site, forged.clone()).await;
    let field = json!({ "field": "crew_town" });
    assert_eq!(refusal(&r), (422, "field.not_creatable", &field));
    let r = w.change(m, &p, forged).await;
    assert_eq!(refusal(&r), (422, "field.not_updatable", &field));
    let own = json!({ "crew_id": north["id"], "crew_first": "Eve" });
    let (_, q) = w.person(w.site, own).await;
    assert_eq!(
        (&q["crew_first"], &q["crew_last"]),
        (&json!("Eve"), &json!("May Lee"))
    );

    // A snapshot: the club moves, and the person is saved with the same choice.
    let path = format!("/v1/records/partner/{}", north["id"].as_str().unwrap());
    let moved = json!({ "version": north["version"], "city": "Hilltown" });
    let (st, j) = w.call("PATCH", &path, m, Some(moved)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let same = json!({ "crew_id": north["id"], "first_name": "Tea" });
    let (st, j) = w.change(m, &p, same).await;
    assert_eq!(
        (st, copies(&j)),
        (StatusCode::OK, north_copies),
        "the same choice sent again"
    );

    // A copy the record's own rules refuse is refused by its name, and nothing is written.
    let r = w.change(m, &p, json!({ "crew_id": south["id"] })).await;
    assert_eq!(
        (r.0.as_u16(), &r.1["params"]["field"]),
        (422, &json!("crew_last")),
        "{}",
        r.1
    );
    let (st, j) = w
        .change(m, &p, json!({ "crew_id": south["id"], "crew_last": "Lo" }))
        .await;
    let south_copies = json!([["South Club", null, null, "sport"], "Ada", "Lo"]);
    assert_eq!(
        (st, copies(&j)),
        (StatusCode::OK, south_copies),
        "another choice: {j}"
    );

    let (_, long) = club(
        "Long Club",
        json!({ "description": "Overlongname Overlongname" }),
    )
    .await;
    let (st, j) = w.person(w.site, json!({ "crew_id": long["id"] })).await;
    let named: Vec<_> = j["errors"].as_array().unwrap().iter().collect();
    let named: Vec<_> = named.iter().map(|e| &e["params"]["field"]).collect();
    assert_eq!(
        (st.as_u16(), named),
        (422, vec![&json!("crew_first"), &json!("crew_last")]),
        "every copy the rules refuse is named: {j}"
    );

    // Cleared with the choice, but for what the person typed or may have.
    let (st, j) = w.change(m, &p, json!({ "crew_id": null })).await;
    let cleared = json!([[null, null, null, null], "Ada", "Lo"]);
    assert_eq!(
        (st, copies(&j)),
        (StatusCode::OK, cleared),
        "no choice: {j}"
    );

    // The form rules (ADR 033) judge the write with its copies: one meets `required`, a hidden one is not kept.
    let needs = json!({ "first_name": "Needs" });
    let (st, j) = w.person(w.site, needs.clone()).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
    let (st, j) = w.change(m, &p, needs).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
    for (field, on, first) in [
        ("first_name", "Needs", json!("Ada")),
        ("department", "Hides", J::Null),
    ] {
        let body = json!({ "crew_id": north["id"], field: on });
        let made = w.person(w.site, body.clone()).await;
        for (st, j) in [made, w.change(m, &p, body).await] {
            assert!(st.is_success(), "a copy meets a required field: {j}");
            let got = (&j["crew_town"], &j["crew_first"]);
            assert_eq!(got, (&json!("Hilltown"), &first), "{j}");
        }
        let none = json!({ "crew_id": null, "first_name": "Tea" });
        let (st, j) = w.change(m, &p, none).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }

    // A lock on a copy holds for the choice that would change it.
    let held = json!({ "crew_id": north["id"], "first_name": "Held" });
    let (_, p) = w.person(w.site, held).await;
    let r = w
        .change(m, &p, json!({ "crew_id": south["id"], "crew_last": "Lo" }))
        .await;
    let code = "individual.kind_locked_while_linked";
    let got = (r.0.as_u16(), r.1["code"].as_str());
    assert_eq!(got, (409, Some(code)), "a locked copy is written: {}", r.1);
}

/// A choice that a form rule clears brings nothing: the same write without it, on create, change and command.
#[tokio::test]
async fn a_choice_a_form_rule_hides_leaves_no_copy() {
    let Some(w) = world().await else { return };
    let m = &w.manager;
    let (north, south) = (
        w.club("North", "Ada Lee").await,
        w.club("South", "Eve Lo").await,
    );
    let none = json!([[null, null, null, null], null, null]);
    let gone = json!({ "crew_id": north, "department": "Gone" });
    let (st, p) = w.person(w.site, gone.clone()).await;
    assert_eq!(st, StatusCode::CREATED, "{p}");
    assert_eq!(
        (&p["crew_id"], copies(&p)),
        (&J::Null, none),
        "a hidden choice left a copy: {p}"
    );

    // Cleared by a change that does not name it, and sent anew by the change that hides it: the locked copies go,
    // what staff may edit stays as it was.
    for sent in [None, Some(&south)] {
        let (_, p) = w.person(w.site, json!({ "crew_id": north })).await;
        assert_eq!(
            copies(&p),
            json!([["North", null, null, "sport"], "Ada", "Lee"])
        );
        let mut body = json!({ "department": "Gone" });
        if let Some(id) = sent {
            body["crew_id"] = json!(id);
        }
        let (st, j) = w.change(m, &p, body).await;
        let kept = json!([[null, null, null, null], "Ada", "Lee"]);
        assert_eq!((st, &j["crew_id"]), (StatusCode::OK, &J::Null), "{j}");
        assert_eq!(copies(&j), kept, "a hidden choice left a copy: {j}");
    }

    // Nor does a copy that is not kept meet a required field.
    let body = json!({ "crew_id": north, "department": "Gone", "first_name": "Needs" });
    let (st, j) = w.person(w.site, body).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");

    // By a command, and shown again.
    let j = w.join(&p, &north).await;
    assert_eq!(
        (&j["crew_id"], &j["crew_name"]),
        (&J::Null, &J::Null),
        "{j}"
    );
    let (_, p) = w.person(w.site, json!({})).await;
    let j = w.join(&p, &north).await;
    let got = json!([["North", null, null, "sport"], "Ada", "Lee"]);
    assert_eq!(copies(&j), got, "a command's choice brings its copies: {j}");
}

/// A choice copied from the parent brings its copies too, read as the writer sees the chosen record.
#[tokio::test]
async fn a_choice_copied_from_the_parent_brings_its_copies() {
    let Some(w) = world().await else { return };
    let north = w.club("North", "Ada Lee").await;
    let boss = json!({ "kind": "staff", "crew_id": north });
    let (st, boss) = w.person(w.site, boss).await;
    assert_eq!(st, StatusCode::CREATED, "{boss}");
    let (st, p) = w.person(w.site, json!({ "boss_id": boss["id"] })).await;
    assert_eq!(
        (st, &p["crew_id"]),
        (StatusCode::CREATED, &json!(north)),
        "{p}"
    );
    let got = json!([["North", null, null, "sport"], "Ada", "Lee"]);
    assert_eq!(copies(&p), got, "a copied choice brings its copies: {p}");

    // One the writer may not see is refused as if they had sent it, never copied for them.
    let (_, far) = w.person(w.site_b, json!({ "first_name": "Far" })).await;
    let boss = json!({ "kind": "staff", "pal_id": far["id"] });
    let (st, boss) = w.person(w.site, boss).await;
    assert_eq!(
        (st, &boss["pal_name"]),
        (StatusCode::CREATED, &json!("Far")),
        "{boss}"
    );
    let b = json!({ "site_id": w.site, "first_name": "Tia", "last_name": "Dep", "kind": "tutor", "boss_id": boss["id"] });
    let r = w
        .call("POST", "/v1/records/individual", &w.coordinator, Some(b))
        .await;
    let field = json!({ "field": "pal_id" });
    let wall = "a copied choice the writer may not see";
    assert_eq!(
        refusal(&r),
        (404, "field.ref_not_found", &field),
        "{wall}: {}",
        r.1
    );
}

/// A person's own choice brings the server's copies, and never writes a field that is not theirs.
#[tokio::test]
async fn a_self_edit_fills_no_field_the_person_may_not_write() {
    let Some(w) = world().await else { return };
    let m = &w.manager;
    let id = w.item(m, "activity", "swim", json!({})).await;
    let me = Uuid::new_v4();
    let (tenant, kernel) = (w.tenant, &w.db);
    kernel
        .bootstrap_member(tenant, ActorId(me), w.site, "tutor", &[w.site])
        .await;
    let (st, p) = w
        .person(w.site, json!({ "actor_id": me, "pen_code": "staff" }))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{p}");
    let tok = w.s.auth.issue(tenant, ActorId(me), 3600).unwrap();
    let body = |b: J| {
        let mut b = b;
        b["version"] = p["version"].clone();
        b
    };
    let path = format!("/v1/records/individual/{}", p["id"].as_str().unwrap());
    for b in [json!({ "pen_code": "mine" }), json!({ "pen_id": id })] {
        let (st, j) = w.call("PATCH", &path, &tok, Some(body(b))).await;
        assert_eq!(
            st,
            StatusCode::FORBIDDEN,
            "a self edit filled a staff field: {j}"
        );
    }
    let (st, j) = w
        .call("PATCH", &path, &tok, Some(body(json!({ "own_id": id }))))
        .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a locked copy is the server's to write: {j}"
    );
    let (_, j) = w.call("GET", &path, m, None).await;
    assert_eq!(
        (&j["own_code"], &j["pen_code"], &j["pen_id"]),
        (&json!("swim"), &json!("staff"), &J::Null),
        "{j}"
    );
}

/// What a write reads of the hidden fields is told from the copies its choice brings too: a rule of either kind that
/// runs because a copy changes answers the same whatever the hidden field holds.
#[tokio::test]
async fn a_copy_that_runs_a_rule_tells_nothing_of_a_hidden_field() {
    let Some(w) = world().await else { return };
    let id = w.item(&w.manager, "activity", "swim", json!({})).await;
    for (choice, notes) in [
        ("nib_id", json!("watch")),
        ("nib_id", json!("fine")),
        ("ink_id", J::Null),
        ("ink_id", json!("fine")),
    ] {
        let me = Uuid::new_v4();
        w.db.bootstrap_member(w.tenant, ActorId(me), w.site, "tutor", &[w.site])
            .await;
        let (st, p) = w
            .person(w.site, json!({ "actor_id": me, "notes": notes }))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{p}");
        let tok = w.s.auth.issue(w.tenant, ActorId(me), 3600).unwrap();
        let path = format!("/v1/records/individual/{}", p["id"].as_str().unwrap());
        let body = json!({ "version": p["version"], choice: id });
        let r = w.call("PATCH", &path, &tok, Some(body)).await;
        let wall = "a copy ran a rule on a hidden field";
        assert_eq!(
            (r.0.as_u16(), &r.1["code"]),
            (403, &json!("field.hidden")),
            "{wall}: {choice} {notes} {}",
            r.1
        );
    }
}

/// "Other" is its own field: words instead of a choice, never both, whichever of the two a write sends.
#[tokio::test]
async fn an_answer_outside_the_list_goes_in_its_own_field() {
    let Some(w) = world().await else { return };
    let m = &w.manager;
    let club = json!({ "kind": "sport_club", "name": "North Club" });
    let (_, club) = w.call("POST", "/v1/records/partner", m, Some(club)).await;
    let id = &club["id"];
    let field = json!({ "field": "crew_other" });
    let both = json!({ "crew_id": id, "crew_other": "A club abroad" });
    let r = w.person(w.site, both).await;
    assert_eq!(refusal(&r), (422, "field.other_with_choice", &field));
    let (st, p) = w
        .person(w.site, json!({ "crew_other": "A club abroad" }))
        .await;
    assert_eq!(st, StatusCode::CREATED, "words alone: {p}");
    let r = w.change(m, &p, json!({ "crew_id": id })).await;
    assert_eq!(
        refusal(&r),
        (422, "field.other_with_choice", &field),
        "beside the words the record holds"
    );
    let chosen = json!({ "crew_id": id, "crew_other": null });
    let (st, j) = w.change(m, &p, chosen).await;
    assert_eq!((st, &j["crew_id"]), (StatusCode::OK, id), "{j}");
}
