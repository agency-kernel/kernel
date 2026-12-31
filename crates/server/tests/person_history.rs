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
use kernel_api::{ActorId, Clock, Records, RequestCtx, TenantId, Uuid};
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
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let kernel = server::edge::widest_rates(man).into_iter().fold(
        db.kernel(clock.clone()).with_manifest(man),
        |k, (key, v)| k.with_platform_setting(key, v).unwrap(),
    );
    let s = Arc::new(AppState {
        kernel: Arc::new(kernel),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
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
    /// Waits until `actor` has `n` lines: they are written beside the request that leaves them.
    async fn lines(&self, actor: Uuid, n: i64) {
        let count = format!("SELECT count(*) FROM sign_ins WHERE actor_id = '{actor}'");
        for _ in 0..200 {
            if self.db.scalar(&count).await == n {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("NO LINE: {} of {n}", self.db.scalar(&count).await);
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

/// Whoever leaves gives what the agency asks (`person.exit_required`), nothing while it asks nothing; whoever comes
/// back has left no more, whatever the form sent back, and the history keeps the date and the reason.
#[tokio::test]
async fn leaving_gives_what_is_asked_and_coming_back_empties_it() {
    let Some(w) = world().await else { return };
    let sent = async |id: &str, mut body: J| {
        let path = format!("{PEOPLE}/{id}");
        let (_, j) = w.call("GET", &path, &w.manager, None).await;
        body["version"] = j["version"].clone();
        w.call("PATCH", &path, &w.manager, Some(body)).await
    };
    let asks = async |fields: J| {
        let k = &w.s.kernel;
        k.set_tenant_setting(&w.admin, "person.exit_required", fields)
            .await
            .unwrap();
    };
    let missing = |(st, j): (StatusCode, J), field: &str, why: &str| {
        assert_eq!(
            (st, &j["code"], &j["params"]["field"]),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                &json!("form.field_required"),
                &json!(field)
            ),
            "{why}: {j}"
        );
    };
    let reason = json!({ "kind": "exit_reason", "code": "moved", "label": "Moved away" });
    let reason = w.made("/v1/records/ref_item", reason).await;
    let free = w.person(w.near, "staff", json!({})).await;
    w.change(&free, json!({ "status": "archived" })).await;

    asks(json!(["exited_on", "exit_reason_id"])).await;
    // Already gone: nothing is asked again of them.
    w.change(&free, json!({ "city": "Lyon" })).await;
    // Their status sent again asks for the date, as the form that shows it does; the reason only when it changes.
    let again = json!({ "status": "archived", "city": "Paris" });
    missing(sent(&free, again).await, "exited_on", "SENT AGAIN");
    let again = json!({ "status": "archived", "city": "Paris", "exited_on": "2026-12-01" });
    w.change(&free, again).await;
    let id = w.person(w.near, "tutor", json!({})).await;
    let gone = json!({ "status": "archived", "exit_reason_id": reason });
    missing(sent(&id, gone).await, "exited_on", "LEFT WITHOUT A DATE");
    let gone = json!({ "status": "archived", "exited_on": "2026-12-20" });
    let (st, j) = sent(&id, gone).await;
    assert_eq!(
        (st, &j["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("individual.exit_reason_missing")
        ),
        "LEFT WITHOUT A REASON: {j}"
    );
    // Only leaving asks.
    w.change(&id, json!({ "status": "suspended" })).await;
    w.change(
        &id,
        json!({ "status": "archived", "exited_on": "2026-12-20", "exit_reason_id": reason, "exit_reason": "Far away" }),
    )
    .await;
    // Corrected while they are gone: the answers stay, and none may be taken away.
    let (st, j) = sent(&id, json!({ "exited_on": "2026-12-21" })).await;
    assert_eq!(st, StatusCode::OK, "EMPTIED WHILE GONE: {j}");
    missing(
        sent(&id, json!({ "exited_on": null })).await,
        "exited_on",
        "THE DATE TAKEN AWAY",
    );
    let (_, j) = w
        .call("GET", &format!("{PEOPLE}/{id}"), &w.manager, None)
        .await;
    assert_eq!(
        (&j["exited_on"], &j["exit_reason"], &j["exit_reason_label"]),
        (
            &json!("2026-12-21"),
            &json!("Far away"),
            &json!("Moved away")
        ),
        "THE ANSWERS OF SOMEONE GONE"
    );

    // Back: a form sends the old date with the new status.
    w.change(
        &id,
        json!({ "status": "active", "exited_on": "2026-12-21" }),
    )
    .await;
    let (_, j) = w
        .call("GET", &format!("{PEOPLE}/{id}"), &w.manager, None)
        .await;
    for f in ["exit_reason_id", "exit_reason", "exit_reason_label"] {
        assert_eq!(j[f], J::Null, "BACK WITH A REASON: {f}");
    }
    assert_eq!(j["exited_on"], J::Null, "BACK WITH THE DATE SENT");
    let kept = w.newest(&id, &w.manager).await;
    for one in [
        "exited_on: \"2026-12-21\" > null",
        "exit_reason: \"Far away\" > null",
        "status: \"archived\" > \"active\"",
    ] {
        assert!(
            kept.iter().any(|k| k == one),
            "THE HISTORY OF THE RETURN: {kept:?}"
        );
    }
    // A planned exit is written ahead, and stays while they are here.
    w.change(&id, json!({ "exited_on": "2027-06-30" })).await;
    w.change(&id, json!({ "status": "suspended" })).await;
    let (_, j) = w
        .call("GET", &format!("{PEOPLE}/{id}"), &w.manager, None)
        .await;
    assert_eq!(j["exited_on"], "2027-06-30", "A PLANNED EXIT EMPTIED");
}

/// A pre-registered pupil becomes active the night after they were present, or late, at the agency's number of sessions
/// (`person.sessions_to_active`); nobody else's status moves, and nobody goes back.
#[tokio::test]
async fn a_pupil_becomes_active_after_enough_sessions() {
    let Some(w) = world().await else { return };
    let jobs = kernel::Automations::new(w.s.kernel.clone());
    let night = async || {
        w.s.test_clock
            .advance(w.admin.tenant, chrono::TimeDelta::days(1));
        jobs.drain(w.admin.tenant).await.unwrap();
    };
    let came = async |who: Uuid, how: &str| {
        let (t, o) = (w.admin.tenant.0, Uuid::new_v4());
        let near = w.near;
        w.db.exec(&format!(
            "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title, starts_at, ends_at) \
             VALUES ('{t}', '{o}', '{near}', '{}', '{who}', 'done', 'Session', now(), now() + interval '1 hour'); \
             INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, attendance) \
             VALUES ('{t}', '{}', '{o}', '{near}', '{who}', 'beneficiary', {how})",
            Uuid::new_v4(),
            Uuid::new_v4()
        ))
        .await;
    };
    let status = async |id: &str| {
        let path = format!("{PEOPLE}/{id}");
        let (_, j) = w.call("GET", &path, &w.manager, None).await;
        j["status"].as_str().unwrap_or_default().to_string()
    };
    let mut who = std::collections::BTreeMap::new();
    for (name, kind, state) in [
        ("pupil", "learner", "pre_registered"),
        ("absent", "learner", "pre_registered"),
        ("suspended", "learner", "suspended"),
        ("tutor", "tutor", "pre_registered"),
    ] {
        let (actor, _) = w.seated(&[(kind, w.near)]).await;
        let id = w.person(w.near, kind, json!({ "status": state })).await;
        // A manager does not see a pupil's membership, so they link no account: the invitation does.
        w.db.exec(&format!(
            "UPDATE individuals SET actor_id = '{actor}' WHERE id = '{id}'"
        ))
        .await;
        who.insert(name, (id, actor));
    }
    // The first firing is planned for the coming night.
    jobs.drain(w.admin.tenant).await.unwrap();
    for name in ["pupil", "suspended", "tutor"] {
        came(who[name].1, "'present'").await;
        came(who[name].1, "'late'").await;
    }
    for how in [
        "'absent_excused'",
        "'absent_unexcused'",
        "NULL",
        "'present'",
    ] {
        came(who["absent"].1, how).await;
    }
    night().await;
    assert_eq!(status(&who["pupil"].0).await, "pre_registered", "TOO EARLY");
    came(who["pupil"].1, "'present'").await;
    came(who["suspended"].1, "'present'").await;
    came(who["tutor"].1, "'present'").await;
    night().await;
    assert_eq!(status(&who["pupil"].0).await, "active", "NOT ACTIVE");
    assert_eq!(
        status(&who["absent"].0).await,
        "pre_registered",
        "AN ABSENCE COUNTS"
    );
    assert_eq!(
        status(&who["suspended"].0).await,
        "suspended",
        "A SUSPENDED PUPIL MOVED"
    );
    assert_eq!(
        status(&who["tutor"].0).await,
        "pre_registered",
        "A TUTOR MOVED"
    );
    // The rule's own line, and the command's with what changed.
    let all = w.history(&who["pupil"].0, &w.manager).await;
    let moved = all.iter().find(|l| l["action"] == "mark_active");
    assert!(
        moved.is_some_and(|l| l["changes"].to_string().contains("pre_registered")),
        "NO HISTORY: {all:?}"
    );

    // The agency's own number, from the next night; whoever is active stays so.
    let more = |n: i64| {
        w.s.kernel
            .set_tenant_setting(&w.admin, "person.sessions_to_active", json!(n))
    };
    more(1).await.unwrap();
    night().await;
    assert_eq!(
        status(&who["absent"].0).await,
        "active",
        "THE AGENCY'S NUMBER IS NOT READ"
    );
    more(9).await.unwrap();
    night().await;
    assert_eq!(status(&who["pupil"].0).await, "active", "WENT BACK");

    // Someone who comes back as pre-registered is counted with the sessions they came to before.
    w.change(&who["pupil"].0, json!({ "status": "archived" }))
        .await;
    more(3).await.unwrap();
    night().await;
    assert_eq!(
        status(&who["pupil"].0).await,
        "archived",
        "AN ARCHIVED PUPIL MOVED"
    );
}

/// A pupil put back from the archive as active is so when they came to the agency's number of sessions before
/// (`person.sessions_to_active`); otherwise they wait as pre-registered. Everyone else is active, as asked.
#[tokio::test]
async fn a_pupil_who_comes_back_is_active_after_enough_sessions() {
    let Some(w) = world().await else { return };
    let k = &w.s.kernel;
    let more = |n: i64| k.set_tenant_setting(&w.admin, "person.sessions_to_active", json!(n));
    more(2).await.unwrap();
    let status = async |id: &str| {
        let path = format!("{PEOPLE}/{id}");
        let (_, j) = w.call("GET", &path, &w.manager, None).await;
        j["status"].as_str().unwrap_or_default().to_string()
    };
    let back = async |id: &str, to: &str| {
        w.change(id, json!({ "status": "archived" })).await;
        w.change(id, json!({ "status": to })).await;
    };
    // `came` sessions, and a guardian: no pupil comes back without one.
    let pupil = async |came: usize| {
        let (actor, _) = w.seated(&[("learner", w.near)]).await;
        let id = w.person(w.near, "learner", json!({})).await;
        let home = Uuid::new_v4();
        w.db.add_guardian(w.admin.tenant, ActorId(home), w.near, &[actor])
            .await;
        let parent = w.person(w.near, "guardian", json!({})).await;
        w.db.exec(&format!(
            "UPDATE individuals SET actor_id = '{actor}' WHERE id = '{id}'; \
             UPDATE individuals SET actor_id = '{home}' WHERE id = '{parent}'"
        ))
        .await;
        for _ in 0..came {
            let (t, o, near) = (w.admin.tenant.0, Uuid::new_v4(), w.near);
            w.db.exec(&format!(
                "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title, starts_at, ends_at) \
                 VALUES ('{t}', '{o}', '{near}', '{}', '{actor}', 'done', 'Session', now(), now() + interval '1 hour'); \
                 INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, attendance) \
                 VALUES ('{t}', '{}', '{o}', '{near}', '{actor}', 'beneficiary', 'present')",
                Uuid::new_v4(),
                Uuid::new_v4()
            ))
            .await;
        }
        id
    };
    let (few, enough) = (pupil(1).await, pupil(2).await);
    back(&few, "active").await;
    assert_eq!(status(&few).await, "pre_registered", "ACTIVE AT ONCE");
    let kept = w.newest(&few, &w.manager).await;
    let line = "status: \"archived\" > \"pre_registered\"";
    assert!(kept.iter().any(|k| k == line), "THE HISTORY: {kept:?}");
    back(&enough, "active").await;
    assert_eq!(status(&enough).await, "active", "ENOUGH BEFORE THEY LEFT");

    // Whoever knows better says so afterwards, and another status is left as asked.
    w.change(&few, json!({ "status": "active" })).await;
    assert_eq!(status(&few).await, "active", "SET BY HAND");
    back(&few, "suspended").await;
    assert_eq!(status(&few).await, "suspended", "BACK AS SUSPENDED");
    w.change(&few, json!({ "status": "active" })).await;
    assert_eq!(status(&few).await, "active", "NOT FROM THE ARCHIVE");
    let tutor = w.person(w.near, "tutor", json!({})).await;
    back(&tutor, "active").await;
    assert_eq!(status(&tutor).await, "active", "A TUTOR WAITS");
}

/// What counts towards `person.sessions_to_active`: a tutoring session that was held, once, for the pupil who had it.
#[tokio::test]
async fn only_tutoring_sessions_held_make_a_pupil_active() {
    let Some(w) = world().await else { return };
    let jobs = kernel::Automations::new(w.s.kernel.clone());
    let night = async || {
        w.s.test_clock
            .advance(w.admin.tenant, chrono::TimeDelta::days(1));
        jobs.drain(w.admin.tenant).await.unwrap();
    };
    let mut who = vec![];
    for (name, kind, state, role, times, becomes) in [
        ("done", "tutorial", "done", "beneficiary", 3, "active"),
        (
            "archived",
            "tutorial",
            "archived",
            "beneficiary",
            3,
            "active",
        ),
        ("one more", "tutorial", "done", "beneficiary", 4, "active"),
        (
            "cancelled",
            "tutorial",
            "cancelled",
            "beneficiary",
            3,
            "pre_registered",
        ),
        (
            "to come",
            "tutorial",
            "planned",
            "beneficiary",
            3,
            "pre_registered",
        ),
        (
            "meeting",
            "meeting",
            "done",
            "beneficiary",
            3,
            "pre_registered",
        ),
        (
            "field event",
            "field_event",
            "done",
            "beneficiary",
            3,
            "pre_registered",
        ),
        ("joint", "joint", "done", "beneficiary", 3, "pre_registered"),
        (
            "observer",
            "tutorial",
            "done",
            "observer",
            3,
            "pre_registered",
        ),
    ] {
        let (actor, _) = w.seated(&[("learner", w.near)]).await;
        let id = w
            .person(w.near, "learner", json!({ "status": "pre_registered" }))
            .await;
        w.db.exec(&format!(
            "UPDATE individuals SET actor_id = '{actor}' WHERE id = '{id}'"
        ))
        .await;
        for _ in 0..times {
            let (t, o, near) = (w.admin.tenant.0, Uuid::new_v4(), w.near);
            w.db.exec(&format!(
                "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, kind, status, title, starts_at, ends_at) \
                 VALUES ('{t}', '{o}', '{near}', '{}', '{actor}', '{kind}', '{state}', 'Session', now(), now() + interval '1 hour'); \
                 INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, attendance) \
                 VALUES ('{t}', '{}', '{o}', '{near}', '{actor}', '{role}', 'present')",
                Uuid::new_v4(),
                Uuid::new_v4()
            ))
            .await;
        }
        who.push((name, id, becomes));
    }
    let status = async |id: &str| {
        let path = format!("{PEOPLE}/{id}");
        let (_, j) = w.call("GET", &path, &w.manager, None).await;
        j["status"].as_str().unwrap_or_default().to_string()
    };
    // A higher number holds back whoever came less often.
    let number = async |n: i64| {
        w.s.kernel
            .set_tenant_setting(&w.admin, "person.sessions_to_active", json!(n))
            .await
            .unwrap();
    };
    number(4).await;
    jobs.drain(w.admin.tenant).await.unwrap();
    night().await;
    for (name, id, _) in &who {
        let now = if *name == "one more" {
            "active"
        } else {
            "pre_registered"
        };
        assert_eq!(status(id).await, now, "FOUR ASKED: {name}");
    }
    number(3).await;
    night().await;
    for (name, id, becomes) in &who {
        assert_eq!(status(id).await, *becomes, "THREE ASKED: {name}");
    }
}

/// How many sessions a pupil had is read as far as the reader sees the sessions themselves: an archived one is the
/// coordinators' to see, one held at another site is not this site's, even with the pupil's presence noted here.
#[tokio::test]
async fn each_reader_counts_the_sessions_they_see() {
    let Some(w) = world().await else { return };
    let (actor, _) = w.seated(&[("learner", w.near)]).await;
    let id = w.person(w.near, "learner", json!({})).await;
    w.db.exec(&format!(
        "UPDATE individuals SET actor_id = '{actor}' WHERE id = '{id}'"
    ))
    .await;
    let (tenant, near) = (w.admin.tenant.0, w.near);
    for (site, state, times) in [
        (w.near, "done", 1),
        (w.near, "archived", 2),
        (w.far, "done", 4),
    ] {
        for _ in 0..times {
            let [session, provider, presence] = [(); 3].map(|_| Uuid::new_v4());
            w.db.exec(&format!(
                "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, kind, status, title, starts_at, ends_at) \
                 VALUES ('{tenant}', '{session}', '{site}', '{provider}', '{actor}', 'tutorial', '{state}', 'Session', now(), now() + interval '1 hour'); \
                 INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, attendance) \
                 VALUES ('{tenant}', '{presence}', '{session}', '{near}', '{actor}', 'beneficiary', 'present')"
            ))
            .await;
        }
    }
    let network = w.s.auth.issue(w.admin.tenant, w.admin.actor, 3600).unwrap();
    let (_, here) = w.seated(&[("coordinator", w.near)]).await;
    for (reader, sees, who) in [
        (&network, 7, "THE NETWORK'S COORDINATOR"),
        (&w.manager, 5, "A MANAGER, NO ARCHIVED SESSION"),
        (&here, 3, "THE SITE'S COORDINATOR, NO OTHER SITE"),
    ] {
        let (_, j) = w.call("GET", &format!("{PEOPLE}/{id}"), reader, None).await;
        assert_eq!(j["tutorials_attended"], sees, "{who}: {j}");
    }
}

/// `mark_active` is the nightly rule's alone, and takes a waiting pupil only: each layer by itself, whatever the
/// rule's filter let through.
#[tokio::test]
async fn the_rule_alone_marks_a_waiting_pupil() {
    let Some(w) = world().await else { return };
    let rule = kernel::automations::principal_ctx(w.admin.tenant, "pupil_starter");
    let mark = async |ctx: &kernel_api::RequestCtx, id: &str| {
        let id = kernel_api::RecordId(id.parse().unwrap());
        let none = kernel_api::Record::new;
        w.s.kernel
            .command(ctx, "individuals", id, "mark_active", none(), none())
            .await
            .map_or_else(|e| e.reason().code, |_| "marked".into())
    };
    let one =
        async |kind: &str, state: &str| w.person(w.near, kind, json!({ "status": state })).await;
    let waiting = one("learner", "pre_registered").await;
    // A person: refused by the command, and no route leads to it.
    assert_eq!(
        mark(&w.admin, &waiting).await,
        "command.cause_not_allowed",
        "A PERSON RAN IT"
    );
    let path = format!("/v1/commands/individuals/{waiting}/mark_active");
    let (st, j) = w.call("POST", &path, &w.manager, Some(json!({}))).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("command.unknown")),
        "A ROUTE RUNS IT: {j}"
    );
    // The guard: someone the rule reads, and who waits no more.
    assert_eq!(
        mark(&rule, &one("learner", "active").await).await,
        "lifecycle.transition_not_allowed",
        "THE GUARD"
    );
    // The policy: nobody else is there for it.
    for (kind, state) in [
        ("learner", "suspended"),
        ("learner", "archived"),
        ("tutor", "pre_registered"),
    ] {
        let id = one(kind, state).await;
        assert_eq!(
            mark(&rule, &id).await,
            "record.not_found",
            "THE POLICY: {kind} {state}"
        );
    }
    // It has no inbox, and marks who waits.
    let own = kernel_api::ListQuery::default();
    let inbox = w.s.kernel.list(&rule, "inbox", own).await;
    assert!(inbox.map_or(true, |p| p.is_empty()), "AN INBOX");
    assert_eq!(mark(&rule, &waiting).await, "marked");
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

/// Someone who uses the app leaves a line with the time and the kind of device, not one for each request. The listed
/// roles read it on the person; the person, another role and another agency do not.
#[tokio::test]
async fn a_sign_in_leaves_one_line_for_the_listed_roles() {
    let Some(w) = world().await else { return };
    let (actor, tutor) = w.seated(&[("tutor", w.near)]).await;
    let id = w
        .person(w.near, "tutor", json!({ "actor_id": actor }))
        .await;
    let path = format!("/v1/history/individual/{id}/sign-ins");
    let (_, near) = w.seated(&[("coordinator", w.near)]).await;
    let (_, far) = w.seated(&[("coordinator", w.far)]).await;
    let (st, j) = w.call("GET", &path, &near, None).await;
    assert_eq!((st, &j["items"]), (StatusCode::OK, &json!([])), "{j}");
    for _ in 0..3 {
        w.call("GET", PEOPLE, &tutor, None).await;
    }
    w.lines(actor, 1).await;
    let (_, j) = w.call("GET", &path, &near, None).await;
    let l = j["items"].as_array().unwrap();
    assert_eq!(l.len(), 1, "ONE LINE: {j}");
    let mut keys: Vec<&String> = l[0].as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["at", "browser", "device", "os"], "WHAT A LINE SAYS");
    assert_eq!(j["truncated"], json!(false));
    let (st, _) = w.call("GET", &path, &tutor, None).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "SIGN-INS: the person reads them");
    let (st, _) = w.call("GET", &path, &far, None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "SIGN-INS: another site");
    w.listed(json!(["manager"])).await;
    let (st, _) = w.call("GET", &path, &near, None).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "SIGN-INS: a role left out");
    let other = TenantId(Uuid::new_v4());
    w.db.add_tenant(other, true).await;
    w.db.add_org(other, &[(w.near, None)]).await;
    let boss = ActorId(Uuid::new_v4());
    (w.db)
        .bootstrap_member(other, boss, w.near, "manager", &[w.near])
        .await;
    let boss = w.s.auth.issue(other, boss, 3600).unwrap();
    let (st, _) = w.call("GET", &path, &boss, None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "SIGN-INS: another agency");
    let session = "/v1/history/occurrence/00000000-0000-0000-0000-000000000000/sign-ins";
    let (st, _) = w.call("GET", session, &w.manager, None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "a table without them");
}

/// The agency says whose sign-ins are kept, how far apart and how long; older ones are not shown even before they go.
#[tokio::test]
async fn sign_ins_are_kept_as_the_agency_says() {
    let Some(w) = world().await else { return };
    let t = w.admin.tenant;
    let set = async |k: &'static str, v: J| {
        let r = w.s.kernel.set_tenant_setting(&w.admin, k, v).await;
        r.unwrap();
    };
    let note = async |who: Uuid| {
        let c = RequestCtx::user(t, ActorId(who));
        w.s.kernel.note_sign_in(&c, PHONE).await.unwrap()
    };
    let (parent, _) = w.seated(&[("parent", w.near)]).await;
    let (tutor, _) = w.seated(&[("tutor", w.near)]).await;
    assert!(!note(parent).await, "WHOSE: a parent's");
    set("people.sign_in_roles", json!(["parent"])).await;
    assert!(note(parent).await, "WHOSE: a parent's, once listed");
    assert!(!note(tutor).await, "WHOSE: a role taken off the list");
    set("people.sign_in_roles", json!(["tutor"])).await;
    assert!(note(tutor).await);
    assert!(!note(tutor).await, "HOW FAR APART: at once");
    let back = async |spell: &str| {
        w.db.exec(&format!(
            "UPDATE sign_ins SET at = now() - interval '{spell}' WHERE actor_id = '{tutor}'"
        ))
        .await;
    };
    back("20 minutes").await;
    assert!(!note(tutor).await, "HOW FAR APART: before the time");
    set("people.sign_in_every_minutes", json!(15)).await;
    assert!(note(tutor).await, "HOW FAR APART: after the time");
    let id = w
        .person(w.near, "tutor", json!({ "actor_id": tutor }))
        .await;
    let path = format!("/v1/history/individual/{id}/sign-ins");
    let shown = async || {
        let (st, j) = w.call("GET", &path, &w.manager, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        j["items"].as_array().unwrap().len()
    };
    assert_eq!(shown().await, 2);
    back("10 days").await;
    assert_eq!(
        w.s.kernel.purge_sign_ins(t).await.unwrap(),
        0,
        "KEPT: too soon"
    );
    set("people.sign_in_days", json!(9)).await;
    assert_eq!(shown().await, 0, "KEPT: older ones shown");
    assert_eq!(
        w.s.kernel.purge_sign_ins(t).await.unwrap(),
        2,
        "KEPT: the purge"
    );
    set("people.sign_in_days", json!(0)).await;
    assert!(!note(tutor).await, "KEPT: a line with none to keep");
}

/// A page holds the newest, and says when there are more.
#[tokio::test]
async fn a_page_of_sign_ins_says_there_are_more() {
    let Some(w) = world().await else { return };
    let (actor, _) = w.seated(&[("tutor", w.near)]).await;
    let id = w
        .person(w.near, "tutor", json!({ "actor_id": actor }))
        .await;
    w.db.exec(&format!(
        "INSERT INTO sign_ins (tenant_id, id, actor_id, at, device, os, browser) \
         SELECT '{}', gen_random_uuid(), '{actor}', now() - n * interval '1 day', 'phone', 'os' || n, 'app' \
         FROM generate_series(1, 3) n",
        w.admin.tenant.0
    ))
    .await;
    let c = w.admin;
    let l =
        w.s.kernel
            .sign_ins(
                &c,
                "individuals",
                kernel_api::RecordId(id.parse().unwrap()),
                2,
            )
            .await
            .unwrap();
    let days: Vec<&str> = l.items.iter().map(|x| x.os.as_str()).collect();
    assert_eq!(
        (days, l.truncated),
        (vec!["os1", "os2"], true),
        "THE NEWEST"
    );
}

const PHONE: kernel::sign_ins::Used = kernel::sign_ins::Used {
    device: "phone",
    os: "ios",
    browser: "safari",
};

/// Requests sent together leave one line, whichever server they reach.
#[tokio::test]
async fn sign_ins_together_leave_one_line() {
    let Some(w) = world().await else { return };
    let (actor, _) = w.seated(&[("tutor", w.near)]).await;
    let c = RequestCtx::user(w.admin.tenant, ActorId(actor));
    // Each insert waits a moment, so that they overlap.
    w.db.exec(
        "CREATE FUNCTION test_wait() RETURNS trigger LANGUAGE plpgsql AS \
         $$ BEGIN PERFORM pg_sleep(0.2); RETURN NEW; END $$; \
         CREATE TRIGGER test_wait BEFORE INSERT ON sign_ins FOR EACH ROW EXECUTE FUNCTION test_wait()",
    )
    .await;
    let k = &w.s.kernel;
    let (a, b, d, e) = tokio::join!(
        k.note_sign_in(&c, PHONE),
        k.note_sign_in(&c, PHONE),
        k.note_sign_in(&c, PHONE),
        k.note_sign_in(&c, PHONE)
    );
    let left = [a, b, d, e].into_iter().filter(|r| *r.as_ref().unwrap());
    assert_eq!(left.count(), 1, "TOGETHER");
}

/// A database that is slow to write a line keeps no request waiting, and one that refuses it leaves the line to the
/// person's next request.
#[tokio::test]
async fn a_line_that_cannot_be_written_troubles_no_request() {
    let Some(w) = world().await else { return };
    let (actor, tutor) = w.seated(&[("tutor", w.near)]).await;
    let on_insert = |does: &str| {
        format!(
            "CREATE OR REPLACE FUNCTION test_insert() RETURNS trigger LANGUAGE plpgsql AS \
             $$ BEGIN {does}; RETURN NEW; END $$; \
             DROP TRIGGER IF EXISTS test_insert ON sign_ins; \
             CREATE TRIGGER test_insert BEFORE INSERT ON sign_ins FOR EACH ROW EXECUTE FUNCTION test_insert()"
        )
    };
    w.db.exec(&on_insert("RAISE EXCEPTION 'no room'")).await;
    let (st, _) = w.call("GET", PEOPLE, &tutor, None).await;
    assert_eq!(st, StatusCode::OK, "REFUSED");
    // The refusal is known a moment later; a request after it asks again.
    w.db.exec(&on_insert("PERFORM pg_sleep(3)")).await;
    let mut waited = std::time::Duration::ZERO;
    for _ in 0..10 {
        let at = std::time::Instant::now();
        w.call("GET", PEOPLE, &tutor, None).await;
        waited = waited.max(at.elapsed());
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(waited.as_millis() < 2500, "SLOW: {waited:?}");
    w.lines(actor, 1).await;
}

/// A site reads when someone used the apps while they belong there: once they moved, their old record there tells
/// nothing.
#[tokio::test]
async fn a_site_someone_left_reads_no_sign_in() {
    let Some(w) = world().await else { return };
    let (actor, _) = w.seated(&[("tutor", w.near)]).await;
    let record = json!({ "actor_id": actor });
    let old = w.person(w.near, "tutor", record.clone()).await;
    let c = RequestCtx::user(w.admin.tenant, ActorId(actor));
    assert!(w.s.kernel.note_sign_in(&c, PHONE).await.unwrap());
    let (_, near) = w.seated(&[("coordinator", w.near)]).await;
    let (_, far) = w.seated(&[("coordinator", w.far)]).await;
    let shown = async |id: &str, tok: &str| {
        let path = format!("/v1/history/individual/{id}/sign-ins");
        let (st, j) = w.call("GET", &path, tok, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        j["items"].as_array().unwrap().len()
    };
    assert_eq!(shown(&old, &near).await, 1);
    w.db.exec(&format!(
        "UPDATE memberships SET org_unit_id = '{0}', scope = '[\"{0}\"]' WHERE actor_id = '{actor}'",
        w.far
    ))
    .await;
    let new = w.person(w.far, "tutor", record).await;
    assert_eq!(shown(&new, &far).await, 1);
    assert_eq!(shown(&old, &near).await, 0, "A SITE THEY LEFT");
    // Their record stays when their access ends; what they used is the site's to read only until then.
    w.db.exec(&format!(
        "UPDATE memberships SET ends_at = now() - interval '1 minute' WHERE actor_id = '{actor}'"
    ))
    .await;
    assert_eq!(shown(&new, &far).await, 0, "A MEMBERSHIP THAT ENDED");
}

/// Someone who moved from a site to the whole network still belongs to it: whoever reads their record reads their lines.
#[tokio::test]
async fn a_role_above_the_site_belongs_to_it() {
    let Some(w) = world().await else { return };
    let (actor, _) = w.seated(&[("tutor", w.near)]).await;
    let id = w
        .person(w.near, "tutor", json!({ "actor_id": actor }))
        .await;
    let c = RequestCtx::user(w.admin.tenant, ActorId(actor));
    assert!(w.s.kernel.note_sign_in(&c, PHONE).await.unwrap());
    w.db.exec(&format!(
        "UPDATE memberships SET (org_unit_id, scope) = \
         (SELECT org_unit_id, scope FROM memberships WHERE actor_id = '{}') WHERE actor_id = '{actor}'",
        w.admin.actor.0
    ))
    .await;
    let path = format!("/v1/history/individual/{id}/sign-ins");
    let (st, j) = w.call("GET", &path, &w.manager, None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let lines = j["items"].as_array().unwrap().len();
    assert_eq!(lines, 1, "A ROLE ABOVE THE SITE");
}
