//! Planning step 14 (backend part): the history of one record over HTTP (`/v1/history/{entity}/{id}`), and the
//! occurrence on the generic records edge for reads, commands and metadata while creates and plain updates stay the
//! module's. Every refusal is asserted after the positive case on the same data (GQ1).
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
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    net: Uuid,
    admin_id: Uuid,
    site: Uuid,
    admin: String,
    /// A coordinator of another site: sees none of `site`'s sessions.
    other: String,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site, far) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (site, Some(net)), (far, Some(net))])
        .await;
    let (admin, other) = (Uuid::new_v4(), Uuid::new_v4());
    db.bootstrap_member(tenant, ActorId(admin), net, "coordinator", &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(admin), net, "test_admin", &[])
        .await;
    db.bootstrap_member(tenant, ActorId(other), far, "coordinator", &[far])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone())),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let admin_tok = s.auth.issue(tenant, ActorId(admin), 3600).unwrap();
    let other = s.auth.issue(tenant, ActorId(other), 3600).unwrap();
    let admin_id = admin;
    Some(W {
        db,
        s,
        tenant,
        net,
        admin_id,
        site,
        admin: admin_tok,
        other,
    })
}

fn uuid(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

impl W {
    async fn req(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (StatusCode, J) {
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
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn ok(&self, method: &str, path: &str, body: Option<J>) -> J {
        let (st, j) = self.req(method, path, &self.admin.clone(), body).await;
        assert!(st.is_success(), "{method} {path}: {st} {j}");
        j
    }

    /// One session at `site` in the far future (so it can be moved), with a tutor and a child of the scenarios.
    async fn session(&self) -> Uuid {
        let site = json!({ "site": self.site });
        let t = self
            .ok("POST", "/test/scenarios/provider_ready", Some(site.clone()))
            .await;
        let f = self
            .ok("POST", "/test/scenarios/family_with_child", Some(site))
            .await;
        let o = self
            .ok(
                "POST",
                "/v1/occurrences",
                Some(json!({ "site_id": self.site, "provider_id": t["tutor"], "beneficiary_id": f["child"],
                             "title": "Maths", "starts_at": "2100-01-04T16:00:00Z", "ends_at": "2100-01-04T17:00:00Z" })),
            )
            .await;
        uuid(&o["id"])
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

/// A move and a cancel show newest first, each with its state change, its inputs (new slot, reason, detail) and
/// its actor; the create is the oldest entry.
#[tokio::test]
async fn history_lists_commands_with_inputs_newest_first() {
    let Some(w) = world().await else {
        return;
    };
    let id = w.session().await;
    let mv = json!({ "starts_at": "2100-01-05T16:00:00Z", "ends_at": "2100-01-05T17:00:00Z",
                     "reason": "other", "detail": "family trip" });
    w.ok(
        "POST",
        &format!("/v1/records/occurrence/{id}/move"),
        Some(json!({ "inputs": mv })),
    )
    .await;
    w.ok(
        "POST",
        &format!("/v1/records/occurrence/{id}/cancel"),
        Some(json!({ "inputs": { "reason": "site_closed" } })),
    )
    .await;
    let h = w
        .ok("GET", &format!("/v1/history/occurrence/{id}"), None)
        .await;
    let items = h["items"].as_array().unwrap();
    let actions: Vec<&str> = items
        .iter()
        .map(|x| x["action"].as_str().unwrap())
        .collect();
    assert_eq!(actions.first(), Some(&"cancel"), "{h}");
    assert_eq!(actions.get(1), Some(&"move"), "{h}");
    assert_eq!(actions.last(), Some(&"create"), "{h}");
    let (cancel, moved) = (&items[0], &items[1]);
    assert_eq!(
        (&cancel["from_state"], &cancel["to_state"]),
        (&json!("planned"), &json!("cancelled"))
    );
    assert_eq!(cancel["inputs"]["reason"], "site_closed");
    assert_eq!(moved["inputs"]["reason"], "other");
    assert_eq!(moved["inputs"]["detail"], "family trip");
    assert_eq!(
        moved["inputs"]["starts_at"].as_str().map(|s| &s[..16]),
        Some("2100-01-05T16:00")
    );
    assert_eq!(
        (&moved["by_me"], &moved["cause"]),
        (&json!(true), &json!("user"))
    );
    assert_eq!(h["truncated"], false);
    w.done().await;
}

/// The history of a record the caller cannot see answers exactly like a record that does not exist, and an
/// entity the generic edge does not serve like an unknown one.
#[tokio::test]
async fn history_of_a_hidden_record_is_not_found() {
    let Some(w) = world().await else {
        return;
    };
    let id = w.session().await;
    let path = format!("/v1/history/occurrence/{id}");
    w.ok("GET", &path, None).await;
    let hidden = w.req("GET", &path, &w.other.clone(), None).await;
    let missing = w
        .req(
            "GET",
            &format!("/v1/history/occurrence/{}", Uuid::now_v7()),
            &w.other.clone(),
            None,
        )
        .await;
    assert_eq!(
        hidden.0,
        StatusCode::NOT_FOUND,
        "a hidden record's history is not found: {}",
        hidden.1
    );
    assert_eq!(hidden, missing, "hidden and missing answer the same");
    let (st, j) = w
        .req(
            "GET",
            &format!("/v1/history/trail/{id}"),
            &w.admin.clone(),
            None,
        )
        .await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("entity.unknown"))
    );
    w.done().await;
}

/// Occurrences on the generic edge: list with the declared filters and per-row flags, metadata with the commands'
/// inputs, the commands themselves; creates and plain updates are refused and not offered (the module writes them).
#[tokio::test]
async fn occurrence_generic_edge_reads_and_commands_but_never_writes() {
    let Some(w) = world().await else {
        return;
    };
    let id = w.session().await;
    let list = w
        .ok(
            "GET",
            &format!("/v1/records/occurrence?f.site_id={}&sort=starts_at", w.site),
            None,
        )
        .await;
    assert_eq!(list["total"], 1, "{list}");
    assert_eq!(list["items"][0]["_can"]["cancel"], true, "{list}");
    assert_eq!(list["can"]["create"], false, "create is the module's");
    let meta = w.ok("GET", "/v1/meta/occurrence", None).await;
    let names: Vec<&str> = meta["commands"]["cancel"]["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["reason", "reason_id", "detail"], "{meta}");
    // The other site's coordinator sees nothing.
    let (st, j) = w
        .req("GET", "/v1/records/occurrence", &w.other.clone(), None)
        .await;
    assert_eq!((st, &j["total"]), (StatusCode::OK, &json!(0)));
    // Writes stay the module's: refused on the edge, in a preview too.
    let body = json!({ "site_id": w.site, "title": "Forged", "starts_at": "2100-02-01T10:00:00Z",
                       "ends_at": "2100-02-01T11:00:00Z" });
    for (method, path) in [
        ("POST", "/v1/records/occurrence".to_string()),
        ("POST", "/v1/records/occurrence?dry_run=true".to_string()),
        ("PATCH", format!("/v1/records/occurrence/{id}")),
    ] {
        let (st, j) = w
            .req(method, &path, &w.admin.clone(), Some(body.clone()))
            .await;
        assert_eq!(j["code"], "record.module_only", "{method} {path}: {st} {j}");
    }
    let after = w
        .ok("GET", &format!("/v1/records/occurrence/{id}"), None)
        .await;
    assert_eq!(after["title"], "Maths", "nothing written");
    w.done().await;
}

/// Rows are served as the reader may see them (review F1): no actor id, only `by_me`; and an id input that names
/// no reference field (a referent, a staff member the reader may not see) is left out, while the command's other
/// inputs stay.
#[tokio::test]
async fn history_carries_no_other_actors_id() {
    let Some(w) = world().await else {
        return;
    };
    let site = json!({ "site": w.site });
    let t = w
        .ok("POST", "/test/scenarios/provider_ready", Some(site.clone()))
        .await;
    let f = w
        .ok("POST", "/test/scenarios/family_with_child", Some(site))
        .await;
    let (tutor, tutor_tok) = (uuid(&t["tutor"]), t["token"].as_str().unwrap().to_string());
    let o = w
        .ok(
            "POST",
            "/v1/occurrences",
            Some(json!({ "site_id": w.site, "provider_id": tutor, "beneficiary_id": f["child"],
                         "title": "Maths", "starts_at": "2100-01-04T16:00:00Z", "ends_at": "2100-01-04T17:00:00Z" })),
        )
        .await;
    let id = uuid(&o["id"]);
    // The tutor moves their own session; the coordinator reads the history.
    let mv = json!({ "inputs": { "starts_at": "2100-01-05T16:00:00Z", "ends_at": "2100-01-05T17:00:00Z",
                                 "reason": "schedule_change" } });
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/records/occurrence/{id}/move"),
            &tutor_tok,
            Some(mv),
        )
        .await;
    assert!(st.is_success(), "{st} {j}");
    let h = w
        .ok("GET", &format!("/v1/history/occurrence/{id}"), None)
        .await;
    assert_eq!(h["items"][0]["action"], "move", "{h}");
    assert_eq!(h["items"][0]["by_me"], false, "{h}");
    assert!(
        !h.to_string().contains(&tutor.to_string()),
        "history carries another actor's id: {h}"
    );
    let (_, mine) = w
        .req(
            "GET",
            &format!("/v1/history/occurrence/{id}"),
            &tutor_tok,
            None,
        )
        .await;
    assert_eq!(mine["items"][0]["by_me"], true, "{mine}");

    // A pair whose referent changes: `referent_id` is an id input without a reference target, so it is left out.
    let manager = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(manager), w.net, "manager", &[w.net])
        .await;
    let mtok = w.s.auth.issue(w.tenant, ActorId(manager), 3600).unwrap();
    let (st, svc) = w
        .req(
            "POST",
            "/v1/records/service_type",
            &mtok,
            Some(json!({ "name": "Tutoring" })),
        )
        .await;
    assert!(st.is_success(), "{st} {svc}");
    let (st, pair) = w
        .req(
            "POST",
            "/v1/records/engagement",
            &mtok,
            Some(json!({ "site_id": w.site, "title": "Maths pair", "service_type_id": svc["id"],
                         "provider_id": tutor, "beneficiary_id": f["child"], "starts_on": "2099-09-01" })),
        )
        .await;
    assert!(st.is_success(), "{st} {pair}");
    let pid = uuid(&pair["id"]);
    let referent = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(referent), w.site, "referent", &[])
        .await;
    let change = json!({ "inputs": { "referent_id": referent, "end_kind": "reassigned" } });
    let (st, j) = w
        .req(
            "POST",
            &format!("/v1/records/engagement/{pid}/change_referent"),
            &mtok,
            Some(change),
        )
        .await;
    assert!(st.is_success(), "{st} {j}");
    let h = w
        .ok("GET", &format!("/v1/history/engagement/{pid}"), None)
        .await;
    let row = &h["items"][0];
    assert_eq!(
        (&row["action"], &row["inputs"]["end_kind"]),
        (&json!("change_referent"), &json!("reassigned")),
        "{h}"
    );
    assert!(
        row["inputs"].get("referent_id").is_none(),
        "history carries an id input without a target: {h}"
    );
    assert!(
        !h.to_string().contains(&manager.to_string()),
        "history carries another actor's id: {h}"
    );
    w.done().await;
}

/// The history is clamped like lists, by the tenant's `api.page_size_max` (review F2): newest rows first, and
/// `truncated` says more exist.
#[tokio::test]
async fn history_is_clamped_by_the_tenants_page_size() {
    let Some(w) = world().await else {
        return;
    };
    let id = w.session().await;
    let mv = json!({ "inputs": { "starts_at": "2100-01-05T16:00:00Z", "ends_at": "2100-01-05T17:00:00Z",
                                 "reason": "schedule_change" } });
    w.ok(
        "POST",
        &format!("/v1/records/occurrence/{id}/move"),
        Some(mv),
    )
    .await;
    w.ok(
        "POST",
        &format!("/v1/records/occurrence/{id}/cancel"),
        Some(json!({ "inputs": { "reason": "site_closed" } })),
    )
    .await;
    let path = format!("/v1/history/occurrence/{id}");
    let all = w.ok("GET", &path, None).await;
    assert_eq!(
        (all["items"].as_array().unwrap().len(), &all["truncated"]),
        (3, &json!(false)),
        "{all}"
    );
    w.s.kernel
        .set_tenant_setting(
            &RequestCtx::user(w.tenant, ActorId(w.admin_id)),
            "api.page_size_max",
            json!(2),
        )
        .await
        .unwrap();
    let h = w.ok("GET", &path, None).await;
    let actions: Vec<&str> = h["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["action"].as_str().unwrap())
        .collect();
    assert_eq!(
        actions,
        ["cancel", "move"],
        "history not clamped to the page size: {h}"
    );
    assert_eq!(h["truncated"], true, "{h}");
    w.done().await;
}

/// Review of #86 (delta): a trail row whose inputs nest values, like an automation's shadow log
/// (`<flow>@v<n>.shadow`, `{"would": [{"notify": ..., "to": <id>}]}`), is served without them: nested ids cannot be
/// checked against the reader's view, so they are left out (fail closed); scalar inputs stay.
#[tokio::test]
async fn history_leaves_out_nested_inputs_such_as_a_shadow_log() {
    let Some(w) = world().await else {
        return;
    };
    let id = w.session().await;
    let hidden = Uuid::new_v4();
    w.db.exec(&format!(
        "INSERT INTO trail (tenant_id, id, entity, record_id, action, actor_id, subject_id, cause, inputs) VALUES \
         ('{t}', '{r}', 'occurrences', '{id}', 'reminder@v1.shadow', '{a}', '{a}', 'flow', \
          '{{\"would\": [{{\"notify\": \"tell_family\", \"to\": \"{hidden}\", \"channel\": \"sms\"}}], \"note\": \"kept\"}}')",
        t = w.tenant.0,
        r = Uuid::now_v7(),
        a = Uuid::new_v4(),
    ))
    .await;
    let h = w
        .ok("GET", &format!("/v1/history/occurrence/{id}"), None)
        .await;
    let row = h["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["action"] == "reminder@v1.shadow")
        .unwrap_or_else(|| panic!("the shadow row is listed: {h}"))
        .clone();
    assert_eq!(row["inputs"]["note"], "kept", "{row}");
    assert!(
        row["inputs"].get("would").is_none(),
        "history carries a nested input: {row}"
    );
    assert!(
        !h.to_string().contains(&hidden.to_string()),
        "history carries a nested id: {h}"
    );
    w.done().await;
}

/// Review of #86 (delta): an id input that names a reference field is kept for a reader who can see its target and
/// left out for one who cannot (here a room: the coordinator sees the site's rooms, the session's tutor none).
#[tokio::test]
async fn history_keeps_a_reference_input_only_for_who_sees_its_target() {
    let Some(w) = world().await else {
        return;
    };
    let site = json!({ "site": w.site });
    let t = w
        .ok("POST", "/test/scenarios/provider_ready", Some(site.clone()))
        .await;
    let f = w
        .ok("POST", "/test/scenarios/family_with_child", Some(site))
        .await;
    let tutor_tok = t["token"].as_str().unwrap().to_string();
    let o = w
        .ok(
            "POST",
            "/v1/occurrences",
            Some(json!({ "site_id": w.site, "provider_id": t["tutor"], "beneficiary_id": f["child"],
                         "title": "Maths", "starts_at": "2100-01-04T16:00:00Z", "ends_at": "2100-01-04T17:00:00Z" })),
        )
        .await;
    let id = uuid(&o["id"]);
    let room = w
        .ok(
            "POST",
            "/v1/records/classroom",
            Some(json!({ "site_id": w.site, "name": "Room 1", "capacity": 4 })),
        )
        .await;
    let room = uuid(&room["id"]);
    w.db.exec(&format!(
        "INSERT INTO trail (tenant_id, id, entity, record_id, action, actor_id, subject_id, cause, inputs) VALUES \
         ('{t}', '{r}', 'occurrences', '{id}', 'book_room', '{a}', '{a}', 'user', \
          '{{\"classroom_id\": \"{room}\", \"reason\": \"schedule_change\"}}')",
        t = w.tenant.0,
        r = Uuid::now_v7(),
        a = w.admin_id,
    ))
    .await;
    let path = format!("/v1/history/occurrence/{id}");
    let row = |h: &J| {
        h["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["action"] == "book_room")
            .unwrap_or_else(|| panic!("the row is listed: {h}"))
            .clone()
    };
    let seen = w.ok("GET", &path, None).await;
    assert_eq!(
        row(&seen)["inputs"]["classroom_id"],
        json!(room),
        "the coordinator sees the room: {seen}"
    );
    let (st, hidden) = w.req("GET", &path, &tutor_tok, None).await;
    assert_eq!(st, StatusCode::OK, "{hidden}");
    assert_eq!(
        row(&hidden)["inputs"]["reason"],
        "schedule_change",
        "{hidden}"
    );
    assert!(
        row(&hidden)["inputs"].get("classroom_id").is_none(),
        "history carries an id the reader cannot see: {hidden}"
    );
    w.done().await;
}
