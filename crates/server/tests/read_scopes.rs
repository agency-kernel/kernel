//! How far each role reads people (`people.read_scopes`, k-read-scopes) over HTTP on a real database: the people of its
//! sites, those it follows, those of the programmes and of the departments its membership names. The same people on the
//! list, its count, the export, the record and its history; never a change or a special-needs answer, and a
//! contact only where the agency gives the role `contacts`.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, Record, Records, RequestCtx, TenantId, Uuid, Value};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const PEOPLE: &str = "/v1/records/individual";
const NEEDS: &str = "/v1/records/special_need";
const SEATS: &str = "/v1/records/membership";
const PAIRS: &str = "/v1/records/engagement";
const KEY: &str = "people.read_scopes";
const ROLES: [&str; 3] = ["coordinator", "remote_coordinator", "referent"];
/// The pupils: `near` at the staff's own site, the others at another one, each reached one way or by nothing.
const PUPILS: [&str; 5] = ["near", "mine", "prog", "dept", "none"];

struct W {
    s: Shared,
    db: TestDb,

    admin: RequestCtx,
    manager: String,
    /// One per role of [`ROLES`], at the first site, with the programme and the department.
    staff: Vec<String>,
    /// Their staff records.
    records: Vec<String>,
    /// A coordinator of the same site whose membership names nothing.
    bare: String,
    ids: Vec<String>,
    near: Uuid,
    net: Uuid,
    programme: String,
    other_programme: String,
}

async fn world() -> Option<W> {
    let man = manifest::tutoring();
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, near, far) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (near, Some(net)), (far, Some(net))])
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
    let mut people = vec![];
    for (role, unit) in [("manager", net), ("coordinator", net)]
        .into_iter()
        .chain(ROLES.map(|r| (r, near)))
        .chain([("coordinator", near)])
    {
        let id = Uuid::new_v4();
        db.bootstrap_member(tenant, ActorId(id), unit, role, &[unit])
            .await;
        people.push((id, s.auth.issue(tenant, ActorId(id), 3600).unwrap()));
    }
    // The admin role (`admin.roles`) is the manager: the network's coordinator, the admin, holds it too.
    db.bootstrap_member(tenant, ActorId(people[1].0), net, "manager", &[net])
        .await;
    let mut w = W {
        s,
        db,
        admin: RequestCtx::user(tenant, ActorId(people[1].0)),
        manager: people[0].1.clone(),
        staff: people[2..5].iter().map(|p| p.1.clone()).collect(),
        records: vec![],
        bare: people[5].1.clone(),
        ids: vec![],
        near,
        net,
        programme: String::new(),
        other_programme: String::new(),
    };
    w.programme = w
        .made("/v1/records/programme", json!({ "label": "Reading" }))
        .await;
    w.other_programme = w
        .made("/v1/records/programme", json!({ "label": "Maths" }))
        .await;
    for (id, _) in &people[2..5] {
        w.db.exec(&format!(
            "UPDATE memberships SET groups = '[\"{}\"]', areas = '[\"North\"]' WHERE tenant_id = '{}' AND actor_id = '{id}'",
            w.programme, tenant.0
        ))
        .await;
        let staff =
            json!({ "site_id": far, "first_name": "Staff", "last_name": "Field", "kind": "staff" });
        let rec = w.made(PEOPLE, staff).await;
        w.db.exec(&format!(
            "UPDATE individuals SET actor_id = '{id}' WHERE tenant_id = '{}' AND id = '{rec}'",
            tenant.0
        ))
        .await;
        w.records.push(rec);
    }
    for name in PUPILS {
        let site = if name == "near" { near } else { far };
        let mut b = json!({ "site_id": site, "first_name": name, "last_name": "Field", "kind": "learner",
            "email": format!("{name}@example.test"), "modes": ["in_person", "remote"] });
        match name {
            "prog" => b["programme_id"] = json!(w.programme),
            "dept" => b["department"] = json!("North"),
            // Another programme and another department than the staff's.
            "mine" => {
                b["programme_id"] = json!(w.other_programme);
                b["department"] = json!("South");
            }
            _ => {}
        }
        let id = w.made(PEOPLE, b).await;
        w.made(NEEDS, json!({ "person_id": id, "declared": true }))
            .await;
        w.ids.push(id);
    }
    Some(w)
}

impl W {
    async fn raw(&self, m: &str, path: &str, tok: &str, body: Option<J>) -> (StatusCode, String) {
        let req = Request::builder()
            .method(m)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .header("content-type", "application/json")
            .body(body.map_or_else(Body::empty, |j| Body::from(j.to_string())))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let b = resp.into_body().collect().await.unwrap().to_bytes();
        (st, String::from_utf8(b.to_vec()).unwrap())
    }
    async fn call(&self, m: &str, path: &str, tok: &str, body: Option<J>) -> (StatusCode, J) {
        let (st, t) = self.raw(m, path, tok, body).await;
        (st, serde_json::from_str(&t).unwrap_or(J::Null))
    }
    async fn made(&self, path: &str, body: J) -> String {
        let (st, j) = self.call("POST", path, &self.manager, Some(body)).await;
        assert_eq!(st, StatusCode::CREATED, "{path}: {j}");
        j["id"].as_str().unwrap().to_string()
    }
    async fn staff_id(&self, role: usize) -> Uuid {
        let path = format!("{PEOPLE}/{}", self.records[role]);
        let (_, j) = self.call("GET", &path, &self.manager, None).await;
        j["actor_id"].as_str().unwrap().parse().unwrap()
    }
    async fn set(&self, v: J) {
        self.s
            .kernel
            .set_tenant_setting(&self.admin, KEY, v)
            .await
            .unwrap();
    }
    /// Gives `mine` to the staff person of `role` (its place in [`ROLES`]).
    async fn followed_by(&self, role: usize) {
        let path = format!("{PEOPLE}/{}", self.ids[1]);
        let (_, j) = self.call("GET", &path, &self.manager, None).await;
        let body = json!({ "managed_by": self.records[role], "version": j["version"] });
        let (st, j) = self.call("PATCH", &path, &self.manager, Some(body)).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    /// The pupils `tok` reads: `want` on each path, so that a path that differs is named.
    async fn reads(&self, tok: &str, want: &[&str], why: &str) {
        let q = "f.kind=learner&limit=100";
        let (st, j) = self.call("GET", &format!("{PEOPLE}?{q}"), tok, None).await;
        assert_eq!(st, StatusCode::OK, "{why}: {j}");
        let empty = vec![];
        let items = j["items"].as_array().unwrap_or(&empty);
        let listed: Vec<&str> = PUPILS
            .into_iter()
            .zip(&self.ids)
            .filter(|(_, id)| items.iter().any(|x| x["id"] == json!(id)))
            .map(|(n, _)| n)
            .collect();
        assert_eq!(listed, want, "THE LIST: {why} <{}>", listed.join(" "));
        let n = want.len();
        assert_eq!(j["total"], json!(n), "THE TOTAL: {why}");
        let (_, j) = self
            .call("GET", &format!("{PEOPLE}/count?f.kind=learner"), tok, None)
            .await;
        assert_eq!(j["total"], json!(n), "THE COUNT: {why}: {j}");
        let (st, csv) = self
            .raw(
                "GET",
                &format!("{PEOPLE}/export.csv?f.kind=learner"),
                tok,
                None,
            )
            .await;
        for (name, id) in PUPILS.iter().zip(&self.ids) {
            let seen = want.contains(name);
            if st == StatusCode::OK {
                assert_eq!(csv.contains(id.as_str()), seen, "THE EXPORT: {why}: {name}");
            }
            let status = if seen {
                StatusCode::OK
            } else {
                StatusCode::NOT_FOUND
            };
            for (what, path) in [
                ("THE RECORD", format!("{PEOPLE}/{id}")),
                ("THE HISTORY", format!("/v1/history/individual/{id}")),
            ] {
                let (st, j) = self.call("GET", &path, tok, None).await;
                assert_eq!(st, status, "{what}: {why}: {name}: {j}");
            }
        }
        assert!(
            st == StatusCode::OK || tok == self.staff[2] || n == 0,
            "THE EXPORT: {why}: {st} {csv}"
        );
    }
}

/// Before an agency says otherwise each role reads what it read before the setting existed: a coordinator its sites, a
/// remote coordinator the agency, a referent no one but themselves. Unset and set to the same are alike.
#[tokio::test]
async fn an_unset_list_reads_as_before() {
    let Some(w) = world().await else { return };
    w.followed_by(0).await;
    for set in [false, true] {
        if set {
            w.set(json!(["coordinator:site", "remote_coordinator:agency"]))
                .await;
        }
        w.reads(&w.manager, &PUPILS, "a manager").await;
        w.reads(&w.staff[0], &["near"], "a coordinator").await;
        w.reads(&w.bare, &["near"], "a coordinator with no list")
            .await;
        w.reads(&w.staff[1], &PUPILS, "a remote coordinator").await;
        w.reads(&w.staff[2], &[], "a referent").await;
    }
}

/// Each scope alone, for each role: the people it reaches and nobody else, on every path; then two together.
#[tokio::test]
async fn each_scope_reaches_its_own_people() {
    let Some(w) = world().await else { return };
    for (i, role) in ROLES.into_iter().enumerate() {
        w.followed_by(i).await;
        let tok = &w.staff[i];
        for (scope, who) in [
            ("site", "near"),
            ("managed", "mine"),
            ("programmes", "prog"),
            ("departments", "dept"),
        ] {
            w.set(json!([format!("{role}:{scope}")])).await;
            w.reads(tok, &[who], &format!("{role}:{scope}")).await;
        }
        w.set(json!([
            format!("{role}:site"),
            format!("{role}:departments")
        ]))
        .await;
        w.reads(tok, &["near", "dept"], &format!("{role}, two scopes"))
            .await;
        w.set(json!([])).await;
        w.reads(tok, &[], &format!("{role}, none")).await;
        w.reads(&w.manager, &PUPILS, "a manager, whatever the list")
            .await;
    }
}

/// A membership that names no programme or department reaches nobody by them, and so does a person with none.
#[tokio::test]
async fn an_empty_list_reaches_nobody() {
    let Some(w) = world().await else { return };
    for scope in ["programmes", "departments", "managed"] {
        w.set(json!([format!("coordinator:{scope}")])).await;
        w.reads(&w.bare, &[], &format!("AN EMPTY LIST, {scope}"))
            .await;
    }
    let unknown = [json!(["coordinator:planet"]), json!(["tutor:site"])];
    for v in unknown {
        let r = w.s.kernel.set_tenant_setting(&w.admin, KEY, v).await;
        assert!(r.is_err(), "AN UNKNOWN ENTRY is saved");
    }
}

/// Reading beyond the site is reading the record: no contact unless given, no special-needs answer, no change.
#[tokio::test]
async fn beyond_the_site_is_the_record_alone() {
    let Some(w) = world().await else { return };
    w.followed_by(0).await;
    w.set(json!(["coordinator:site", "coordinator:managed"]))
        .await;
    let tok = &w.staff[0];
    w.reads(tok, &["near", "mine"], "site and followed").await;
    for (i, site) in [(0, true), (1, false)] {
        let path = format!("{PEOPLE}/{}", w.ids[i]);
        let (_, j) = w.call("GET", &path, tok, None).await;
        assert_eq!(j["email"].is_string(), site, "THE CONTACT: {j}");
        let (_, j) = w.call("GET", NEEDS, tok, None).await;
        let holds = |x: &J| x["person_id"] == json!(w.ids[i]);
        let answers = j["items"].as_array().unwrap();
        assert_eq!(answers.iter().any(holds), site, "THE ANSWER: {j}");
        let (_, j) = w.call("GET", &path, &w.manager, None).await;
        let body = json!({ "first_name": "Elsewhere", "version": j["version"] });
        let (st, j) = w.call("PATCH", &path, tok, Some(body)).await;
        assert_eq!(st == StatusCode::OK, site, "THE CHANGE: {st} {j}");
    }
    // Without its site a coordinator changes and adds nobody there.
    w.set(json!(["coordinator:managed"])).await;
    let path = format!("{PEOPLE}/{}", w.ids[0]);
    let (_, j) = w.call("GET", &path, &w.manager, None).await;
    let body = json!({ "first_name": "Elsewhere", "version": j["version"] });
    let (st, _) = w.call("PATCH", &path, tok, Some(body)).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "A CHANGE without the site");
}

/// `contacts` adds the email and phone of the people a role's other entries reach, on the list, the export and the record,
/// and nothing else of what is internal. A role without it, or with nothing else, sees none.
///
/// One test per role, each named `contacts_follow_who_a_role_reads_<part>` (1 Jan, orch #196): as one test the three
/// roles took 176 s in a merge-run shard, the floor of that shard. Each part starts from its own world, so none reads
/// another's state, and together they assert what the one test did.
async fn contacts_follow(only: Option<usize>) {
    let Some(w) = world().await else { return };
    let set = "phone = '+33600000001', city = 'Lyon', notes = 'a note', birth_date = '2014-03-02', \
               second_contact_phone = '+33600000002'";
    w.db.exec(&format!(
        "UPDATE individuals SET {set} WHERE kind = 'learner'"
    ))
    .await;
    // The email and phone of each pupil the caller reads, by name, the same on every path.
    let shown = async |tok: &str, why: &str| {
        let q = format!("{PEOPLE}?f.kind=learner&limit=100");
        let (_, j) = w.call("GET", &q, tok, None).await;
        let export = format!("{PEOPLE}/export.csv?f.kind=learner");
        let (st, csv) = w.raw("GET", &export, tok, None).await;
        let mut out = vec![];
        for (name, id) in PUPILS.iter().zip(&w.ids) {
            let empty = vec![];
            let mut rows = j["items"].as_array().unwrap_or(&empty).iter();
            let Some(row) = rows.find(|x| x["id"] == json!(id)) else {
                continue;
            };
            let (_, one) = w.call("GET", &format!("{PEOPLE}/{id}"), tok, None).await;
            let mail = format!("{name}@example.test");
            let on = one["email"] == json!(mail) && one["phone"] == json!("+33600000001");
            assert_eq!(
                row["email"], one["email"],
                "{why}: {name}, THE LIST AND THE RECORD"
            );
            if st == StatusCode::OK {
                assert_eq!(csv.contains(&mail), on, "{why}: {name}, THE EXPORT");
            }
            if *name != "near" {
                for f in ["city", "notes", "birth_date", "second_contact_phone"] {
                    assert_eq!(one[f], J::Null, "{why}: MORE THAN A CONTACT: {f}");
                }
            }
            if on {
                out.push(*name);
            }
        }
        out
    };
    let Some(only) = only else {
        // As the pack ships: whoever a role reads.
        assert_eq!(shown(&w.staff[0], "coordinator").await, ["near"]);
        assert_eq!(
            shown(&w.staff[1], "remote").await,
            PUPILS,
            "A REMOTE COORDINATOR'S CONTACTS"
        );
        // And never a special-needs answer (a change of a contact: kernel `a_contact_is_read_and_not_written`), also
        // while the coordinator holds a second role over the whole agency, as before the split (rev6 #818).
        w.set(json!(["coordinator:managed", "coordinator:contacts"]))
            .await;
        w.followed_by(0).await;
        let id = ActorId(w.staff_id(0).await);
        w.db.bootstrap_member(w.admin.tenant, id, w.net, "remote_coordinator", &[w.net])
            .await;
        let path = format!("{PEOPLE}/{}", w.ids[1]);
        let (_, j) = w.call("GET", &path, &w.staff[0], None).await;
        assert_eq!(j["email"], json!("mine@example.test"));
        let (_, j) = w.call("GET", NEEDS, &w.staff[0], None).await;
        assert_eq!(
            j["items"].as_array().map(Vec::len),
            Some(0),
            "AN ANSWER: {j}"
        );
        return;
    };
    // Each also holds another role over the whole agency, which has no contacts: whoever they read only in that one
    // shows none.
    const OTHERS: [(&str, &str); 3] = [
        ("remote_coordinator", "agency"),
        ("referent", "site"),
        ("remote_coordinator", "agency"),
    ];
    for (i, role) in ROLES.into_iter().enumerate().filter(|(i, _)| *i == only) {
        w.followed_by(i).await;
        let tok = &w.staff[i];
        let id = ActorId(w.staff_id(i).await);
        w.db.bootstrap_member(w.admin.tenant, id, w.net, OTHERS[i].0, &[w.net])
            .await;
        let wide = format!("{}:{}", OTHERS[i].0, OTHERS[i].1);
        for (scope, who) in [
            ("site", "near"),
            ("managed", "mine"),
            ("programmes", "prog"),
            ("departments", "dept"),
        ] {
            let why = format!("{role}:{scope}");
            w.set(json!([why, format!("{role}:contacts"), wide])).await;
            w.reads(tok, &PUPILS, &format!("{why} and {wide}")).await;
            assert_eq!(
                shown(tok, &why).await,
                [who],
                "A CONTACT THROUGH THE OTHER ROLE: {why}"
            );
            w.set(json!([why, format!("{role}:contacts")])).await;
            assert_eq!(shown(tok, &why).await, [who], "NO CONTACT: {why}");
            // The site shows a coordinator more than the contacts, with or without the entry.
            if (role, scope) != ("coordinator", "site") {
                let other = if i == 2 { ROLES[0] } else { ROLES[2] };
                w.set(json!([why, format!("{other}:contacts")])).await;
                assert_eq!(
                    shown(tok, &why).await,
                    [""; 0],
                    "A CONTACT NOBODY GAVE: {why}"
                );
            }
        }
        w.set(json!([format!("{role}:contacts")])).await;
        w.reads(tok, &[], &format!("{role}, contacts alone")).await;
    }
}

#[tokio::test]
async fn contacts_follow_who_a_role_reads_as_shipped() {
    contacts_follow(None).await;
}

#[tokio::test]
async fn contacts_follow_who_a_role_reads_through_the_coordinator() {
    contacts_follow(Some(0)).await;
}

#[tokio::test]
async fn contacts_follow_who_a_role_reads_through_the_remote_coordinator() {
    contacts_follow(Some(1)).await;
}

#[tokio::test]
async fn contacts_follow_who_a_role_reads_through_the_referent() {
    contacts_follow(Some(2)).await;
}

/// Who grants a role gives only the programmes and departments their own membership names; who manages the whole
/// agency gives any.
#[tokio::test]
async fn a_grant_names_only_what_the_granter_holds() {
    let Some(w) = world().await else { return };
    let refused = json!("membership.beyond_reach");
    for (tok, groups, areas, ok, why) in [
        (&w.staff[0], json!([]), json!([]), true, "nothing"),
        (
            &w.staff[0],
            json!([w.programme]),
            json!(["North"]),
            true,
            "their own",
        ),
        (
            &w.staff[0],
            json!([w.other_programme]),
            json!([]),
            false,
            "another programme",
        ),
        (
            &w.staff[0],
            json!([]),
            json!(["South"]),
            false,
            "another department",
        ),
        (
            &w.manager,
            json!([w.other_programme]),
            json!(["South"]),
            true,
            "a manager",
        ),
    ] {
        let body = json!({ "actor_id": Uuid::new_v4(), "org_unit_id": w.near, "role": "tutor", "groups": groups, "areas": areas });
        let (st, j) = w.call("POST", SEATS, tok, Some(body.clone())).await;
        assert_eq!(st == StatusCode::CREATED, ok, "A GRANT, {why}: {st} {j}");
        assert!(
            ok || j.to_string().contains(refused.as_str().unwrap()),
            "{j}"
        );
    }
}

/// Authority over someone who follows a person of another site is authority over what they may read there: a site's
/// coordinator does not give it.
#[tokio::test]
async fn who_follows_someone_elsewhere_is_out_of_a_sites_reach() {
    let Some(w) = world().await else { return };
    let ward = Uuid::new_v4();
    let t = w.admin.tenant;
    w.db.bootstrap_member(t, ActorId(ward), w.near, "referent", &[])
        .await;
    let body =
        json!({ "site_id": w.near, "first_name": "Ward", "last_name": "Field", "kind": "staff" });
    let rec = w.made(PEOPLE, body).await;
    w.db.exec(&format!(
        "UPDATE individuals SET actor_id = '{ward}' WHERE tenant_id = '{}' AND id = '{rec}'",
        t.0
    ))
    .await;
    for (follows, ok) in [(false, true), (true, false)] {
        if follows {
            w.db.exec(&format!(
                "UPDATE individuals SET managed_by = '{rec}' WHERE tenant_id = '{}' AND id = '{}'",
                t.0, w.ids[4]
            ))
            .await;
        }
        let body = json!({ "actor_id": Uuid::new_v4(), "org_unit_id": w.near, "role": "parent", "children": [ward] });
        let (st, j) = w.call("POST", SEATS, &w.staff[0], Some(body)).await;
        assert_eq!(st == StatusCode::CREATED, ok, "WHO FOLLOWS: {st} {j}");
    }
}

/// `managed` reaches the pairs someone follows (their referent) at any site, on every path, and only to read them; the
/// other scopes reach no pair, and a list without it none beyond what the role reads anyway.
#[tokio::test]
async fn managed_reaches_the_pairs_someone_follows() {
    let Some(w) = world().await else { return };
    let t = w.admin.tenant.0;
    let kind = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO service_types (tenant_id, id, name, status) VALUES ('{t}', '{kind}', 'Tutoring', 'active')"
    ))
    .await;
    // Who a session at their own site is planned for: a tutor and a pupil who are not the pair's.
    let [tutor, pupil] = [(); 2].map(|_| Uuid::new_v4());
    for (id, role) in [(tutor, "tutor"), (pupil, "learner")] {
        w.db.bootstrap_member(w.admin.tenant, ActorId(id), w.near, role, &[])
            .await;
    }
    let period = json!({ "org_unit_id": w.near, "kind": "school_year", "name": "2026-2027",
        "starts_on": "2026-09-01", "ends_on": "2027-06-30", "time_zone": "Europe/Paris", "closed_days": [] });
    let period = w.made("/v1/periods", period).await;
    for i in [0, 1] {
        let [followed, other] = [(); 2].map(|_| Uuid::now_v7());
        // Both at the other site, where the staff records are; the referent of the second is nobody they know.
        for (id, referent) in [(followed, "s.actor_id"), (other, "gen_random_uuid()")] {
            w.db.exec(&format!(
                "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, \
                   referent_id, starts_on, status, delivery_mode) \
                 SELECT s.tenant_id, '{id}', s.site_id, 'Pair', '{kind}', gen_random_uuid(), gen_random_uuid(), \
                   {referent}, '2026-12-01', 'active', 'in_person' \
                 FROM individuals s WHERE s.tenant_id = '{t}' AND s.id = '{}'",
                w.records[i]
            ))
            .await;
        }
        let (role, tok) = (ROLES[i], &w.staff[i]);
        for (scope, sees) in [
            ("site", false),
            ("programmes", false),
            ("departments", false),
            ("managed", true),
        ] {
            w.set(json!([format!("{role}:{scope}")])).await;
            let why = format!("{role}:{scope}");
            let (st, j) = w.call("GET", PAIRS, tok, None).await;
            assert_eq!(st, StatusCode::OK, "{why}: {j}");
            let listed = j["items"].as_array().unwrap();
            let ids: Vec<&str> = listed.iter().map(|r| r["id"].as_str().unwrap()).collect();
            let want = if sees {
                vec![followed.to_string()]
            } else {
                vec![]
            };
            assert_eq!(ids, want, "THE PAIRS: {why} <{}>", ids.len());
            let (_, j) = w.call("GET", &format!("{PAIRS}/count"), tok, None).await;
            assert_eq!(j["total"], json!(want.len()), "THE PAIRS' COUNT: {why}");
            let (st, csv) = w
                .raw("GET", &format!("{PAIRS}/export.csv"), tok, None)
                .await;
            for (id, seen) in [(followed, sees), (other, false)] {
                if st == StatusCode::OK {
                    assert_eq!(
                        csv.contains(&id.to_string()),
                        seen,
                        "THE PAIRS' EXPORT: {why}"
                    );
                }
                let (st, j) = w.call("GET", &format!("{PAIRS}/{id}"), tok, None).await;
                assert_eq!(st == StatusCode::OK, seen, "THE PAIR: {why}: {j}");
            }
        }
        // Followed, not managed: the pair is read, never changed.
        let path = format!("{PAIRS}/{followed}");
        let (_, j) = w.call("GET", &path, tok, None).await;
        let body = json!({ "title": "Mine", "version": j["version"] });
        let (st, j) = w.call("PATCH", &path, tok, Some(body)).await;
        assert!(st.is_client_error(), "A PAIR IS CHANGED: {role}: {st} {j}");
        // Nor planned on: no session and no series of their own site hangs on it.
        let session = json!({ "site_id": w.near, "provider_id": tutor, "beneficiary_id": pupil, "title": "Maths",
            "starts_at": "2027-02-01T09:00:00Z", "ends_at": "2027-02-01T10:00:00Z" });
        let series = json!({ "site_id": w.near, "provider_id": tutor, "beneficiary_id": pupil, "title": "Maths",
            "period_id": period, "starts_at": "2027-01-04T16:00:00Z", "time_zone": "Europe/Paris",
            "rrule": "FREQ=WEEKLY;BYDAY=MO", "duration_minutes": 60, "until_on": "2027-01-31" });
        for (path, body) in [("/v1/occurrences", session), ("/v1/series", series)] {
            let mut on = body.clone();
            on["engagement_id"] = json!(followed);
            let (st, j) = w.call("POST", path, tok, Some(on)).await;
            assert!(
                st.is_client_error(),
                "PLANNED ON A PAIR ONLY READ: {role}: {path}: {st} {j}"
            );
            if role == "coordinator" {
                assert_eq!(j["code"], json!("field.ref_not_found"), "{path}: {j}");
                let (st, j) = w.call("POST", path, tok, Some(body)).await;
                assert_eq!(st, StatusCode::CREATED, "{path} without the pair: {j}");
            }
        }
        // The series' own line, without the sessions it would generate (they ask the same).
        if role == "coordinator" {
            let id = w.staff_id(i).await;
            let at = Value::Time("2027-01-04T16:00:00Z".parse().unwrap());
            let last = Value::Time("2027-01-31T22:00:00Z".parse().unwrap());
            let row: Record = [
                ("site_id", w.near),
                ("provider_id", tutor),
                ("beneficiary_id", pupil),
                ("period_id", period.parse().unwrap()),
                ("engagement_id", followed),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_string(), Value::Uuid(v)))
            .chain(
                [
                    ("title", "Maths"),
                    ("time_zone", "Europe/Paris"),
                    ("rrule", "FREQ=WEEKLY;BYDAY=MO"),
                ]
                .map(|(k, v)| (k.to_string(), Value::Text(v.into()))),
            )
            .chain([
                ("starts_at".to_string(), at),
                ("horizon_end".to_string(), last),
                ("duration_minutes".to_string(), Value::Int(60)),
            ])
            .collect();
            let ctx = RequestCtx::user(w.admin.tenant, ActorId(id));
            let made = Records::create(w.s.kernel.as_ref(), &ctx, "series", row).await;
            assert!(
                format!("{made:?}").contains("field.ref_not_found"),
                "A SERIES ROW ON A PAIR ONLY READ: {made:?}"
            );
        }
    }
}
