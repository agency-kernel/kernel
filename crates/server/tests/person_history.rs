//! What was changed on a person (blueprint `history`, k-person-history) over HTTP on a real database: the old and the
//! new value of each kept field, and who reads them: the roles the agency lists (`people.history_roles`), each on the
//! people that role itself reaches, and never a field or a name the reader does not see.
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
const KEY: &str = "people.history_roles";

struct W {
    s: Shared,
    db: TestDb,
    admin: RequestCtx,
    near: Uuid,
    far: Uuid,
    manager: String,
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
    let [admin, manager] = [(); 2].map(|_| ActorId(Uuid::new_v4()));
    db.bootstrap_member(tenant, admin, net, "coordinator", &[net])
        .await;
    db.bootstrap_member(tenant, manager, net, "manager", &[net])
        .await;
    let manager = s.auth.issue(tenant, manager, 3600).unwrap();
    Some(W {
        s,
        db,
        admin: RequestCtx::user(tenant, admin),
        near,
        far,
        manager,
    })
}

impl W {
    async fn call(&self, m: &str, path: &str, tok: &str, body: Option<J>) -> (StatusCode, J) {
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
        (st, serde_json::from_slice(&b).unwrap_or(J::Null))
    }
    async fn made(&self, path: &str, body: J) -> String {
        let (st, j) = self.call("POST", path, &self.manager, Some(body)).await;
        assert_eq!(st, StatusCode::CREATED, "{path}: {j}");
        j["id"].as_str().unwrap().to_string()
    }
    async fn person(&self, site: Uuid, kind: &str, more: J) -> String {
        let mut b = json!({ "site_id": site, "first_name": "Ana", "last_name": "Field", "kind": kind,
            "modes": ["in_person"] });
        b.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        self.made(PEOPLE, b).await
    }
    /// Someone holding each of `seats`, a role at a site.
    async fn seated(&self, seats: &[(&str, Uuid)]) -> (Uuid, String) {
        let id = Uuid::new_v4();
        for (role, site) in seats {
            self.db
                .bootstrap_member(self.admin.tenant, ActorId(id), *site, role, &[*site])
                .await;
        }
        let t = self.s.auth.issue(self.admin.tenant, ActorId(id), 3600);
        (id, t.unwrap())
    }
    async fn change(&self, id: &str, mut body: J) {
        let path = format!("{PEOPLE}/{id}");
        let (_, j) = self.call("GET", &path, &self.manager, None).await;
        body["version"] = j["version"].clone();
        let (st, j) = self.call("PATCH", &path, &self.manager, Some(body)).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    async fn history(&self, id: &str, tok: &str) -> Vec<J> {
        let path = format!("/v1/history/individual/{id}");
        let (st, j) = self.call("GET", &path, tok, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        j["items"].as_array().unwrap().clone()
    }
    /// The changes of the newest entry `tok` reads, each as `field: from > to`, in the order of their names.
    async fn newest(&self, id: &str, tok: &str) -> Vec<String> {
        let h = self.history(id, tok).await;
        let mut l: Vec<String> = h[0]["changes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                format!(
                    "{}: {} > {}",
                    c["field"].as_str().unwrap(),
                    c["from"],
                    c["to"]
                )
            })
            .collect();
        l.sort();
        l
    }
    /// The person accepts the charter, after their information meeting.
    async fn stepped(&self, id: &str, tok: &str) {
        self.db
            .exec(&format!(
                "UPDATE individuals SET info_meeting_on = '2026-12-01' WHERE id = '{id}'"
            ))
            .await;
        let path = format!("/v1/onboarding/{id}/steps/charter");
        let (st, j) = self.call("POST", &path, tok, None).await;
        assert!(st.is_success(), "{st} {j}");
    }
    async fn listed(&self, roles: J) {
        let r = self.s.kernel.set_tenant_setting(&self.admin, KEY, roles);
        r.await.unwrap();
    }
}

/// A change keeps the old and the new value of each field it moved, an empty one as null; a field sent as it was, and
/// the notes, leave nothing. Making a person keeps no value: the record holds them.
#[tokio::test]
async fn a_change_keeps_the_old_and_the_new_value() {
    let Some(w) = world().await else { return };
    let id = w
        .person(w.near, "learner", json!({ "phone": "0102030405" }))
        .await;
    assert_eq!(w.newest(&id, &w.manager).await, [""; 0], "THE FIRST ENTRY");
    w.change(
        &id,
        json!({ "last_name": "Stone", "first_name": "Ana", "phone": null, "city": "Lyon",
            "modes": ["in_person", "remote"], "notes": "Said something private" }),
    )
    .await;
    let want = [
        "city: null > \"Lyon\"",
        "last_name: \"Field\" > \"Stone\"",
        "modes: [\"in_person\"] > [\"in_person\",\"remote\"]",
        "phone: \"0102030405\" > null",
    ];
    let got = w.newest(&id, &w.manager).await;
    assert_eq!(got, want, "THE VALUES");
    // The status and the reason they left, together.
    w.change(
        &id,
        json!({ "status": "archived", "exit_reason": "Moved away" }),
    )
    .await;
    let want = [
        "exit_reason: null > \"Moved away\"",
        "status: \"active\" > \"archived\"",
    ];
    assert_eq!(w.newest(&id, &w.manager).await, want, "THE REASON");
    let all = json!(w.history(&id, &w.manager).await).to_string();
    assert!(!all.contains("private"), "THE NOTES: kept");
}

/// A step of the sign-up is a command: its date is kept like any other change.
#[tokio::test]
async fn a_step_of_the_sign_up_is_kept_with_its_day() {
    let Some(w) = world().await else { return };
    let (actor, tutor) = w.seated(&[("tutor", w.near)]).await;
    let id = w
        .person(w.near, "tutor", json!({ "actor_id": actor }))
        .await;
    w.stepped(&id, &tutor).await;
    let got = w.newest(&id, &w.manager).await;
    assert!(
        got.len() == 1 && got[0].starts_with("rules_accepted_on: null > \"20"),
        "THE STEP: <{}>",
        got.join(", ")
    );
}

/// Who reads the values: the roles the agency lists, on the people that role itself reaches. The others who read the
/// same changes see them without their values.
#[tokio::test]
async fn only_the_listed_roles_read_the_values_where_they_reach() {
    let Some(w) = world().await else { return };
    let id = w.person(w.near, "learner", json!({})).await;
    w.change(&id, json!({ "last_name": "Stone" })).await;
    let moved = ["last_name: \"Field\" > \"Stone\""];
    let (_, near) = w.seated(&[("coordinator", w.near)]).await;
    // A referent of another site, whose seat at this one is the coordinator's.
    let (_, both) = w
        .seated(&[("coordinator", w.near), ("referent", w.far)])
        .await;
    for (list, who, tok, sees) in [
        (None, "the manager", &w.manager, true),
        (None, "the coordinator", &near, true),
        (
            Some(json!(["manager"])),
            "the manager alone",
            &w.manager,
            true,
        ),
        (Some(json!(["manager"])), "a role left out", &near, false),
        (Some(json!([])), "an empty list", &w.manager, false),
        (
            Some(json!(["referent"])),
            "a listed role elsewhere",
            &both,
            false,
        ),
    ] {
        if let Some(l) = list {
            w.listed(l).await;
        }
        let h = w.history(&id, tok).await;
        assert_eq!(h[0]["action"], "update", "{who}: {h:?}");
        let got = w.newest(&id, tok).await;
        let want: &[&str] = if sees { &moved } else { &[] };
        assert_eq!(got, want, "WHO READS: {who}: {}", got.len());
    }
}

/// The person themself is no listed role: they see that a step of their sign-up was done, and read no value.
#[tokio::test]
async fn the_person_reads_no_value() {
    let Some(w) = world().await else { return };
    let (actor, tok) = w.seated(&[("tutor", w.near)]).await;
    let id = w
        .person(w.near, "tutor", json!({ "actor_id": actor }))
        .await;
    w.stepped(&id, &tok).await;
    let h = w.history(&id, &tok).await;
    assert_eq!(h[0]["action"], "onboarding_step", "{h:?}");
    assert_eq!(w.newest(&id, &w.manager).await.len(), 1);
    assert_eq!(w.newest(&id, &tok).await, [""; 0], "THE PERSON");
}

/// A role that does not read the person's internal fields sees no update at all, listed or not, and with a seat there
/// reads the steps of the sign-up once listed.
#[tokio::test]
async fn a_role_without_the_contacts_reads_only_the_steps() {
    let Some(w) = world().await else { return };
    let (actor, tutor) = w.seated(&[("tutor", w.near)]).await;
    let id = w
        .person(w.near, "tutor", json!({ "actor_id": actor }))
        .await;
    w.stepped(&id, &tutor).await;
    w.change(&id, json!({ "last_name": "Stone" })).await;
    let (_, remote) = w.seated(&[("remote_coordinator", w.near)]).await;
    for (list, steps) in [(None, 0), (Some(json!(["remote_coordinator"])), 1)] {
        if let Some(l) = list {
            w.listed(l).await;
        }
        let h = w.history(&id, &remote).await;
        assert_eq!(h[0]["action"], "onboarding_step", "NO UPDATE: {h:?}");
        assert_eq!(w.newest(&id, &remote).await.len(), steps, "THE STEPS");
    }
}

/// A surname the agency stores short stays whole nowhere: the change that shortens it leaves no value, and an earlier
/// change's go. The other fields of both stay, and so does another person's name.
#[tokio::test]
async fn a_surname_stored_short_leaves_no_whole_one() {
    let Some(w) = world().await else { return };
    let set = |k: &'static str, v: J| w.s.kernel.set_tenant_setting(&w.admin, k, v);
    set("person.surname_short_modes", json!(["remote"]))
        .await
        .unwrap();
    let id = w.person(w.near, "learner", json!({})).await;
    let other = w.person(w.near, "learner", json!({})).await;
    for p in [&id, &other] {
        w.change(p, json!({ "last_name": "Fieldstone", "city": "Lyon" }))
            .await;
    }
    let name = "last_name: \"Field\" > \"Fieldstone\"";
    let city = "city: null > \"Lyon\"";
    assert_eq!(w.newest(&id, &w.manager).await, [city, name], "IN FULL");
    w.change(
        &id,
        json!({ "last_name": "Fieldstones", "modes": ["remote"] }),
    )
    .await;
    let got = w.newest(&id, &w.manager).await;
    let modes = "modes: [\"in_person\"] > [\"remote\"]";
    assert_eq!(got, [modes], "STORED SHORT: the change that shortens");
    let all = json!(w.history(&id, &w.manager).await).to_string();
    assert!(!all.contains("Field"), "STORED SHORT: the earlier ones");
    assert!(all.contains("Lyon"), "the other fields stay: {all}");
    assert_eq!(w.newest(&other, &w.manager).await, [city, name], "ANOTHER");
}

/// A listed role reads an internal field only where that role sees it on the person, whatever another role of theirs
/// shows them there.
#[tokio::test]
async fn an_internal_field_needs_a_listed_role_that_sees_it() {
    let Some(w) = world().await else { return };
    let set = |k: &'static str, v: J| w.s.kernel.set_tenant_setting(&w.admin, k, v);
    set(
        "people.read_scopes",
        json!(["coordinator:site", "referent:site"]),
    )
    .await
    .unwrap();
    let id = w.person(w.near, "learner", json!({})).await;
    w.change(&id, json!({ "last_name": "Stone", "phone": "0102030405" }))
        .await;
    let (_, both) = w
        .seated(&[("coordinator", w.near), ("referent", w.near)])
        .await;
    let name = "last_name: \"Field\" > \"Stone\"";
    let phone = "phone: null > \"0102030405\"";
    for (list, want) in [
        (json!(["coordinator"]), vec![name, phone]),
        (json!(["referent"]), vec![name]),
    ] {
        w.listed(list.clone()).await;
        let got = w.newest(&id, &both).await;
        let who = list[0].as_str().unwrap();
        assert_eq!(got, want, "INTERNAL: {who} alone: {}", got.len());
    }
}

/// A reference is left out when the reader cannot see what it named before or after; the other fields stay.
#[tokio::test]
async fn a_name_out_of_reach_is_left_out() {
    let Some(w) = world().await else { return };
    let id = w.person(w.near, "learner", json!({})).await;
    let here = w.person(w.near, "staff", json!({})).await;
    let away = w.person(w.far, "staff", json!({})).await;
    let (_, near) = w.seated(&[("coordinator", w.near)]).await;
    let to = |a: &J, b: &J| format!("managed_by: {a} > {b}");
    let (none, here, away) = (J::Null, json!(here), json!(away));
    for (from, now, sees, what) in [
        (&none, &here, true, "at their site"),
        (&here, &away, false, "the new name"),
        (&away, &none, false, "the old name"),
    ] {
        w.change(&id, json!({ "managed_by": now })).await;
        let full = w.newest(&id, &w.manager).await;
        assert_eq!(full, [to(from, now)], "THE MANAGER");
        let want = if sees { full } else { vec![] };
        let got = w.newest(&id, &near).await;
        assert_eq!(got, want, "OUT OF REACH: {what}: {}", got.len());
    }
    // A list: one name out of reach is enough.
    w.change(
        &id,
        json!({ "wish_site_ids": [w.near, w.far], "last_name": "Stone" }),
    )
    .await;
    let got = w.newest(&id, &near).await;
    let sees_far = w
        .call(
            "GET",
            &format!("/v1/records/org_unit/{}", w.far),
            &near,
            None,
        )
        .await
        .0
        .is_success();
    assert!(!sees_far, "the other site is out of the reader's reach");
    assert_eq!(
        got,
        ["last_name: \"Field\" > \"Stone\""],
        "A LIST: {}",
        got.len()
    );
}
