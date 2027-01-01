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
    db.bootstrap_admin(tenant, ActorId(admin), net, &[net])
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

/// Someone archived no longer holds their contacts: another person takes them. Whoever comes back answers for them again,
/// and is refused while someone else holds them. The agency says at which statuses, or at none.
#[tokio::test]
async fn who_left_holds_no_contact() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let both = json!({ "email": MAIL, "phone": PHONE });
    let (st, j) = w.make(&m, 0, "tutor", both.clone()).await;
    let gone = kept(st, &j, "the first");
    let at = async |status: &str| {
        w.patch("individual", &gone, json!({ "status": status }))
            .await
    };
    let (st, j) = at("suspended").await;
    kept(st, &j, "suspended");
    let (st, j) = w.make(&m, 0, "tutor", both.clone()).await;
    taken(st, &j, "email", "someone suspended still holds them");
    let (st, j) = at("archived").await;
    kept(st, &j, "archived");
    let (st, j) = w.make(&m, 0, "tutor", both).await;
    assert_eq!(st, StatusCode::CREATED, "WHO LEFT STILL HOLDS THEM: {j}");
    let next = kept(st, &j, "the next one");
    // Archived, they hold nothing, so an edit of their record asks nothing.
    let (st, j) = w
        .patch("individual", &gone, json!({ "phone": "+33600000001" }))
        .await;
    assert_eq!(st, StatusCode::OK, "ASKED OF WHO LEFT: {j}");
    let (st, j) = at("active").await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::CONFLICT, &json!("individual.contact_taken")),
        "BACK WITH SOMEONE ELSE'S CONTACTS: {j}"
    );
    // With contacts of their own in the same write, or once the other gives them up.
    let own = json!({ "status": "active", "email": "back@example.test", "phone": "+33600000008" });
    let (st, j) = w.patch("individual", &gone, own).await;
    kept(st, &j, "back with their own");
    // An agency that frees none, and one that frees earlier.
    let (st, j) = w
        .patch("individual", &next, json!({ "status": "archived" }))
        .await;
    kept(st, &j, "archived too");
    let again = async || w.make(&m, 0, "tutor", json!({ "email": MAIL })).await;
    w.set("person.contacts_free_when", json!([])).await;
    let (st, j) = again().await;
    taken(st, &j, "email", "FREED WHERE THE AGENCY FREES NONE");
    w.set(
        "person.contacts_free_when",
        json!(["archived", "suspended"]),
    )
    .await;
    let (st, j) = again().await;
    let third = kept(st, &j, "freed once archived");
    let (st, j) = w
        .patch("individual", &third, json!({ "status": "suspended" }))
        .await;
    kept(st, &j, "suspended");
    let (st, j) = again().await;
    kept(st, &j, "freed once suspended");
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
    // As the pack ships, a remote coordinator reads the contacts: they are refused one they read on somebody else.
    let phone = "+33600000023";
    let (st, j) = w
        .make(&w.manager, 0, "tutor", json!({ "phone": phone }))
        .await;
    let holder = kept(st, &j, "the holder");
    let me = Uuid::new_v4();
    let (st, j) = w.linked("staff", "remote_coordinator", me, json!({})).await;
    let id = kept(st, &j, "a remote coordinator");
    let tok = w.s.auth.issue(w.tenant, ActorId(me), 3600).unwrap();
    let path = format!("/v1/records/individual/{holder}");
    let (_, seen) = w.call("GET", &path, &tok, None).await;
    assert_eq!(seen["phone"], json!(phone), "{seen}");
    let path = format!("/v1/records/individual/{id}");
    let body = json!({ "phone": phone, "version": j["version"] });
    let (st, j) = w.call("PATCH", &path, &tok, Some(body)).await;
    taken(st, &j, "phone", "a contact they read on somebody else");
    // An agency that keeps contacts to the site.
    w.set(
        "people.read_scopes",
        json!(["coordinator:site", "remote_coordinator:agency"]),
    )
    .await;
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
    // Someone who reads only their own records: their other one is nobody else's.
    let (me, own) = (Uuid::new_v4(), "+33600000024");
    let (st, one) = w.linked("tutor", "tutor", me, json!({})).await;
    let id = kept(st, &one, "a tutor");
    let (st, j) = w
        .linked("tutor", "tutor", me, json!({ "phone": own }))
        .await;
    kept(st, &j, "a second record of theirs");
    let tok = w.s.auth.issue(w.tenant, ActorId(me), 3600).unwrap();
    let path = format!("/v1/records/individual/{id}");
    let body = json!({ "phone": own, "version": one["version"] });
    let (st, j) = w.call("PATCH", &path, &tok, Some(body)).await;
    kept(st, &j, "their own other record");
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

impl W {
    /// A tutor of the first site (or of `site`) with a sign-in of their own: the record and the token.
    async fn tutor(&self, site: usize, more: J) -> (String, String) {
        let me = Uuid::new_v4();
        self._db
            .bootstrap_member(self.tenant, ActorId(me), self.sites[site], "tutor", &[])
            .await;
        let mut more = more;
        more["actor_id"] = json!(me);
        let (st, j) = self.make(&self.manager, site, "tutor", more).await;
        let tok = self.s.auth.issue(self.tenant, ActorId(me), 3600).unwrap();
        (kept(st, &j, "a tutor with a sign-in"), tok)
    }
    async fn send(&self, id: &str, tok: &str, field: &str) -> (StatusCode, J) {
        let path = format!("/v1/records/individual/{id}/contact-code");
        self.call("POST", &path, tok, Some(json!({ "field": field })))
            .await
    }
    async fn check(&self, id: &str, tok: &str, field: &str, code: &str) -> (StatusCode, J) {
        let path = format!("/v1/records/individual/{id}/contact-code/check");
        let body = json!({ "field": field, "code": code });
        self.call("POST", &path, tok, Some(body)).await
    }
    /// Asks for a code and reads it where it was sent.
    async fn code(&self, id: &str, tok: &str, field: &str, to: &str) -> String {
        let before = self.s.channels.captured(self.tenant).len();
        let (st, j) = self.send(id, tok, field).await;
        assert_eq!((st, j), (StatusCode::OK, json!({})), "CODE SENT: to {to}");
        let sent = self.s.channels.captured(self.tenant);
        assert_eq!(sent.len(), before + 1, "one message");
        let m = sent.last().unwrap();
        assert_eq!(m.address.as_deref(), Some(to));
        m.params["code"].as_str().unwrap().to_string()
    }
    async fn proven(&self, id: &str, field: &str) -> bool {
        let path = format!("/v1/records/individual/{id}");
        let (st, j) = self.call("GET", &path, &self.manager, None).await;
        assert_eq!(st, StatusCode::OK);
        let at = j.get(format!("{field}_proven_at"));
        !at.expect("the record says it").is_null()
    }
}

/// Another code than this one.
fn wrong(code: &str) -> String {
    let last = if code.ends_with('0') { "1" } else { "0" };
    format!("{}{last}", &code[..code.len() - 1])
}

fn no_code(st: StatusCode, j: &J, what: &str) {
    assert!(
        st.is_client_error() && j["code"] == "identity.code_invalid",
        "CODE REFUSED: {what}: {st} {j}"
    );
}

/// A contact counts once a code sent to it comes back, for the record's own person only, and until it changes.
#[tokio::test]
async fn a_contact_counts_once_its_person_proves_it() {
    let Some(w) = world().await else { return };
    let both = json!({ "email": MAIL, "phone": PHONE });
    let (id, tok) = w.tutor(0, both).await;
    assert!(!w.proven(&id, "email").await, "not at first");
    let code = w.code(&id, &tok, "email", MAIL).await;
    assert_eq!(code.len(), 6);
    let (st, j) = w.check(&id, &tok, "email", &wrong(&code)).await;
    no_code(st, &j, "a wrong one");
    let (st, j) = w.check(&id, &tok, "phone", &code).await;
    no_code(st, &j, "for the other contact");
    assert!(!w.proven(&id, "email").await, "WRONG CODE: proved");
    let (st, j) = w.check(&id, &tok, "email", &code).await;
    assert_eq!((st, j), (StatusCode::OK, json!({})));
    assert!(w.proven(&id, "email").await, "the right one proves it");
    assert!(!w.proven(&id, "phone").await, "and that one only");
    let (st, j) = w.check(&id, &tok, "email", &code).await;
    no_code(st, &j, "used twice");
    // A number written with 00 is reached at its +, and an edit of something else keeps the proof.
    let (st, j) = w
        .patch("individual", &id, json!({ "phone": "0033600000001" }))
        .await;
    kept(st, &j, "the same number");
    let code = w.code(&id, &tok, "phone", "+33600000001").await;
    let (st, _) = w.check(&id, &tok, "phone", &code).await;
    assert_eq!(st, StatusCode::OK);
    assert!(w.proven(&id, "email").await && w.proven(&id, "phone").await);
    // A change ends it, whoever makes it, and a code sent before is for the contact of before.
    let code = w.code(&id, &tok, "email", MAIL).await;
    let new = json!({ "email": "new@example.test" });
    let (st, j) = w.patch("individual", &id, new).await;
    kept(st, &j, "a new address");
    assert!(!w.proven(&id, "email").await, "CHANGED: still proved");
    assert!(w.proven(&id, "phone").await, "the phone did not change");
    let (st, j) = w.check(&id, &tok, "email", &code).await;
    no_code(st, &j, "CHANGED: a code of the old address");
    // Nobody types a proof.
    let now = json!({ "email_proven_at": "2026-12-24T10:00:00Z" });
    let (st, j) = w.patch("individual", &id, now).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "TYPED: {j}");
}

/// Whoever comes back proves their contacts again, taken meanwhile or not; and a contact that someone archived had
/// proved is another's to prove.
#[tokio::test]
async fn who_comes_back_proves_their_contacts_again() {
    let Some(w) = world().await else { return };
    let (id, tok) = w.tutor(0, json!({ "email": MAIL })).await;
    let code = w.code(&id, &tok, "email", MAIL).await;
    let (st, _) = w.check(&id, &tok, "email", &code).await;
    assert_eq!(st, StatusCode::OK);
    let at = async |id: &str, status: &str| {
        let (st, j) = w.patch("individual", id, json!({ "status": status })).await;
        kept(st, &j, status);
    };
    at(&id, "suspended").await;
    at(&id, "active").await;
    assert!(w.proven(&id, "email").await, "THEY NEVER LEFT");
    at(&id, "archived").await;
    assert!(w.proven(&id, "email").await, "what they proved is kept");
    let edit = json!({ "last_name": "Moved" });
    let (st, j) = w.patch("individual", &id, edit).await;
    kept(st, &j, "an edit");
    assert!(w.proven(&id, "email").await, "AN EDIT ENDED A PROOF");
    let freed = json!(["archived", "suspended"]);
    w.set("person.contacts_free_when", freed).await;
    at(&id, "suspended").await;
    assert!(w.proven(&id, "email").await, "STILL AWAY: PROOF ENDED");
    at(&id, "archived").await;
    let (other, other_tok) = w.tutor(1, json!({ "email": MAIL })).await;
    let code = w.code(&other, &other_tok, "email", MAIL).await;
    let (st, j) = w.check(&other, &other_tok, "email", &code).await;
    assert_eq!(st, StatusCode::OK, "PROVED BY SOMEONE WHO LEFT: {j}");
    let free = json!({ "email": "other@example.test" });
    let (st, j) = w.patch("individual", &other, free).await;
    kept(st, &j, "given up");
    at(&id, "active").await;
    assert!(!w.proven(&id, "email").await, "BACK: still proved");
}

/// A proof is the account's: a record taken from it, or given to another, has its contacts to prove again.
#[tokio::test]
async fn a_record_given_to_another_account_keeps_no_proof() {
    let Some(w) = world().await else { return };
    let other = Uuid::new_v4();
    w._db
        .bootstrap_member(w.tenant, ActorId(other), w.sites[0], "tutor", &[])
        .await;
    for (to, who, mail) in [
        (J::Null, "nobody", "one@example.test"),
        (json!(other), "someone else", "two@example.test"),
    ] {
        let (id, tok) = w.tutor(0, json!({ "email": mail })).await;
        let code = w.code(&id, &tok, "email", mail).await;
        let (st, j) = w.check(&id, &tok, "email", &code).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert!(w.proven(&id, "email").await, "proved by its person");
        let (st, j) = w.patch("individual", &id, json!({ "actor_id": to })).await;
        kept(st, &j, "a new account");
        assert!(
            !w.proven(&id, "email").await,
            "NEW ACCOUNT: still proved, now {who}"
        );
    }
}

/// Nobody proves a contact for someone else: not staff who may edit it, not a stranger, not another agency.
#[tokio::test]
async fn only_the_person_proves_their_contact() {
    let Some(w) = world().await else { return };
    let (id, tok) = w.tutor(0, json!({ "email": MAIL })).await;
    let (_, stranger) = w.tutor(1, json!({})).await;
    let code = w.code(&id, &tok, "email", MAIL).await;
    let sent = w.s.channels.captured(w.tenant).len();
    for (who, tok, want) in [
        ("their manager", &w.manager, StatusCode::FORBIDDEN),
        ("their coordinator", &w.coordinator, StatusCode::FORBIDDEN),
        ("a tutor elsewhere", &stranger, StatusCode::NOT_FOUND),
        ("another agency", &w.other_manager, StatusCode::NOT_FOUND),
    ] {
        let (st, j) = w.send(&id, tok, "email").await;
        assert_eq!(st, want, "SOMEONE ELSE: {who} asks: {j}");
        let (st, j) = w.check(&id, tok, "email", &code).await;
        assert_eq!(st, want, "SOMEONE ELSE: {who} answers: {j}");
    }
    assert_eq!(w.s.channels.captured(w.tenant).len(), sent, "nothing sent");
    assert!(!w.proven(&id, "email").await);
    for field in ["last_name", "nosuch"] {
        let (st, j) = w.send(&id, &tok, field).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{field}: {j}");
    }
    let (st, j) = w.send(&id, &tok, "phone").await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("identity.code_address_invalid")
        ),
        "no phone to reach"
    );
}

/// Two hold one contact and do not see each other: the first to prove it has it, and the other gets the answer of a
/// wrong code, so nothing says that someone holds it. Where the agency does not keep it to one person, both prove it.
#[tokio::test]
async fn a_contact_proved_by_someone_hidden_is_not_proved_again() {
    let Some(w) = world().await else { return };
    w.set("person.unique_contacts", json!([])).await;
    let (far, far_tok) = w.tutor(1, json!({ "email": MAIL })).await;
    let (id, tok) = w.tutor(0, json!({ "email": MAIL })).await;
    w.set("person.unique_contacts", json!(["email", "phone"]))
        .await;
    let mine = w.code(&id, &tok, "email", MAIL).await;
    let theirs = w.code(&far, &far_tok, "email", MAIL).await;
    if mine != theirs {
        let (st, j) = w.check(&id, &tok, "email", &theirs).await;
        no_code(st, &j, "a code of another record");
    }
    let (st, j) = w.check(&far, &far_tok, "email", &theirs).await;
    assert_eq!(st, StatusCode::OK, "held unproved elsewhere: {j}");
    let bad = w.check(&id, &tok, "email", &wrong(&mine)).await;
    let good = w.check(&id, &tok, "email", &mine).await;
    assert_eq!(good, bad, "HIDDEN PROOF: told apart from a wrong code");
    no_code(good.0, &good.1, "HIDDEN PROOF");
    assert!(!w.proven(&id, "email").await, "HIDDEN PROOF: proved twice");
    assert!(w.proven(&far, "email").await);
    w.set("person.unique_contacts", json!([])).await;
    let mine = w.code(&id, &tok, "email", MAIL).await;
    let (st, j) = w.check(&id, &tok, "email", &mine).await;
    assert_eq!(st, StatusCode::OK, "not kept to one person: {j}");
}

/// A parent and their child both prove the address they share.
#[tokio::test]
async fn a_family_proves_a_shared_contact() {
    let Some(w) = world().await else { return };
    let [parent, child] = [(); 2].map(|()| Uuid::new_v4());
    w._db
        .add_guardian(w.tenant, ActorId(parent), w.sites[0], &[child])
        .await;
    for kinds in ["pupil", "family"] {
        let key = format!("people.create_{kinds}_roles");
        w.set(&key, json!(["manager", "coordinator"])).await;
    }
    for (kind, role, actor) in [
        ("learner", "learner", child),
        ("guardian", "parent", parent),
    ] {
        let (st, j) = w.linked(kind, role, actor, json!({ "email": MAIL })).await;
        let id = kept(st, &j, role);
        let tok = w.s.auth.issue(w.tenant, ActorId(actor), 3600).unwrap();
        let code = w.code(&id, &tok, "email", MAIL).await;
        let (st, j) = w.check(&id, &tok, "email", &code).await;
        assert_eq!(st, StatusCode::OK, "FAMILY PROOF: {role}: {j}");
    }
}

/// One record asks for a few codes an hour, whatever addresses it holds in turn.
#[tokio::test]
async fn a_record_does_not_write_to_many_addresses() {
    let Some(w) = world().await else { return };
    w.set("identity.code_sends_per_hour", json!(2)).await;
    w.set("identity.code_digits", json!(8)).await;
    let (id, tok) = w.tutor(0, json!({ "phone": "+33600000030" })).await;
    let code = w.code(&id, &tok, "phone", "+33600000030").await;
    assert_eq!(code.len(), 8, "as long as the agency says");
    for (phone, ok) in [("+33600000031", true), ("+33600000032", false)] {
        let (st, j) = w.patch("individual", &id, json!({ "phone": phone })).await;
        kept(st, &j, "a new number");
        let (st, j) = w.send(&id, &tok, "phone").await;
        assert_eq!(st == StatusCode::OK, ok, "MANY ADDRESSES: {phone}: {j}");
        if !ok {
            assert_eq!(j["code"], "identity.code_limit");
        }
    }
}

/// Two prove one contact at the same moment: one of them has it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_proofs_at_once_do_not_both_pass() {
    let Some(w) = world().await else { return };
    for round in 0..4 {
        let mail = format!("both{round}@example.test");
        w.set("person.unique_contacts", json!([])).await;
        let (one, one_tok) = w.tutor(1, json!({ "email": mail })).await;
        let (two, two_tok) = w.tutor(0, json!({ "email": mail })).await;
        w.set("person.unique_contacts", json!(["email"])).await;
        let a = w.code(&one, &one_tok, "email", &mail).await;
        let b = w.code(&two, &two_tok, "email", &mail).await;
        let (x, y) = tokio::join!(
            w.check(&one, &one_tok, "email", &a),
            w.check(&two, &two_tok, "email", &b)
        );
        let ok = [x.0, y.0].iter().filter(|s| **s == StatusCode::OK).count();
        assert_eq!(ok, 1, "PROOF RACE: round {round}: {x:?} {y:?}");
    }
}
