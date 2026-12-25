//! One contact, one person (k-contact-unique, blueprint `unique_contacts`), over HTTP on a real database: a contact the
//! writer sees on someone else is refused; one held by someone they do not see is kept, with the answer a free one gets;
//! a parent and their children share; another agency's people never count; the agency says which contacts are unique.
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

struct W {
    s: Shared,
    _db: TestDb,
    tenant: TenantId,
    /// Sites under one network; the coordinator manages the first only.
    sites: Vec<Uuid>,
    manager: String,
    /// Coordinates the first site only.
    coordinator: String,
    /// Sets the agency's settings.
    admin: RequestCtx,
    /// Another agency's manager and site.
    other_manager: String,
    other_site: Uuid,
}

async fn world() -> Option<W> {
    let man = manifest::tutoring();
    let db = TestDb::new().await?;
    let (tenant, other) = (TenantId(Uuid::new_v4()), TenantId(Uuid::new_v4()));
    let net = Uuid::new_v4();
    let sites: Vec<Uuid> = (0..4).map(|_| Uuid::new_v4()).collect();
    db.add_tenant(tenant, true).await;
    let mut org = vec![(net, None, "Network")];
    for (site, name) in sites.iter().zip(["North", "South", "East", "West"]) {
        org.push((*site, Some(net), name));
    }
    db.add_org_named(tenant, &org).await;
    let [m, c, om, admin] = [(); 4].map(|()| Uuid::new_v4());
    db.bootstrap_member(tenant, ActorId(m), net, "manager", &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(c), sites[0], "coordinator", &[sites[0]])
        .await;
    db.bootstrap_member(tenant, ActorId(admin), net, "coordinator", &[net])
        .await;
    db.add_tenant(other, true).await;
    let other_site = Uuid::new_v4();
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
    let token = |t, a| s.auth.issue(t, ActorId(a), 3600).unwrap();
    let manager = token(tenant, m);
    let other_manager = token(other, om);
    let coordinator = token(tenant, c);
    Some(W {
        s,
        _db: db,
        tenant,
        sites,
        manager,
        coordinator,
        admin: RequestCtx::user(tenant, ActorId(admin)),
        other_manager,
        other_site,
    })
}

impl W {
    async fn call(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (StatusCode, J) {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .header("content-type", "application/json")
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        let res = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }
    async fn patch(&self, entity: &str, id: &str, mut body: J) -> (StatusCode, J) {
        let path = format!("/v1/records/{entity}/{id}");
        let (_, cur) = self.call("GET", &path, &self.manager, None).await;
        body["version"] = cur["version"].clone();
        self.call("PATCH", &path, &self.manager, Some(body)).await
    }
    async fn set(&self, key: &str, v: J) {
        let k = &self.s.kernel;
        k.set_tenant_setting(&self.admin, key, v).await.unwrap();
    }
    /// Creates a person at `site`; the whole answer.
    async fn make(&self, tok: &str, site: usize, kind: &str, more: J) -> (StatusCode, J) {
        let mut body = json!({ "site_id": self.sites[site], "first_name": "Tia", "last_name": "Field", "kind": kind });
        body.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        self.call("POST", "/v1/records/individual", tok, Some(body))
            .await
    }
    /// A person linked to a sign-in with `role` at the first site, by its coordinator (who sees family links).
    async fn linked(&self, kind: &str, role: &str, actor: Uuid, more: J) -> (StatusCode, J) {
        if role != "parent" {
            self._db
                .bootstrap_member(self.tenant, ActorId(actor), self.sites[0], role, &[])
                .await;
        }
        let mut more = more;
        more["actor_id"] = json!(actor);
        self.make(&self.coordinator, 0, kind, more).await
    }
}

fn taken(st: StatusCode, j: &J, field: &str, what: &str) {
    assert_eq!(
        (st, &j["code"], &j["params"]["field"]),
        (
            StatusCode::CONFLICT,
            &json!("individual.contact_taken"),
            &json!(field)
        ),
        "CONTACT TAKEN: {what}: {j}"
    );
}

fn kept(st: StatusCode, j: &J, what: &str) -> String {
    assert!(st.is_success(), "CONTACT KEPT: {what}: {st} {j}");
    j["id"].as_str().unwrap().to_string()
}

const MAIL: &str = "mia@example.test";
const PHONE: &str = "+33 6 00 00 00 01";

/// Someone the writer sees holds it: refused on a create and on a change, however it is written, naming each field.
#[tokio::test]
async fn a_contact_the_writer_sees_on_someone_is_refused() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let both = json!({ "email": MAIL, "phone": PHONE });
    let (st, j) = w.make(&m, 1, "tutor", both).await;
    let holder = kept(st, &j, "the first");
    for (field, v) in [
        ("email", MAIL),
        ("email", " MIA@Example.test"),
        ("phone", PHONE),
        ("phone", "+33.600-00 00(01)"),
        ("phone", "0033600000001"),
    ] {
        let (st, j) = w.make(&m, 0, "tutor", json!({ field: v })).await;
        // A format may refuse the padded address first; it is never stored either way.
        if v.starts_with(' ') && st == StatusCode::UNPROCESSABLE_ENTITY {
            continue;
        }
        taken(st, &j, field, v);
    }
    let (st, j) = w
        .make(&m, 0, "tutor", json!({ "phone": "+33600000002" }))
        .await;
    let id = kept(st, &j, "a free one");
    let (st, j) = w
        .patch("individual", &id, json!({ "email": "MIA@EXAMPLE.TEST" }))
        .await;
    taken(st, &j, "email", "a change");
    let (st, j) = w
        .patch(
            "individual",
            &holder,
            json!({ "phone": "+33600000001", "email": "Mia@example.test" }),
        )
        .await;
    kept(st, &j, "the holder writes it another way");
}

/// Held by someone the writer does not see: kept, and the answer is the one a free contact gets, field by field.
#[tokio::test]
async fn a_contact_of_someone_hidden_is_kept_and_not_told() {
    let Some(w) = world().await else { return };
    let roles = json!(["manager", "coordinator"]);
    w.set("people.create_teaching_roles", roles).await;
    let given = json!({ "email": MAIL, "phone": PHONE });
    let (st, j) = w.make(&w.manager, 1, "tutor", given.clone()).await;
    let far = kept(st, &j, "at the other site");
    let c = w.coordinator.clone();
    let path = format!("/v1/records/individual/{far}");
    let (st, _) = w.call("GET", &path, &c, None).await;
    assert_eq!(
        st,
        StatusCode::NOT_FOUND,
        "the coordinator does not see them"
    );
    let blank = |mut j: J| {
        for k in ["id", "email", "phone", "created_at", "updated_at"] {
            j[k] = J::Null;
        }
        j
    };
    let free = json!({ "email": "free@example.test", "phone": "+33600000009" });
    let (free_st, free) = w.make(&c, 0, "tutor", free).await;
    let (st, j) = w.make(&c, 0, "tutor", given).await;
    assert_eq!(
        (st, blank(j.clone())),
        (free_st, blank(free.clone())),
        "HIDDEN HOLDER: told apart on a create"
    );
    assert_eq!((st, &j["email"]), (StatusCode::CREATED, &json!(MAIL)));
    // The same on a change, on a contact the coordinator's own site does not hold yet.
    let (st2, k) = w
        .make(
            &w.manager,
            1,
            "tutor",
            json!({ "email": "zoe@example.test" }),
        )
        .await;
    kept(st2, &k, "a second one at the other site");
    let path = format!("/v1/records/individual/{}", free["id"].as_str().unwrap());
    let mut seen = vec![];
    for mail in ["zoe@example.test", "nobody@example.test"] {
        let (_, cur) = w.call("GET", &path, &c, None).await;
        let body = json!({ "email": mail, "version": cur["version"] });
        let (st, mut j) = w.call("PATCH", &path, &c, Some(body)).await;
        j["version"] = J::Null;
        seen.push((st, blank(j)));
    }
    assert_eq!(seen[0], seen[1], "HIDDEN HOLDER: told apart on a change");
    assert_eq!(seen[0].0, StatusCode::OK);
    // Who sees both people is refused.
    let (st, j) = w
        .make(&w.manager, 2, "tutor", json!({ "email": MAIL }))
        .await;
    taken(st, &j, "email", "the manager sees them");
}

/// A person who changes their own phone learns nothing of who holds the new one: a tutor, who does not see them, and
/// a remote coordinator, who sees them in the directory but not their contacts.
#[tokio::test]
async fn a_person_changing_their_own_phone_is_told_nothing() {
    let Some(w) = world().await else { return };
    let roles = json!(["manager", "coordinator"]);
    w.set("people.create_teaching_roles", roles.clone()).await;
    w.set("people.create_staff_roles", roles).await;
    for (kind, role, phone, sees) in [
        ("tutor", "tutor", "+33600000021", false),
        ("staff", "remote_coordinator", "+33600000022", true),
    ] {
        let (st, j) = w
            .make(&w.manager, 0, "tutor", json!({ "phone": phone }))
            .await;
        let holder = kept(st, &j, "the holder, of the same site");
        let me = Uuid::new_v4();
        let (st, j) = w.linked(kind, role, me, json!({})).await;
        let id = kept(st, &j, role);
        let tok = w.s.auth.issue(w.tenant, ActorId(me), 3600).unwrap();
        let path = format!("/v1/records/individual/{holder}");
        let (st, seen) = w.call("GET", &path, &tok, None).await;
        assert_eq!(st == StatusCode::OK, sees, "{role}: {seen}");
        assert_eq!(seen["phone"], J::Null, "{role} does not read the contact");
        let path = format!("/v1/records/individual/{id}");
        let body = json!({ "phone": phone, "version": j["version"] });
        let (st, j) = w.call("PATCH", &path, &tok, Some(body)).await;
        assert_eq!(
            (st, &j["phone"]),
            (StatusCode::OK, &json!(phone)),
            "OWN PHONE: {role}: {j}"
        );
    }
}

/// Another agency's people are neither found nor hinted at.
#[tokio::test]
async fn another_agencys_people_never_count() {
    let Some(w) = world().await else { return };
    let mut body = json!({ "site_id": w.other_site, "first_name": "Tia", "last_name": "Field", "kind": "tutor", "email": MAIL });
    let path = "/v1/records/individual";
    let (st, j) = w
        .call("POST", path, &w.other_manager, Some(body.clone()))
        .await;
    kept(st, &j, "in the other agency");
    let (st, j) = w
        .make(&w.manager, 0, "tutor", json!({ "email": MAIL }))
        .await;
    kept(st, &j, "in this one");
    body["last_name"] = json!("Again");
    let (st, j) = w.call("POST", path, &w.other_manager, Some(body)).await;
    taken(st, &j, "email", "in its own agency it does");
}

/// A parent and their children share a contact, whoever has it first; a stranger does not.
#[tokio::test]
async fn a_family_shares_a_contact() {
    let Some(w) = world().await else { return };
    let [parent, one, two, alone, other] = [(); 5].map(|()| Uuid::new_v4());
    let site = w.sites[0];
    w._db
        .add_guardian(w.tenant, ActorId(parent), site, &[one, two])
        .await;
    w._db
        .add_guardian(w.tenant, ActorId(other), site, &[alone])
        .await;
    for kinds in ["pupil", "family"] {
        let key = format!("people.create_{kinds}_roles");
        w.set(&key, json!(["manager", "coordinator"])).await;
    }
    let mail = || json!({ "email": MAIL });
    let (st, j) = w.linked("learner", "learner", one, mail()).await;
    kept(st, &j, "FAMILY: a child first");
    let (st, j) = w.linked("learner", "learner", two, mail()).await;
    kept(st, &j, "FAMILY: a brother or sister");
    let (st, j) = w.linked("guardian", "parent", parent, mail()).await;
    kept(st, &j, "FAMILY: the parent");
    let (st, j) = w.linked("learner", "learner", alone, mail()).await;
    taken(st, &j, "email", "another family's child");
    let (st, j) = w.linked("guardian", "parent", other, mail()).await;
    taken(st, &j, "email", "another parent");
    let (st, j) = w.make(&w.manager, 0, "learner", mail()).await;
    taken(st, &j, "email", "a child linked to nobody");
}

/// A contact is shared as long as the record names the person the family shares with: taken from them, or given to
/// someone else, it is asked again. A record linked for the first time keeps a contact stored twice.
#[tokio::test]
async fn a_person_who_leaves_a_family_gives_up_its_contacts() {
    let Some(w) = world().await else { return };
    let [parent, child, other, mine] = [(); 4].map(|()| Uuid::new_v4());
    let site = w.sites[0];
    w._db
        .add_guardian(w.tenant, ActorId(parent), site, &[child])
        .await;
    w._db
        .add_guardian(w.tenant, ActorId(other), site, &[mine])
        .await;
    for kinds in ["pupil", "family"] {
        let key = format!("people.create_{kinds}_roles");
        w.set(&key, json!(["manager", "coordinator"])).await;
    }
    let mail = || json!({ "email": MAIL });
    let (st, j) = w.linked("learner", "learner", child, mail()).await;
    kept(st, &j, "LEFT FAMILY: the child");
    let (st, j) = w.linked("guardian", "parent", parent, mail()).await;
    let id = kept(st, &j, "LEFT FAMILY: their parent");
    for (to, who) in [
        (J::Null, "nobody"),
        (json!(other), "another family's parent"),
    ] {
        let (st, j) = w.patch("individual", &id, json!({ "actor_id": to })).await;
        taken(st, &j, "email", &format!("LEFT FAMILY: now {who}"));
    }
    let both = json!({ "actor_id": null, "email": "own@example.test" });
    let (st, j) = w.patch("individual", &id, both).await;
    kept(st, &j, "LEFT FAMILY: with a contact of their own");

    w.set("person.unique_contacts", json!([])).await;
    let (st, j) = w.make(&w.manager, 0, "guardian", mail()).await;
    let twice = kept(st, &j, "FIRST LINK: stored twice before the setting");
    w.set("person.unique_contacts", json!(["email", "phone"]))
        .await;
    let link = json!({ "actor_id": other });
    let (st, j) = w.patch("individual", &twice, link).await;
    kept(st, &j, "FIRST LINK: an account for them");
}

/// The agency says which contacts are unique, and what was stored before stays until it is changed.
#[tokio::test]
async fn the_agency_says_which_contacts_are_unique() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let both = json!({ "email": MAIL, "phone": PHONE });
    w.set("person.unique_contacts", json!([])).await;
    let mut ids = vec![];
    for _ in 0..2 {
        let (st, j) = w.make(&m, 0, "tutor", both.clone()).await;
        ids.push(kept(st, &j, "nothing is unique"));
    }
    w.set("person.unique_contacts", json!(["phone"])).await;
    let (st, j) = w.make(&m, 0, "tutor", json!({ "email": MAIL })).await;
    kept(st, &j, "only the phone is");
    let (st, j) = w.make(&m, 0, "tutor", json!({ "phone": PHONE })).await;
    taken(st, &j, "phone", "the phone is");
    let mut whole = both;
    whole["city"] = json!("Paris");
    let (st, j) = w.patch("individual", &ids[1], whole).await;
    kept(
        st,
        &j,
        "STORED: a duplicate from before, sent back unchanged",
    );
}

/// Two writers of one contact at the same moment: one of them has it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_at_once_do_not_both_pass() {
    let Some(w) = world().await else { return };
    for round in 0..6 {
        let given = json!({ "email": format!("race{round}@example.test") });
        let make = || w.make(&w.manager, 0, "tutor", given.clone());
        let all = tokio::join!(make(), make(), make(), make());
        let made = [all.0, all.1, all.2, all.3]
            .iter()
            .filter(|(st, _)| *st == StatusCode::CREATED)
            .count();
        assert_eq!(made, 1, "CONTACT RACE: round {round}");
    }
}
