//! Which roles create which kind of person (blueprint `create.by_role`, kernel `creators`), over HTTP on a real
//! database: the pack's lists at first, the agency's once it sets them; a listed role creates only where its own policies reach, and
//! nothing they do not permit; a change of kind and an import are held to the same lists; and the list's answer says
//! which kinds the caller creates.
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

const PEOPLE: &str = "/v1/records/individual";
const KINDS: [(&str, &str); 4] = [
    ("tutor", "people.create_teaching_roles"),
    ("learner", "people.create_pupil_roles"),
    ("guardian", "people.create_family_roles"),
    ("staff", "people.create_staff_roles"),
];

struct W {
    _db: TestDb,
    s: Shared,
    /// The coordinator manages `site` only.
    site: Uuid,
    site_b: Uuid,
    manager: String,
    coordinator: String,
    tutor: String,
    referent: String,
    /// Remote coordinator of `site`; the pack lets the role read the whole agency.
    remote: String,
    /// Tutor at `site`, coordinator of `site_b`.
    mixed: String,
    mixed_id: Uuid,
    tutor_id: Uuid,
    both_id: Uuid,
    /// Coordinator of `site` and manager of the agency.
    both: String,
    admin: RequestCtx,
    runner: String,
}

/// An agency that keeps adding people to its managers (and a pupil to their parent), whatever the pack starts with.
async fn world() -> Option<W> {
    let w = at_first().await?;
    for (kind, key) in KINDS {
        let also: &[&str] = if kind == "learner" { &["parent"] } else { &[] };
        w.list(key, json!([&["manager"], also].concat())).await;
    }
    Some(w)
}

/// The agency as the pack leaves it.
async fn at_first() -> Option<W> {
    let man = manifest::tutoring();
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    let [net, site, site_b] = [(); 3].map(|()| Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    db.add_org(
        tenant,
        &[(net, None), (site, Some(net)), (site_b, Some(net))],
    )
    .await;
    let [m, c, t, r, x, both, admin, runner, remote] = [(); 9].map(|()| Uuid::new_v4());
    for (id, unit, role, scope) in [
        (m, net, "manager", vec![net]),
        (c, site, "coordinator", vec![site]),
        (t, site, "tutor", vec![]),
        (r, site, "referent", vec![]),
        (remote, site, "remote_coordinator", vec![site]),
        (x, site, "tutor", vec![]),
        (x, site_b, "coordinator", vec![site_b]),
        (both, site, "coordinator", vec![site]),
        (both, net, "manager", vec![net]),
        (admin, net, "manager", vec![net]),
        (admin, net, "coordinator", vec![net]),
        (runner, net, "test_admin", vec![]),
    ] {
        db.bootstrap_member(tenant, ActorId(id), unit, role, &scope)
            .await;
    }
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s = Arc::new(AppState {
        // The widest rates: one person's writes in a row, and this file does not measure the limits.
        kernel: Arc::new(
            server::edge::widest_rates(man)
                .into_iter()
                .fold(db.kernel(clock.clone()), |k, (key, v)| {
                    k.with_platform_setting(key, v).unwrap()
                }),
        ),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let token = |a| s.auth.issue(tenant, ActorId(a), 3600).unwrap();
    let (manager, coordinator, tutor, referent) = (token(m), token(c), token(t), token(r));
    let both_id = both;
    let (both, runner, mixed, remote) = (token(both), token(runner), token(x), token(remote));
    Some(W {
        _db: db,
        s,
        site,
        site_b,
        manager,
        coordinator,
        tutor,
        referent,
        remote,
        mixed,
        mixed_id: x,
        tutor_id: t,
        both_id,
        both,
        admin: RequestCtx::user(tenant, ActorId(admin)),
        runner,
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
    fn person(&self, kind: &str, site: Uuid) -> J {
        json!({ "site_id": site, "first_name": "Tia", "last_name": "Stone", "kind": kind })
    }
    /// The manager gives `actor` a record of `kind` with the right to add pupils set to `on`
    /// (`access.person_rights`, k-tutor-creates-pupil): the record's id and version.
    async fn right(&self, actor: Uuid, kind: &str, on: bool) -> J {
        // A staff record goes where the person is staff: `mixed` coordinates at the second site.
        let site = if kind == "staff" {
            self.site_b
        } else {
            self.site
        };
        let mut body = self.person(kind, site);
        body["actor_id"] = json!(actor);
        body["adds_pupils"] = json!(on);
        let (st, j) = self.call("POST", PEOPLE, &self.manager, Some(body)).await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        j
    }
    async fn create(&self, tok: &str, kind: &str, site: Uuid) -> (StatusCode, J) {
        let body = self.person(kind, site);
        self.call("POST", PEOPLE, tok, Some(body)).await
    }
    async fn list(&self, key: &str, roles: J) {
        let k = &self.s.kernel;
        k.set_tenant_setting(&self.admin, key, roles).await.unwrap();
    }
    /// What the list tells `tok`: may they create, and which kinds.
    async fn offered(&self, tok: &str) -> (bool, J) {
        let (st, j) = self.call("GET", PEOPLE, tok, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        (
            j["can"]["create"].as_bool().unwrap(),
            j["creates"]["kind"].clone(),
        )
    }
}

/// Until an agency says otherwise, managers add anyone, coordinators tutors and pupils at their own sites, remote
/// coordinators also parents, of the people who take part at a distance alone; nobody else adds any.
#[tokio::test]
async fn who_adds_people_at_first() {
    let Some(w) = at_first().await else { return };
    // The right on their own record opens nothing while the agency's list leaves tutors out.
    w.right(w.tutor_id, "tutor", true).await;
    let far = async |kind: &str| {
        let mut body = w.person(kind, w.site);
        body["modes"] = json!(["remote"]);
        w.call("POST", PEOPLE, &w.remote, Some(body)).await
    };
    let ok = |yes: bool| {
        if yes {
            StatusCode::CREATED
        } else {
            StatusCode::FORBIDDEN
        }
    };
    for (kind, _) in KINDS {
        let (st, j) = w.create(&w.manager, kind, w.site).await;
        assert_eq!(st, StatusCode::CREATED, "{kind}: {j}");
        let theirs = ["tutor", "learner"].contains(&kind);
        let (st, j) = w.create(&w.coordinator, kind, w.site).await;
        assert_eq!(st, ok(theirs), "AT FIRST, A COORDINATOR, {kind}: {j}");
        let (st, j) = w.create(&w.coordinator, kind, w.site_b).await;
        assert!(st.is_client_error(), "BEYOND THEIR SITES, {kind}: {st} {j}");
        let (st, j) = far(kind).await;
        assert_eq!(
            st,
            ok(kind != "staff"),
            "AT FIRST, A REMOTE COORDINATOR, {kind}: {j}"
        );
        let (st, j) = w.create(&w.remote, kind, w.site).await;
        assert_eq!(
            st,
            StatusCode::FORBIDDEN,
            "NOT SAID TO BE AT A DISTANCE, {kind}: {j}"
        );
        for (who, tok) in [("A TUTOR", &w.tutor), ("A REFERENT", &w.referent)] {
            let (st, j) = w.create(tok, kind, w.site).await;
            assert_eq!(st, StatusCode::FORBIDDEN, "AT FIRST, {who}, {kind}: {j}");
        }
    }
    for (tok, kinds) in [
        (&w.manager, json!(["guardian", "learner", "staff", "tutor"])),
        (&w.coordinator, json!(["learner", "tutor"])),
        (&w.remote, json!(["guardian", "learner", "tutor"])),
    ] {
        assert_eq!(w.offered(tok).await, (true, kinds));
    }
    for tok in [&w.tutor, &w.referent] {
        assert_eq!(w.offered(tok).await, (false, json!([])));
    }
}

/// A listed role creates its kind and no other, and a role taken off the list creates it no more.
#[tokio::test]
async fn each_kind_has_its_own_roles() {
    let Some(w) = world().await else { return };
    for (listed, key) in KINDS {
        w.list(key, json!(["coordinator"])).await;
        for (kind, _) in KINDS {
            let want = if kind == listed {
                StatusCode::CREATED
            } else {
                StatusCode::FORBIDDEN
            };
            let (st, j) = w.create(&w.coordinator, kind, w.site).await;
            assert_eq!(st, want, "ITS OWN LIST {kind}, {listed} listed: {j}");
        }
        let (st, j) = w.create(&w.manager, listed, w.site).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "OFF THE LIST {listed}: {j}");
        assert_eq!(w.offered(&w.coordinator).await, (true, json!([listed])));
        w.list(key, json!(["manager"])).await;
    }
}

/// A list opens nothing: a listed role creates only at its own sites, whatever another role of the same person
/// reaches, and a role whose policies permit no create gains none.
#[tokio::test]
async fn a_list_never_goes_past_the_policies() {
    let Some(w) = world().await else { return };
    let key = "people.create_pupil_roles";
    w.list(key, json!(["coordinator", "referent"])).await;
    for tok in [&w.coordinator, &w.both] {
        let (st, j) = w.create(tok, "learner", w.site).await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
    }
    // They see the other site as a manager, but managers are not listed.
    let (st, j) = w.create(&w.both, "learner", w.site_b).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "ITS OWN REACH: {j}");
    let (st, j) = w.create(&w.referent, "learner", w.site).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "THE CEILING: {j}");
}

/// A remote coordinator adds a tutor, a pupil or a parent once the agency lists them, at any site they read, and only
/// someone who takes part at a distance alone: nobody seen in person, no staff, and no field they may not read. They
/// change nobody.
#[tokio::test]
async fn a_remote_coordinator_adds_remote_people_only() {
    let Some(w) = world().await else { return };
    let add = async |kind: &str, site: Uuid, modes: J| {
        let mut body = w.person(kind, site);
        body["modes"] = modes;
        w.call("POST", PEOPLE, &w.remote, Some(body)).await
    };
    let far = || json!(["remote"]);
    let (st, j) = add("learner", w.site, far()).await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "BEFORE THE AGENCY LISTS THEM: {j}"
    );
    assert_eq!(w.offered(&w.remote).await, (false, json!([])));
    // Every list names them, so that only the policy says which kind.
    for (_, key) in KINDS {
        w.list(key, json!(["manager", "remote_coordinator"])).await;
    }
    for kind in ["tutor", "learner", "guardian"] {
        for site in [w.site, w.site_b] {
            let (st, j) = add(kind, site, far()).await;
            assert_eq!(st, StatusCode::CREATED, "{kind}: {j}");
        }
        for (modes, who) in [
            (json!(["in_person"]), "SOMEONE SEEN IN PERSON"),
            (json!(["in_person", "remote"]), "SOMEONE SEEN BOTH WAYS"),
            (json!([]), "NO MODE"),
            (J::Null, "MODE NOT SAID"),
        ] {
            let (st, j) = add(kind, w.site, modes).await;
            assert_eq!(st, StatusCode::FORBIDDEN, "{who}, {kind}: {j}");
        }
    }
    let (st, j) = add("staff", w.site, far()).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "STAFF: {j}");
    // Not a record of an account that exists: a closed one would end its access, another give it rights. Not a closed
    // record, no right handed on, and nothing that opens the person to readers beyond the site.
    let programme = Uuid::now_v7();
    let t = w.admin.tenant.0;
    w._db
        .exec(&format!(
            "INSERT INTO programmes (tenant_id, id, label, status) VALUES ('{t}', '{programme}', 'Reading', 'active')"
        ))
        .await;
    let (_, staff) = w.create(&w.manager, "staff", w.site).await;
    for (field, value, wall) in [
        ("actor_id", json!(w.tutor_id), "A RECORD FOR AN ACCOUNT"),
        ("status", json!("suspended"), "A CLOSED RECORD: suspended"),
        ("status", json!("archived"), "A CLOSED RECORD: archived"),
        ("adds_pupils", json!(true), "A RIGHT HANDED ON"),
        ("department", json!("North"), "BEYOND THE SITE: department"),
        (
            "programme_id",
            json!(programme),
            "BEYOND THE SITE: programme",
        ),
        (
            "managed_by",
            staff["id"].clone(),
            "BEYOND THE SITE: follower",
        ),
    ] {
        let mut body = w.person("tutor", w.site);
        body["modes"] = far();
        body[field] = value;
        let (st, j) = w.call("POST", PEOPLE, &w.remote, Some(body.clone())).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "{wall}: {j}");
        let (st, j) = w.call("POST", PEOPLE, &w.manager, Some(body)).await;
        assert_eq!(st, StatusCode::CREATED, "the staff do, {wall}: {j}");
    }
    // The list says so before anyone tries (by kind of record only: a role listed for a kind its policy never lets it
    // add is offered that kind, and refused).
    w.list("people.create_staff_roles", json!(["manager"]))
        .await;
    let kinds = json!(["guardian", "learner", "tutor"]);
    assert_eq!(w.offered(&w.remote).await, (true, kinds));
    let mut body = w.person("tutor", w.site);
    body["modes"] = far();
    body["birth_date"] = json!("1990-02-03");
    let (st, j) = w.call("POST", PEOPLE, &w.remote, Some(body)).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::FORBIDDEN, &json!("field.hidden")),
        "A HIDDEN FIELD, SET: {j}"
    );
    // Added at a distance, they are not made someone seen in person afterwards, nor changed at all.
    let (_, made) = add("learner", w.site, far()).await;
    let path = format!("{PEOPLE}/{}", made["id"].as_str().unwrap());
    for change in [
        json!({ "modes": ["in_person"] }),
        json!({ "first_name": "Mine" }),
    ] {
        let mut body = change;
        body["version"] = made["version"].clone();
        let (st, j) = w.call("PATCH", &path, &w.remote, Some(body)).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "CHANGED AFTERWARDS: {j}");
    }
}

/// Where a remote coordinator adds people follows how far the agency lets the role read them: only the sites they
/// manage when it reads its sites, nowhere when it reads only the people it follows.
#[tokio::test]
async fn a_remote_coordinator_adds_people_where_they_read_them() {
    let Some(w) = world().await else { return };
    w.list("people.create_pupil_roles", json!(["remote_coordinator"]))
        .await;
    let add = async |site: Uuid| {
        let mut body = w.person("learner", site);
        body["modes"] = json!(["remote"]);
        w.call("POST", PEOPLE, &w.remote, Some(body)).await
    };
    let scopes = "people.read_scopes";
    w.list(scopes, json!(["remote_coordinator:site"])).await;
    let (st, j) = add(w.site).await;
    assert_eq!(st, StatusCode::CREATED, "KEPT TO THEIR SITES, NOWHERE: {j}");
    let (st, j) = add(w.site_b).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "A SITE THEY DO NOT READ: {j}");
    w.list(scopes, json!(["remote_coordinator:managed"])).await;
    let (st, j) = add(w.site).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "WHERE THEY READ NOBODY: {j}");
    assert_eq!(w.offered(&w.remote).await, (false, json!([])));
}

/// A tutor adds a pupil only once the agency lists tutors and staff gave them the right on their own record, only at a
/// site where they tutor, and only a pupil: no other kind, no account of someone's, no closed record. They do not read
/// who they added; the site's staff do.
#[tokio::test]
async fn a_tutor_adds_a_pupil_at_their_own_sites_once_listed() {
    let Some(w) = at_first().await else { return };
    let key = "people.create_pupil_roles";
    let (st, j) = w.create(&w.tutor, "learner", w.site).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "A TUTOR ADDS A PUPIL, OFF: {j}");
    assert_eq!(w.offered(&w.tutor).await, (false, json!([])));
    // Every list names tutors, so that only the policy says which kind.
    for (_, key) in KINDS {
        w.list(key, json!(["manager", "tutor"])).await;
    }
    let (st, j) = w.create(&w.tutor, "learner", w.site).await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "A TUTOR WITHOUT THE RIGHT ADDS A PUPIL: {j}"
    );
    w.right(w.tutor_id, "tutor", true).await;
    w.right(w.mixed_id, "tutor", true).await;
    let (st, made) = w.create(&w.tutor, "learner", w.site).await;
    assert_eq!(st, StatusCode::CREATED, "{made}");
    // A site they are no part of is not theirs to see; one they staff in another role is not one where they tutor.
    let (st, j) = w.create(&w.tutor, "learner", w.site_b).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "UNSEEN SITE: {j}");
    let (st, j) = w.create(&w.mixed, "learner", w.site).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let (st, j) = w.create(&w.mixed, "learner", w.site_b).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "ANOTHER SITE: {j}");
    for kind in ["tutor", "guardian", "staff"] {
        let (st, j) = w.create(&w.tutor, kind, w.site).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "ANOTHER KIND, {kind}: {j}");
    }
    // Naming one's own site is for the create: someone at the site they staff is not moved to the one where they tutor.
    let (_, there) = w.create(&w.manager, "learner", w.site_b).await;
    let there_path = format!("{PEOPLE}/{}", there["id"].as_str().unwrap());
    let body = json!({ "site_id": w.site, "version": there["version"] });
    let (st, j) = w.call("PATCH", &there_path, &w.mixed, Some(body)).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "MOVED TO THEIR SITE: {j}");
    // The site is named, and nothing else of it is read.
    let unit = format!("/v1/records/org_unit/{}", w.site);
    let (st, j) = w.call("GET", &unit, &w.tutor, None).await;
    assert!(
        st == StatusCode::OK && j["name"].is_string() && j["kind"].is_null(),
        "the site's own record: {st} {j}"
    );
    // What they may not read they do not set either.
    let mut body = w.person("learner", w.site);
    body["phone"] = json!("+442079460000");
    let (st, j) = w.call("POST", PEOPLE, &w.tutor, Some(body)).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::FORBIDDEN, &json!("field.hidden")),
        "A HIDDEN FIELD, SET: {j}"
    );
    for (field, value, wall) in [
        ("actor_id", json!(Uuid::new_v4()), "SOMEONE'S ACCOUNT"),
        ("status", json!("suspended"), "A CLOSED RECORD"),
        ("status", json!("archived"), "A CLOSED RECORD"),
    ] {
        let mut body = w.person("learner", w.site);
        body[field] = value;
        let (st, j) = w.call("POST", PEOPLE, &w.tutor, Some(body)).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "{wall}: {j}");
    }
    // Nor what opens the pupil to readers beyond the site, by someone who sees the programme and the staff elsewhere.
    let programme = Uuid::now_v7();
    let t = w.admin.tenant.0;
    w._db
        .exec(&format!(
            "INSERT INTO programmes (tenant_id, id, label, status) VALUES ('{t}', '{programme}', 'Reading', 'active')"
        ))
        .await;
    let mut staff = w.person("staff", w.site_b);
    staff["actor_id"] = json!(w.mixed_id);
    let (st, staff) = w.call("POST", PEOPLE, &w.manager, Some(staff)).await;
    assert_eq!(st, StatusCode::CREATED, "{staff}");
    for (field, value) in [
        ("department", json!("North")),
        ("programme_id", json!(programme)),
        ("managed_by", staff["id"].clone()),
    ] {
        let mut body = w.person("learner", w.site);
        body[field] = value;
        let (st, j) = w.call("POST", PEOPLE, &w.mixed, Some(body.clone())).await;
        assert_eq!(
            st,
            StatusCode::FORBIDDEN,
            "READ BEYOND THE SITE BY {field}: {j}"
        );
        let (st, j) = w.call("POST", PEOPLE, &w.manager, Some(body)).await;
        assert_eq!(st, StatusCode::CREATED, "the staff set {field}: {j}");
    }
    let path = format!("{PEOPLE}/{}", made["id"].as_str().unwrap());
    let (st, j) = w.call("GET", &path, &w.tutor, None).await;
    assert_eq!(
        st,
        StatusCode::NOT_FOUND,
        "A TUTOR READS WHO THEY ADDED: {j}"
    );
    let body = json!({ "first_name": "Mine", "version": made["version"] });
    let (st, j) = w.call("PATCH", &path, &w.tutor, Some(body)).await;
    assert!(st.is_client_error(), "{st} {j}");
    let (st, _) = w.call("GET", &path, &w.coordinator, None).await;
    assert_eq!(st, StatusCode::OK, "the site's staff read them");
    w.list(key, json!(["manager"])).await;
    let (st, j) = w.create(&w.tutor, "learner", w.site).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "TAKEN OFF THE LIST: {j}");
}

/// The right to add pupils is one tutor's, given by staff on that tutor's own record (`access.person_rights`,
/// k-tutor-creates-pupil): another tutor's right gives none, a record of another kind gives none, the tutor does not
/// give it to themself, and taking it back stops them.
#[tokio::test]
async fn a_tutor_adds_pupils_only_with_their_own_right() {
    let Some(w) = world().await else { return };
    w.list("people.create_pupil_roles", json!(["manager", "tutor"]))
        .await;
    // A tutor who is also staff, with the right on their staff record only: no tutor record of theirs gives it.
    w.right(w.mixed_id, "staff", true).await;
    let (st, j) = w.create(&w.mixed, "learner", w.site).await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "A RIGHT ON A RECORD OF ANOTHER KIND LETS A TUTOR ADD A PUPIL: {j}"
    );
    // Given on their tutor record, it is theirs and nobody else's.
    w.right(w.mixed_id, "tutor", true).await;
    let (st, j) = w.create(&w.mixed, "learner", w.site).await;
    assert_eq!(st, StatusCode::CREATED, "their own right: {j}");
    let (st, j) = w.create(&w.tutor, "learner", w.site).await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "ANOTHER TUTOR'S RIGHT LETS A TUTOR ADD A PUPIL: {j}"
    );
    // Their own tutor record without it, which they cannot set on it themself.
    let own = w.right(w.tutor_id, "tutor", false).await;
    let path = format!("{PEOPLE}/{}", own["id"].as_str().unwrap());
    let body = json!({ "adds_pupils": true, "version": own["version"] });
    let (st, j) = w.call("PATCH", &path, &w.tutor, Some(body)).await;
    assert!(
        st.is_client_error(),
        "A TUTOR GIVES THEMSELF THE RIGHT: {st} {j}"
    );
    let (st, j) = w.create(&w.tutor, "learner", w.site).await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "A TUTOR WHOSE RECORD DOES NOT SET THE RIGHT ADDS A PUPIL: {j}"
    );
    // Staff give it, then take it back.
    let body = json!({ "adds_pupils": true, "version": own["version"] });
    let (st, given) = w.call("PATCH", &path, &w.manager, Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{given}");
    let (st, j) = w.create(&w.tutor, "learner", w.site).await;
    assert_eq!(st, StatusCode::CREATED, "the right given: {j}");
    let body = json!({ "adds_pupils": false, "version": given["version"] });
    let (st, j) = w.call("PATCH", &path, &w.manager, Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.create(&w.tutor, "learner", w.site).await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "A RIGHT TAKEN BACK STILL ADDS A PUPIL: {j}"
    );
    // A suspended tutor record of theirs that sets it gives nothing while their live one does not.
    let mut body = w.person("tutor", w.site);
    body["actor_id"] = json!(w.tutor_id);
    body["adds_pupils"] = json!(true);
    body["status"] = json!("suspended");
    let (st, j) = w.call("POST", PEOPLE, &w.manager, Some(body)).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let (st, j) = w.create(&w.tutor, "learner", w.site).await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "A CLOSED RECORD'S RIGHT LETS A TUTOR ADD A PUPIL: {j}"
    );
    // Staff give the right to someone else: never to a record of their own, created or changed.
    let mut body = w.person("staff", w.site);
    body["actor_id"] = json!(w.both_id);
    body["department"] = json!("North");
    body["adds_pupils"] = json!(true);
    let (st, j) = w.call("POST", PEOPLE, &w.both, Some(body.clone())).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::FORBIDDEN, &json!("field.own_right")),
        "STAFF GIVE THEMSELF THE RIGHT AT CREATE: {j}"
    );
    body["adds_pupils"] = json!(false);
    let (st, mine) = w.call("POST", PEOPLE, &w.both, Some(body)).await;
    assert_eq!(st, StatusCode::CREATED, "{mine}");
    let path = format!("{PEOPLE}/{}", mine["id"].as_str().unwrap());
    let body = json!({ "adds_pupils": true, "version": mine["version"] });
    let (st, j) = w.call("PATCH", &path, &w.both, Some(body)).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::FORBIDDEN, &json!("field.own_right")),
        "STAFF GIVE THEIR OWN RECORD THE RIGHT: {j}"
    );
}

/// A person changes kind only by someone who could create the new one.
#[tokio::test]
async fn a_change_of_kind_is_a_create_of_the_new_one() {
    let Some(w) = world().await else { return };
    w.list("people.create_teaching_roles", json!(["coordinator"]))
        .await;
    let (_, made) = w.create(&w.manager, "learner", w.site).await;
    let path = format!("{PEOPLE}/{}", made["id"].as_str().unwrap());
    let mut version = made["version"].clone();
    for (body, want) in [
        (json!({ "kind": "staff" }), StatusCode::FORBIDDEN),
        (json!({ "kind": "tutor" }), StatusCode::OK),
        (json!({ "kind": "learner" }), StatusCode::FORBIDDEN),
        (json!({ "kind": "tutor", "city": "Leeds" }), StatusCode::OK),
    ] {
        let mut body = body;
        body["version"] = version.clone();
        let (st, j) = w
            .call("PATCH", &path, &w.coordinator, Some(body.clone()))
            .await;
        assert_eq!(st, want, "CHANGE OF KIND {body}: {j}");
        if st == StatusCode::OK {
            version = j["version"].clone();
        }
    }
}

/// An import is refused to someone who creates no kind, and judges each row by its own kind.
#[tokio::test]
async fn an_import_follows_the_lists() {
    let Some(w) = world().await else { return };
    let path = "/v1/bulk/individual/create";
    let rows = ["learner", "staff"].map(|k| json!({ "fields": w.person(k, w.site) }));
    let body = json!({ "items": rows });
    let (st, j) = w
        .call("POST", path, &w.coordinator, Some(body.clone()))
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "IMPORT: {j}");
    w.list("people.create_pupil_roles", json!(["coordinator"]))
        .await;
    let (st, job) = w.call("POST", path, &w.coordinator, Some(body)).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    let (st, j) = w.call("POST", "/test/timers/run", &w.runner, None).await;
    assert!(st.is_success(), "{j}");
    let path = format!("/v1/bulk/individual/jobs/{}", job["id"].as_str().unwrap());
    let (_, job) = w.call("GET", &path, &w.coordinator, None).await;
    let (_, people) = w.call("GET", PEOPLE, &w.manager, None).await;
    let made: Vec<&J> = people["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["kind"])
        .collect();
    assert_eq!(made, vec![&json!("learner")], "IMPORT ROWS: {job}");
}

/// The policies' `forbid` on one role of a person holds whichever of their roles are listed: a list opens nothing.
#[tokio::test]
async fn a_published_forbid_holds_for_an_unlisted_role() {
    let Some(w) = world().await else { return };
    let set = format!(
        "{}\n@id(\"probe-no-create\")\nforbid (principal in Role::\"coordinator\", action == Action::\"create\", resource is Individual);\n",
        w.s.manifest.policies
    );
    w.s.kernel.publish_policies(&w.admin, &set).await.unwrap();
    let (_, made) = w.create(&w.manager, "tutor", w.site).await;
    for listed in [json!(["manager"]), json!(["manager", "coordinator"])] {
        w.list("people.create_pupil_roles", listed.clone()).await;
        let (st, j) = w.create(&w.both, "learner", w.site).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "A FORBID, {listed} listed: {j}");
        let path = format!("{PEOPLE}/{}", made["id"].as_str().unwrap());
        let body = json!({ "kind": "learner", "version": made["version"] });
        let (st, j) = w.call("PATCH", &path, &w.both, Some(body)).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "A FORBID, change of kind: {j}");
        assert_eq!(w.offered(&w.both).await, (false, json!([])));
    }
    let (st, j) = w.create(&w.manager, "learner", w.site).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
}

/// A change of kind reaches no further than the listed role does itself.
#[tokio::test]
async fn a_change_of_kind_stays_in_the_listed_roles_reach() {
    let Some(w) = world().await else { return };
    w.list("people.create_teaching_roles", json!(["coordinator"]))
        .await;
    for (site, want) in [(w.site, StatusCode::OK), (w.site_b, StatusCode::FORBIDDEN)] {
        let (_, made) = w.create(&w.manager, "learner", site).await;
        let path = format!("{PEOPLE}/{}", made["id"].as_str().unwrap());
        let body = json!({ "kind": "tutor", "version": made["version"] });
        let (st, j) = w.call("PATCH", &path, &w.both, Some(body)).await;
        assert_eq!(st, want, "KIND CHANGED OUT OF REACH: {j}");
    }
}

/// The page of what each role may do says what the create does, lists included; and a misspelt role is refused.
#[tokio::test]
async fn the_access_page_counts_the_lists_in() {
    let Some(w) = world().await else { return };
    let boss = w.s.auth.issue(w.admin.tenant, w.admin.actor, 3600).unwrap();
    let page = |role: &'static str| {
        let path = format!("/v1/settings/access?role={role}&entity=Individual&action=create");
        let (w, boss) = (&w, boss.clone());
        async move {
            let (st, j) = w.call("GET", &path, &boss, None).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["items"][0].clone()
        }
    };
    let x = page("coordinator").await;
    assert_eq!(
        x["decision"], "never",
        "THE PAGE names a role not listed: {x}"
    );
    assert_ne!(page("manager").await["decision"], "never");
    w.list("people.create_pupil_roles", json!(["coordinator"]))
        .await;
    let x = page("coordinator").await;
    assert_eq!(x["decision"], "when", "{x}");
    let t = x.to_string();
    assert!(t.contains("learner") && !t.contains("staff"), "{t}");
    assert!(page("manager").await.to_string().contains("staff"));
    let bad =
        w.s.kernel
            .set_tenant_setting(&w.admin, "people.create_pupil_roles", json!(["managr"]))
            .await;
    assert!(bad.is_err(), "a misspelt role");
}

/// A `forbid` that holds for one kind only, on a role that is not listed, holds beside the listed role's own condition.
#[tokio::test]
async fn a_forbid_on_one_kind_holds_for_that_kind() {
    let Some(w) = world().await else { return };
    let set = format!(
        "{}\n@id(\"probe-no-staff\")\nforbid (principal in Role::\"coordinator\", action == Action::\"create\", resource is Individual)\nwhen {{ resource.kind == \"staff\" }};\n",
        w.s.manifest.policies
    );
    w.s.kernel.publish_policies(&w.admin, &set).await.unwrap();
    let (st, j) = w.create(&w.both, "learner", w.site).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let (st, j) = w.create(&w.both, "staff", w.site).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "A FORBID WITH A CONDITION: {j}");
}

/// The rule against giving oneself a right holds on the row as a write leaves it (k-tutor-creates-pupil): a coordinator
/// who also tutors does not link to themself a record that has the right (a change of kind is held in the kernel's
/// `tests::person_rights`: this pack locks a linked record's kind); an edit that leaves the right, the person and the
/// kind as they were passes.
#[tokio::test]
async fn nobody_links_a_record_with_a_right_to_themself() {
    let Some(w) = world().await else { return };
    w.list("people.create_pupil_roles", json!(["manager", "tutor"]))
        .await;
    w.list(
        "people.create_teaching_roles",
        json!(["manager", "coordinator"]),
    )
    .await;
    let mt = Uuid::new_v4();
    let tenant = w.admin.tenant;
    w._db
        .bootstrap_member(tenant, ActorId(mt), w.site, "tutor", &[])
        .await;
    w._db
        .bootstrap_member(tenant, ActorId(mt), w.site, "coordinator", &[w.site])
        .await;
    let tok = w.s.auth.issue(tenant, ActorId(mt), 3600).unwrap();
    let refused = |j: &J| j["code"] == json!("field.own_right");
    // An unnamed tutor record with the right, then linked to themself.
    let mut body = w.person("tutor", w.site);
    body["adds_pupils"] = json!(true);
    let (st, rec) = w.call("POST", PEOPLE, &tok, Some(body)).await;
    assert_eq!(st, StatusCode::CREATED, "{rec}");
    let path = format!("{PEOPLE}/{}", rec["id"].as_str().unwrap());
    let body = json!({ "actor_id": mt, "version": rec["version"] });
    let (st, j) = w.call("PATCH", &path, &tok, Some(body)).await;
    assert!(
        st == StatusCode::FORBIDDEN && refused(&j),
        "A RECORD WITH THE RIGHT, LINKED TO THEMSELF: {st} {j}"
    );
    let (st, j) = w.create(&tok, "learner", w.site).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{j}");
    // Their tutor record, given the right by the manager: an edit of another field keeps it.
    let mut body = w.person("tutor", w.site);
    body["actor_id"] = json!(mt);
    body["adds_pupils"] = json!(true);
    let (st, own) = w.call("POST", PEOPLE, &w.manager, Some(body)).await;
    assert_eq!(st, StatusCode::CREATED, "{own}");
    let path = format!("{PEOPLE}/{}", own["id"].as_str().unwrap());
    let body = json!({ "first_name": "Mia", "version": own["version"] });
    let (st, j) = w.call("PATCH", &path, &tok, Some(body)).await;
    assert_eq!(st, StatusCode::OK, "an edit that leaves the right: {j}");
    let (st, j) = w.create(&tok, "learner", w.site).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
}
