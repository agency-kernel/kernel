//! Special-needs answers (packs/tutoring/blueprints/special_need.yaml, blueprint `access.readers`) over HTTP on a real
//! database: who reads one is the agency's list per delivery mode of the person, inside what each listed role reads of
//! people itself; lists show it only for the modes the agency chose; and the answers kept among a person's flags moved.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Cause, Clock, ListQuery, RecordId, Records, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const NEEDS: &str = "/v1/records/special_need";
const PEOPLE: &str = "/v1/records/individual";

/// The people of the agency, by the site they belong to and the modes they are taught in.
const PEOPLE_OF: [(&str, bool, &[&str]); 6] = [
    ("in", true, &["in_person"]),
    ("other", false, &["in_person"]),
    ("away", true, &["remote"]),
    ("both", true, &["in_person", "remote"]),
    ("unset", true, &[]),
    ("far", false, &["remote"]),
];

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    /// Sets the agency's settings: a coordinator of the whole network.
    admin: RequestCtx,
    manager: String,
    /// The coordinator of the first site.
    coord: String,
    remote: String,
    /// Coordinator of the first site and remote coordinator of the network.
    mixed: String,
    tutor: String,
    /// The parent of `in`, `away` and `other`.
    parent: String,
    /// Each person's record, in the order of [`PEOPLE_OF`].
    ids: Vec<String>,
    /// Each person's answer.
    needs: Vec<String>,
}

async fn world() -> Option<W> {
    let man = manifest::tutoring();
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, a, b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (a, Some(net)), (b, Some(net))])
        .await;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let kernel = server::edge::widest_rates(man).into_iter().fold(
        db.kernel(clock.clone()).with_manifest(man),
        |k, (key, v)| k.with_platform_setting(key, v).unwrap(),
    );
    let s = Arc::new(AppState {
        kernel: Arc::new(kernel),
        channels: Arc::new(CaptureChannels::new()),
        clock: clock.clone(),
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock: Arc::new(testkit::ControlledClock::new(clock)),
    });
    let mut tokens = vec![];
    let mut admin = Uuid::nil();
    for seats in [
        vec![("manager", net, vec![net])],
        vec![("coordinator", a, vec![a])],
        vec![("remote_coordinator", net, vec![net])],
        vec![
            ("coordinator", a, vec![a]),
            ("remote_coordinator", net, vec![net]),
        ],
        vec![("tutor", a, vec![])],
        // The admin: a manager (`admin.roles`) and a coordinator of the network.
        vec![("manager", net, vec![net]), ("coordinator", net, vec![net])],
    ] {
        let id = Uuid::new_v4();
        for (role, unit, scope) in seats {
            db.bootstrap_member(tenant, ActorId(id), unit, role, &scope)
                .await;
        }
        tokens.push(s.auth.issue(tenant, ActorId(id), 3600).unwrap());
        admin = id;
    }
    let parent = Uuid::new_v4();
    let actors: Vec<Uuid> = PEOPLE_OF.iter().map(|_| Uuid::new_v4()).collect();
    db.add_guardian(
        tenant,
        ActorId(parent),
        a,
        &[actors[0], actors[1], actors[2]],
    )
    .await;
    let mut w = W {
        parent: s.auth.issue(tenant, ActorId(parent), 3600).unwrap(),
        s,
        db,
        tenant,
        admin: RequestCtx::user(tenant, ActorId(admin)),
        manager: tokens[0].clone(),
        coord: tokens[1].clone(),
        remote: tokens[2].clone(),
        mixed: tokens[3].clone(),
        tutor: tokens[4].clone(),
        ids: vec![],
        needs: vec![],
    };
    for ((name, first, modes), actor) in PEOPLE_OF.iter().zip(actors) {
        let site = if *first { a } else { b };
        w.db.bootstrap_member(tenant, ActorId(actor), site, "learner", &[])
            .await;
        let id = w
            .made(PEOPLE, json!({ "site_id": site, "first_name": name, "last_name": "Field", "kind": "learner", "modes": if modes.is_empty() { J::Null } else { json!(modes) } }))
            .await;
        // Linked to their sign-in: what a parent's own children are found by.
        w.db.exec(&format!(
            "UPDATE individuals SET actor_id = '{actor}' WHERE tenant_id = '{}' AND id = '{id}'",
            tenant.0
        ))
        .await;
        let need = w
            .made(
                NEEDS,
                json!({ "person_id": id, "declared": true, "support_note": "Large print" }),
            )
            .await;
        w.ids.push(id);
        w.needs.push(need);
    }
    Some(w)
}

impl W {
    async fn raw(
        &self,
        method: &str,
        path: &str,
        tok: &str,
        body: Option<J>,
    ) -> (StatusCode, String) {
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
        let st = resp.status();
        let b = resp.into_body().collect().await.unwrap().to_bytes();
        (st, String::from_utf8(b.to_vec()).unwrap())
    }
    async fn call(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (StatusCode, J) {
        let (st, t) = self.raw(method, path, tok, body).await;
        (st, serde_json::from_str(&t).unwrap_or(J::Null))
    }
    async fn made(&self, path: &str, body: J) -> String {
        let (st, j) = self.call("POST", path, &self.manager, Some(body)).await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        j["id"].as_str().unwrap().to_string()
    }
    fn at(&self, name: &str) -> usize {
        PEOPLE_OF.iter().position(|p| p.0 == name).unwrap()
    }
    async fn set(&self, key: &'static str, v: J) {
        self.s
            .kernel
            .set_tenant_setting(&self.admin, key, v)
            .await
            .unwrap();
    }
    /// Whose answers the caller reads, checked to be the same on the list, its total, the export and one by one.
    async fn reads(&self, tok: &str) -> Vec<&'static str> {
        let (st, j) = self
            .call("GET", &format!("{NEEDS}?limit=100"), tok, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let items = j["items"].as_array().cloned().unwrap_or_default();
        let (st, csv) = self
            .raw("GET", &format!("{NEEDS}/export.csv"), tok, None)
            .await;
        let mut out = vec![];
        for (i, (name, _, _)) in PEOPLE_OF.iter().enumerate() {
            let listed = items.iter().any(|x| x["id"] == json!(self.needs[i]));
            let one = self
                .call("GET", &format!("{NEEDS}/{}", self.needs[i]), tok, None)
                .await;
            let opened = one.0 == StatusCode::OK;
            assert!(
                opened || one.0 == StatusCode::NOT_FOUND,
                "{name}: {} {}",
                one.0,
                one.1
            );
            assert_eq!(listed, opened, "{name}: the list and the record differ");
            assert!(tok != self.manager || st == StatusCode::OK, "{st} {csv}");
            if st == StatusCode::OK {
                assert_eq!(
                    listed,
                    csv.contains(&self.ids[i]),
                    "{name}: the export differs"
                );
            }
            if listed {
                out.push(*name);
            }
        }
        out
    }
    /// The people whose own list row shows the caller that they have special needs.
    async fn badges(&self, tok: &str) -> Vec<&'static str> {
        let (st, j) = self
            .call("GET", &format!("{PEOPLE}?limit=100"), tok, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let items = j["items"].as_array().cloned().unwrap_or_default();
        let shows = |id: &String| {
            items.iter().any(|x| {
                assert!(x.get("special_needs").is_some(), "no badge column: {x}");
                x["id"] == json!(id) && x["special_needs"] == json!(true)
            })
        };
        PEOPLE_OF
            .iter()
            .enumerate()
            .filter(|(i, _)| shows(&self.ids[*i]))
            .map(|(_, p)| p.0)
            .collect()
    }
    async fn ask(&self, tok: &str, name: &str) -> StatusCode {
        let body = json!({ "person_id": self.ids[self.at(name)], "declared": true });
        self.call("POST", NEEDS, tok, Some(body)).await.0
    }
}

/// In person: the roles that open the pupils, each at its own sites. Remote: managers, remote coordinators and the
/// linked parent. Someone taught both ways is read by both; someone with no mode set counts as remote.
#[tokio::test]
async fn an_answer_is_read_by_who_is_listed_for_the_persons_mode() {
    let Some(w) = world().await else { return };
    let all = ["in", "other", "away", "both", "unset", "far"];
    assert_eq!(w.reads(&w.manager).await, all);
    // The record's policies name tutors, so that an agency may list them: until it does, they read none.
    assert_eq!(w.reads(&w.tutor).await, [""; 0], "AN UNLISTED ROLE");
    assert_eq!(
        w.reads(&w.remote).await.contains(&"unset"),
        !w.reads(&w.coord).await.contains(&"unset"),
        "NO MODE SET is read by both lists or by none"
    );
    assert!(
        !w.reads(&w.coord).await.contains(&"unset"),
        "NO MODE SET is read as in person"
    );
    assert_eq!(
        w.reads(&w.coord).await,
        ["in", "both"],
        "A SITE'S COORDINATOR"
    );
    assert_eq!(
        w.reads(&w.remote).await,
        ["away", "both", "unset", "far"],
        "A REMOTE COORDINATOR"
    );
    assert_eq!(w.reads(&w.parent).await, ["away"], "A PARENT");
    // Two roles: each reads for its own mode and at its own sites, never one with the other's reach.
    assert_eq!(
        w.reads(&w.mixed).await,
        ["in", "away", "both", "unset", "far"],
        "REACH LENT between two roles"
    );
}

/// People show it on lists only where every one of their modes is shown, and only to who reads the answer.
#[tokio::test]
async fn lists_show_it_for_the_modes_the_agency_chose() {
    let Some(w) = world().await else { return };
    assert_eq!(
        w.badges(&w.manager).await,
        ["in", "other"],
        "A REMOTE PUPIL on a list"
    );
    assert_eq!(w.badges(&w.coord).await, ["in"]);
    assert_eq!(w.badges(&w.remote).await, [""; 0]);
    assert_eq!(w.badges(&w.parent).await, [""; 0]);
    w.set("health.list_badge", json!([])).await;
    assert_eq!(w.badges(&w.manager).await, [""; 0]);
    w.set("health.list_badge", json!(["in_person", "remote"]))
        .await;
    assert_eq!(w.badges(&w.coord).await, ["in", "both"]);
}

/// The agency's own list decides, down to nobody; it opens no person to a role that does not read them.
#[tokio::test]
async fn an_agency_changes_who_reads_without_code() {
    let Some(w) = world().await else { return };
    w.set(
        "health.readers",
        json!(["in_person:manager", "in_person:tutor", "remote:coordinator"]),
    )
    .await;
    assert_eq!(w.reads(&w.manager).await, ["in", "other", "both"]);
    assert_eq!(w.reads(&w.coord).await, ["away", "both", "unset"]);
    assert_eq!(w.reads(&w.remote).await, [""; 0]);
    assert_eq!(
        w.reads(&w.tutor).await,
        [""; 0],
        "A TUTOR reads people they do not see"
    );
    w.set("health.readers", json!([])).await;
    assert_eq!(w.reads(&w.manager).await, [""; 0], "AN EMPTY LIST reads");
    let bad =
        w.s.kernel
            .set_tenant_setting(&w.admin, "health.readers", json!(["in_person:managers"]))
            .await;
    assert!(bad.is_err(), "a role mistyped is refused");
}

/// The person's mode is read where it is: a change counts at once, for the reader, the list and the writer.
#[tokio::test]
async fn a_change_of_mode_changes_who_reads_at_once() {
    let Some(w) = world().await else { return };
    let (_, p) = w
        .call("GET", &format!("{PEOPLE}/{}", w.ids[0]), &w.manager, None)
        .await;
    let body = json!({ "modes": ["remote"], "version": p["version"] });
    let (st, j) = w
        .call(
            "PATCH",
            &format!("{PEOPLE}/{}", w.ids[0]),
            &w.manager,
            Some(body),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(w.reads(&w.coord).await, ["both"]);
    assert_eq!(w.badges(&w.manager).await, ["other"]);
    let body = json!({ "declared": false, "version": 1 });
    let (st, _) = w
        .call(
            "PATCH",
            &format!("{NEEDS}/{}", w.needs[0]),
            &w.coord,
            Some(body),
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "WRITTEN by who reads it no more");
}

/// Nobody lets themselves in by changing the person: who does not read the answers before a change does not read them
/// after it, whether there is one or not. Who reads them already changes the mode, and every other change goes through.
/// The kernel judges any field; the mode is the one tested, since no role of today's pack can move a person to a site
/// where it is listed.
#[tokio::test]
async fn nobody_becomes_a_reader_by_changing_the_person() {
    let Some(w) = world().await else { return };
    let change = |tok: String, name: &'static str, mut body: J| {
        let w = &w;
        async move {
            let path = format!("{PEOPLE}/{}", w.ids[w.at(name)]);
            let (_, p) = w.call("GET", &path, &w.manager, None).await;
            body["version"] = p["version"].clone();
            w.call("PATCH", &path, &tok, Some(body)).await.0
        }
    };
    let both = json!({ "modes": ["remote", "in_person"] });
    let there = change(w.coord.clone(), "away", both.clone()).await;
    assert_eq!(
        w.reads(&w.coord).await,
        ["in", "both"],
        "LET IN by a change of mode"
    );
    let unset = change(w.coord.clone(), "unset", json!({ "modes": ["in_person"] })).await;
    w.db.exec(&format!(
        "DELETE FROM special_needs WHERE tenant_id = '{}' AND person_id = '{}'",
        w.tenant.0, w.ids[2]
    ))
    .await;
    let none = change(w.coord.clone(), "away", both.clone()).await;
    assert_eq!(
        (there, unset, none),
        (
            StatusCode::FORBIDDEN,
            StatusCode::FORBIDDEN,
            StatusCode::FORBIDDEN
        ),
        "LET IN, or an answer told by the refusal"
    );
    // Not a lock on the person: another field, a mode that opens nothing new, and whoever reads the answers.
    for (tok, name, body) in [
        (&w.coord, "away", json!({ "city": "Lyon" })),
        (&w.coord, "both", json!({ "modes": ["in_person"] })),
        (&w.coord, "in", json!({ "modes": ["remote"] })),
        (&w.manager, "away", both),
    ] {
        assert_eq!(
            change(tok.clone(), name, body.clone()).await,
            StatusCode::OK,
            "{name}: {body}"
        );
    }
}

/// Who may not read an answer learns nothing by giving one: refused the same, whether the person has one or not.
#[tokio::test]
async fn giving_an_answer_tells_nothing_about_one_kept() {
    let Some(w) = world().await else { return };
    assert_eq!(w.ask(&w.coord, "in").await, StatusCode::CONFLICT);
    let before = w.ask(&w.coord, "away").await;
    let (st, _) = w
        .call("GET", &format!("{NEEDS}/{}", w.needs[2]), &w.coord, None)
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    w.db.exec(&format!(
        "DELETE FROM special_needs WHERE tenant_id = '{}' AND person_id = '{}'",
        w.tenant.0, w.ids[2]
    ))
    .await;
    let after = w.ask(&w.coord, "away").await;
    assert_eq!(
        (before, after),
        (StatusCode::FORBIDDEN, StatusCode::FORBIDDEN),
        "AN ANSWER told by a refusal"
    );
    // Who reads it but does not keep records writes none, and whose it is never changes.
    assert_eq!(w.ask(&w.remote, "away").await, StatusCode::FORBIDDEN);
    let body = json!({ "person_id": w.ids[2], "version": 1 });
    let (st, j) = w
        .call(
            "PATCH",
            &format!("{NEEDS}/{}", w.needs[0]),
            &w.manager,
            Some(body),
        )
        .await;
    assert!(st.is_client_error(), "{st} {j}");
}

/// The system timer has no job on them (policy `no-system-reads-special-needs`).
#[tokio::test]
async fn the_timer_reads_no_answer() {
    let Some(w) = world().await else { return };
    let timer = RequestCtx::system(w.tenant, Cause::Timer);
    let id = RecordId(Uuid::parse_str(&w.needs[0]).unwrap());
    let k = &w.s.kernel;
    assert!(k.get(&timer, "special_needs", id).await.is_err());
    let all = k.list(&timer, "special_needs", ListQuery::default()).await;
    assert!(all.unwrap_or_default().is_empty());
}

/// An answer kept among a person's flags moves to its own record, in the shared tables and in an own schema, once.
/// The test's database owner passes row-level security by, so the tenant the script sets for each move is not proven
/// here: without it a database owner under row-level security moves nothing, and the tightened check then refuses.
#[tokio::test]
async fn the_answers_kept_as_a_flag_move() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (_, script) = kernel::migrate::MIGRATIONS
        .iter()
        .find(|(n, _)| n.ends_with("_special_needs.sql"))
        .expect("the migration");
    let (t, own) = (TenantId(Uuid::new_v4()), TenantId(Uuid::new_v4()));
    db.add_tenant(t, true).await;
    db.add_tenant(own, true).await;
    let site = Uuid::new_v4();
    let person = |schema: &str, t: TenantId, flags: &str| {
        format!(
            "INSERT INTO {schema}.individuals (tenant_id, id, site_id, first_name, last_name, kind, profile_flags) \
             VALUES ('{}', '{}', '{site}', 'Nina', 'Field', 'learner', '{flags}');",
            t.0,
            Uuid::new_v4()
        )
    };
    db.exec(&format!(
        "SELECT kernel_create_tenant_schema('t_needs');
         UPDATE tenants SET placement = 'own_schema', schema_name = 't_needs' WHERE id = '{}';
         ALTER TABLE individuals DROP CONSTRAINT individuals_profile_flags_check;
         ALTER TABLE t_needs.individuals DROP CONSTRAINT individuals_profile_flags_check;
         DROP TABLE t_needs.special_needs;
         {}{}{}{}",
        own.0,
        person("public", t, r#"["minor", "special_needs"]"#),
        person("public", t, r#"["special_needs"]"#),
        person("public", t, r#"["minor"]"#),
        person("t_needs", own, r#"["special_needs"]"#),
    ))
    .await;
    db.exec(script).await;
    db.exec(script).await;
    let holds = |what: &str| {
        format!("DO $$ BEGIN IF NOT ({what}) THEN RAISE EXCEPTION 'does not hold'; END IF; END $$")
    };
    for what in [
        "(SELECT count(*) FROM public.special_needs WHERE declared) = 2",
        "(SELECT count(*) FROM public.individuals WHERE profile_flags @> '[\"minor\"]') = 2",
        "(SELECT count(*) FROM public.individuals WHERE profile_flags @> '[\"special_needs\"]') = 0",
        "(SELECT count(*) FROM t_needs.special_needs n JOIN t_needs.individuals i ON i.id = n.person_id) = 1",
        "(SELECT count(*) FROM t_needs.individuals WHERE profile_flags @> '[\"special_needs\"]') = 0",
    ] {
        println!("{what}");
        db.exec(&holds(what)).await;
    }
}

/// The page that says what each role may do follows the agency's list too: it never shows a reader who is not one.
#[tokio::test]
async fn the_access_page_says_who_reads() {
    let Some(w) = world().await else { return };
    let boss = w.s.auth.issue(w.tenant, w.admin.actor, 3600).unwrap();
    let path = "/v1/settings/access?entity=SpecialNeed&action=view";
    let says = |role: &'static str| {
        let (w, boss) = (&w, boss.clone());
        async move {
            let (st, j) = w.call("GET", path, &boss, None).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["role"] == role)
                .unwrap_or_else(|| panic!("no {role}: {j}"))
                .to_string()
        }
    };
    assert!(
        says("tutor").await.contains("never"),
        "{}",
        says("tutor").await
    );
    let c = says("coordinator").await;
    assert!(c.contains("in_person") && !c.contains("remote"), "{c}");
    w.set("health.readers", json!(["in_person:tutor"])).await;
    assert!(says("coordinator").await.contains("never"));
    assert!(says("tutor").await.contains("in_person"));
}

/// What a published policy forbids one role of a person stays forbidden when another of their roles is listed.
#[tokio::test]
async fn a_forbid_on_people_holds_for_the_answers() {
    let Some(w) = world().await else { return };
    let set = format!(
        "{}\n@id(\"probe-no-people\")\nforbid (principal in Role::\"coordinator\", action == Action::\"view\", resource is Individual);\n",
        w.s.manifest.policies
    );
    w.s.kernel.publish_policies(&w.admin, &set).await.unwrap();
    assert_eq!(w.reads(&w.remote).await, ["away", "both", "unset", "far"]);
    assert_eq!(
        w.reads(&w.mixed).await,
        [""; 0],
        "A FORBID passed by a list"
    );
}
