//! Generic records edge (back-office test) over HTTP on a real database: list contract (search, filters, sort,
//! paging, total), per-row action flags from policies and lifecycle, field rules, command fields, CSV export,
//! counters, and site scoping enforced by the API (a coordinator is refused another site's learner).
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
    site_a: Uuid,
    site_b: Uuid,
    manager: String,
    coord_a: String,
    /// A coordinator of the whole network: tenant values are set by tenant-wide admins only.
    admin_ctx: RequestCtx,
    /// A manager of another tenant, and a site of that tenant.
    other_manager: String,
    other_site: Uuid,
    tenant: TenantId,
    /// Owner access to the test database (set-up no command can do: timestamps, stored view definitions).
    db: TestDb,
}

async fn world() -> Option<W> {
    world_with(&[]).await
}

/// A world whose kernel reads the pack overlay plus `overlay` (declared platform/pack-scoped limits, H11).
async fn world_with(overlay: &[(&str, J)]) -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site_a, site_b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[
            (net, None, "Network"),
            (site_a, Some(net), "North site"),
            (site_b, Some(net), "South site"),
        ],
    )
    .await;
    let (m, c) = (Uuid::new_v4(), Uuid::new_v4());
    db.bootstrap_member(tenant, ActorId(m), net, "manager", &[])
        .await;
    db.bootstrap_member(tenant, ActorId(c), site_a, "coordinator", &[site_a])
        .await;
    let admin = Uuid::new_v4();
    db.bootstrap_admin(tenant, ActorId(admin), net, &[net])
        .await;
    let other = TenantId(Uuid::new_v4());
    db.add_tenant(other, true).await;
    let (other_site, om) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(other, &[(other_site, None)]).await;
    db.bootstrap_member(other, ActorId(om), other_site, "manager", &[])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new({
            let mut m = man.clone();
            for (k, v) in overlay {
                m.pack_config.insert(k.to_string(), v.clone());
            }
            db.kernel(clock.clone()).with_manifest(&m)
        }),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let manager = s.auth.issue(tenant, ActorId(m), 3600).unwrap();
    let coord_a = s.auth.issue(tenant, ActorId(c), 3600).unwrap();
    let other_manager = s.auth.issue(other, ActorId(om), 3600).unwrap();
    Some(W {
        db,
        tenant,
        s,
        site_a,
        site_b,
        manager,
        coord_a,
        admin_ctx: RequestCtx::user(tenant, ActorId(admin)),
        other_manager,
        other_site,
    })
}

impl W {
    /// A request; a record PATCH, or a command with fields of its own, sent without a `version` goes with the
    /// version the caller reads first (these tests are about other rules; `versions_refuse_stale_and_blind_updates`
    /// sends its versions itself). A record the caller cannot read gets version 0, which no row has: the kernel
    /// answers 404 before comparing it.
    async fn call(
        &self,
        method: &str,
        path: &str,
        tok: &str,
        body: Option<J>,
    ) -> (StatusCode, J, String) {
        let bare = path.split('?').next().unwrap_or(path);
        let parts: Vec<&str> = bare.split('/').collect();
        let record = match (method, parts.as_slice()) {
            ("PATCH", ["", "v1", "records", _, _]) => Some(bare.to_string()),
            ("POST", ["", "v1", "records", e, id, _]) => Some(format!("/v1/records/{e}/{id}")),
            _ => None,
        };
        let body = match (record, body) {
            (Some(rec), Some(J::Object(mut o)))
                if !o.contains_key("version") && o.keys().any(|k| k != "inputs") =>
            {
                let (st, cur, _) = Box::pin(self.exact("GET", &rec, tok, None)).await;
                let v = if st == StatusCode::OK {
                    cur["version"].clone()
                } else {
                    json!(0)
                };
                o.insert("version".into(), v);
                Some(J::Object(o))
            }
            (_, other) => other,
        };
        self.exact(method, path, tok, body).await
    }
    /// A request exactly as given.
    async fn exact(
        &self,
        method: &str,
        path: &str,
        tok: &str,
        body: Option<J>,
    ) -> (StatusCode, J, String) {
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
        let text = String::from_utf8_lossy(&bytes).to_string();
        (st, serde_json::from_str(&text).unwrap_or(J::Null), text)
    }
    /// Status, headers and body text (exports).
    async fn raw(&self, path: &str, tok: &str) -> (StatusCode, axum::http::HeaderMap, String) {
        let req = Request::builder()
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .body(Body::empty())
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let (st, h) = (resp.status(), resp.headers().clone());
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, h, String::from_utf8_lossy(&bytes).to_string())
    }
    async fn cohort(&self, tok: &str, site: Uuid, name: &str) -> String {
        let (st, j, _) = self
            .call(
                "POST",
                "/v1/records/cohort",
                tok,
                Some(json!({ "site_id": site, "name": name })),
            )
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        j["id"].as_str().unwrap().to_string()
    }
    /// Moves a group to `site`. A learner joins a group of their own site only, so a learner in another site's group is
    /// one whose group moved after they joined.
    async fn move_cohort(&self, tok: &str, group: &str, site: Uuid) {
        let path = format!("/v1/records/cohort/{group}");
        let body = json!({ "site_id": site });
        let (st, j, _) = self.call("PATCH", &path, tok, Some(body)).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    async fn learner(&self, tok: &str, site: Uuid, first: &str, last: &str, level: &str) -> J {
        let (st, j, _) = self
            .call(
                "POST",
                "/v1/records/learner",
                tok,
                Some(json!({
                "site_id": site, "first_name": first, "last_name": last, "level": level })),
            )
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        j
    }
}

#[tokio::test]
async fn learner_back_office_contract() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    for (i, (f, l, lv)) in [
        ("Ada", "Brook", "high"),
        ("Ben", "Ortiz", "middle"),
        ("Chen", "Wei", "high"),
        ("Dina", "Ali", "primary"),
    ]
    .iter()
    .enumerate()
    {
        let site = if i % 2 == 0 { w.site_a } else { w.site_b };
        w.learner(&m, site, f, l, lv).await;
    }
    // Paging, total, default sort (last name), search, filter.
    let (_, p1, _) = w.call("GET", "/v1/records/learner?limit=2", &m, None).await;
    assert_eq!(p1["total"], 4);
    assert_eq!(p1["items"].as_array().unwrap().len(), 2);
    assert_eq!(p1["items"][0]["last_name"], "Ali");
    let (_, p2, _) = w
        .call("GET", "/v1/records/learner?limit=2&offset=2", &m, None)
        .await;
    assert_eq!(p2["items"][0]["last_name"], "Ortiz");
    let (_, s, _) = w.call("GET", "/v1/records/learner?q=WE", &m, None).await;
    assert_eq!(s["total"], 1, "{s}");
    let (_, f, _) = w
        .call(
            "GET",
            "/v1/records/learner?f.level=high&sort=-last_name",
            &m,
            None,
        )
        .await;
    assert_eq!(f["total"], 2);
    assert_eq!(f["items"][0]["last_name"], "Wei");
    // The list contract refuses other fields.
    let (st, e, _) = w
        .call("GET", "/v1/records/learner?f.notes=x", &m, None)
        .await;
    assert_eq!(
        (st, e["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("list.not_filterable")
        )
    );
    let (st, e, _) = w
        .call("GET", "/v1/records/learner?sort=notes", &m, None)
        .await;
    assert_eq!(
        (st, e["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("list.not_sortable"))
    );
    // Entities without generic_api are not served.
    let (st, e, _) = w.call("GET", "/v1/records/delegation", &m, None).await;
    assert_eq!(
        (st, e["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("entity.unknown"))
    );

    // Site scoping by the API: the coordinator sees only site A, and gets 404 on a site B learner.
    let c = w.coord_a.clone();
    let (_, cl, _) = w.call("GET", "/v1/records/learner", &c, None).await;
    assert_eq!(cl["total"], 2, "{cl}");
    assert!(
        cl["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|x| x["site_id"] == json!(w.site_a.to_string()))
    );
    let other = p2["items"][0]["id"].as_str().unwrap().to_string(); // Ortiz, site B
    let (st, _, _) = w
        .call("GET", &format!("/v1/records/learner/{other}"), &c, None)
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    for path in [
        format!("/v1/records/learner/{other}/archive"),
        format!("/v1/commands/learners/{other}/archive"),
        format!("/v1/commands/learners/{other}/reactivate"),
    ] {
        let (st, e, _) = w.call("POST", &path, &c, Some(json!({}))).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{path}: {e}");
    }
    // Command inputs travel under `inputs` on the records edge too; a malformed one is refused first (rule R2).
    let (st, e, _) = w
        .call(
            "POST",
            &format!("/v1/records/learner/{other}/archive"),
            &c,
            Some(json!({"inputs": {"why": "x"}})),
        )
        .await;
    assert_eq!(
        (st, e["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("command.input_unknown")
        ),
        "{e}"
    );
    let (st, _, _) = w
        .call(
            "PATCH",
            &format!("/v1/records/learner/{other}"),
            &c,
            Some(json!({"notes": "x"})),
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // ... and cannot create a learner in site B, nor move one of theirs there.
    let (st, _, _) = w
        .call("POST", "/v1/records/learner", &c, Some(json!({"site_id": w.site_b, "first_name": "Eve", "last_name": "Stone", "level": "adult"})))
        .await;
    assert!(
        st == StatusCode::FORBIDDEN || st == StatusCode::NOT_FOUND,
        "{st}"
    );
    // Coordinators do not enrol, even in their own site; the list says so.
    let (st, _, _) = w
        .call("POST", "/v1/records/learner", &c, Some(json!({"site_id": w.site_a, "first_name": "Eve", "last_name": "Stone", "level": "adult"})))
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(cl["can"]["create"], false);
    let mine = cl["items"][0]["id"].as_str().unwrap().to_string();
    // Moving one there is refused like a site that does not exist (org reach, see `org_reach_is_not_found`).
    let (st, e, _) = w
        .call(
            "PATCH",
            &format!("/v1/records/learner/{mine}"),
            &c,
            Some(json!({"site_id": w.site_b})),
        )
        .await;
    assert_eq!(
        (st, e["code"].as_str()),
        (StatusCode::NOT_FOUND, Some("field.ref_not_found")),
        "{e}"
    );

    // Per-row flags: active rows can be archived; an archived row is read-only and can only be reactivated.
    assert_eq!(
        cl["items"][0]["_can"],
        json!({"edit": true, "archive": true, "assign_group": true, "reactivate": false})
    );
    let (st, a, _) = w
        .call(
            "POST",
            &format!("/v1/records/learner/{mine}/archive"),
            &c,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{a}");
    assert_eq!(a["status"], "archived");
    let (_, f2, _) = w
        .call("GET", "/v1/records/learner?f.status=archived", &c, None)
        .await;
    let archived_can =
        json!({"edit": false, "archive": false, "assign_group": false, "reactivate": true});
    assert_eq!(f2["items"][0]["_can"], archived_can);
    // The detail carries the same flags (a form gates on them, not on a compile-time answer).
    let (_, d, _) = w
        .call("GET", &format!("/v1/records/learner/{mine}"), &c, None)
        .await;
    assert_eq!(d["_can"], archived_can, "{d}");
    // Read-only state: a plain update is refused (409) ...
    let (st, e, _) = w
        .call(
            "PATCH",
            &format!("/v1/records/learner/{mine}"),
            &c,
            Some(json!({"notes": "x"})),
        )
        .await;
    assert_eq!(
        (st, e["code"].as_str()),
        (StatusCode::CONFLICT, Some("lifecycle.read_only")),
        "{e}"
    );
    // ... the declared command brings it back, and it is editable again (round trip).
    let (st, r, _) = w
        .call(
            "POST",
            &format!("/v1/records/learner/{mine}/reactivate"),
            &c,
            None,
        )
        .await;
    assert_eq!(
        (st, r["status"].as_str()),
        (StatusCode::OK, Some("active")),
        "{r}"
    );
    let (st, r, _) = w
        .call(
            "PATCH",
            &format!("/v1/records/learner/{mine}"),
            &c,
            Some(json!({"notes": "back"})),
        )
        .await;
    assert_eq!(
        (st, r["notes"].as_str()),
        (StatusCode::OK, Some("back")),
        "{r}"
    );
    let (_, d, _) = w
        .call("GET", &format!("/v1/records/learner/{mine}"), &c, None)
        .await;
    assert_eq!(d["_can"]["edit"], true);
    assert_eq!(d["_can"]["reactivate"], false);
    let (st, _, _) = w
        .call(
            "POST",
            &format!("/v1/records/learner/{mine}/reactivate"),
            &c,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT, "reactivate only from archived");

    // Command fields: assign_group sets group_id only, to a group the caller can see.
    let ben = p2["items"][0]["id"].as_str().unwrap().to_string();
    let g = w.cohort(&m, w.site_b, "Evening group").await;
    let (st, r, _) = w
        .call(
            "POST",
            &format!("/v1/records/learner/{ben}/assign_group"),
            &m,
            Some(json!({"group_id": g})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["group_id"], json!(g));
    let (st, e, _) = w
        .call(
            "POST",
            &format!("/v1/records/learner/{ben}/assign_group"),
            &m,
            Some(json!({"notes": "x"})),
        )
        .await;
    assert_eq!(
        (st, e["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("command.field_not_allowed")
        )
    );

    // Field rules: missing, too short, option, format; and the metadata clients read.
    for (body, code) in [
        (
            json!({"site_id": w.site_a, "first_name": "Al", "level": "high"}),
            "field.missing",
        ),
        (
            json!({"site_id": w.site_a, "first_name": "A", "last_name": "Bee", "level": "high"}),
            "field.too_short",
        ),
        (
            json!({"site_id": w.site_a, "first_name": "Al", "last_name": "Bee", "level": "phd"}),
            "field.not_an_option",
        ),
        (
            json!({"site_id": w.site_a, "first_name": "Al", "last_name": "Bee", "level": "high", "email": "nope"}),
            "field.bad_format",
        ),
    ] {
        let (st, e, _) = w.call("POST", "/v1/records/learner", &m, Some(body)).await;
        assert_eq!(
            (st, e["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code)),
            "{e}"
        );
    }
    let (_, meta, _) = w.call("GET", "/v1/meta/learner", &m, None).await;
    let level = meta["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "level")
        .unwrap();
    assert_eq!(level["required"], true);
    assert_eq!(
        level["options"][2],
        json!({"value": "high", "label": "High school"})
    );

    // Counter and export (current filters, labels, every page).
    let (_, n, _) = w
        .call("GET", "/v1/records/learner/count?f.level=high", &m, None)
        .await;
    assert_eq!(n["total"], 2);
    // Grouped counts (KPI cards): same filters and access, one request; only filterable text fields.
    let sum = |j: &serde_json::Value, f: &str| -> i64 {
        j["by"][f]
            .as_object()
            .unwrap()
            .values()
            .map(|v| v.as_i64().unwrap())
            .sum()
    };
    for who in [&m, &c] {
        let (st, g, _) = w
            .call(
                "GET",
                "/v1/records/learner/count?by=level,status",
                who,
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(sum(&g, "level"), g["total"].as_i64().unwrap());
        assert_eq!(sum(&g, "status"), g["total"].as_i64().unwrap());
    }
    let (_, gm, _) = w
        .call("GET", "/v1/records/learner/count?by=level", &m, None)
        .await;
    let (_, gc, _) = w
        .call("GET", "/v1/records/learner/count?by=level", &c, None)
        .await;
    assert!(
        sum(&gc, "level") < sum(&gm, "level"),
        "coordinator counts include another site"
    );
    let (st, _, _) = w
        .call("GET", "/v1/records/learner/count?by=first_name", &m, None)
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    let (st, _, csv) = w
        .call(
            "GET",
            "/v1/records/learner/export.csv?f.level=high&fields=last_name,level",
            &m,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        csv,
        "\"Last name\",\"Level\"\r\n\"Brook\",\"High school\"\r\n\"Wei\",\"High school\"\r\n"
    );
    let (_, _, ccsv) = w
        .call(
            "GET",
            "/v1/records/learner/export.csv?fields=last_name",
            &c,
            None,
        )
        .await;
    assert!(
        !ccsv.contains("Ortiz") && !ccsv.contains("Ali"),
        "export leaks other sites: {ccsv}"
    );
}

/// References (`ref:` fields) are checked against what the caller may see of the target: an unknown id, another
/// tenant's id or a group of a site the caller does not reach is 404 `field.ref_not_found`, on create, update
/// and command alike. A plain update sets only the blueprint's `update.fields` (the rest through commands).
#[tokio::test]
async fn references_and_update_allow_list() {
    let Some(w) = world().await else { return };
    let (m, c) = (w.manager.clone(), w.coord_a.clone());
    let a = w.learner(&m, w.site_a, "Ada", "Brook", "high").await;
    let a = a["id"].as_str().unwrap().to_string();
    let g_a = w.cohort(&m, w.site_a, "Group A").await;
    let g_b = w.cohort(&m, w.site_b, "Group B").await;
    let foreign_group = w
        .cohort(&w.other_manager.clone(), w.other_site, "Elsewhere")
        .await;
    let not_found = |st: StatusCode, e: &J, field: &str| {
        assert_eq!(
            (st, e["code"].as_str(), e["params"]["field"].as_str()),
            (
                StatusCode::NOT_FOUND,
                Some("field.ref_not_found"),
                Some(field)
            ),
            "{e}"
        );
    };
    let assign = format!("/v1/records/learner/{a}/assign_group");
    for g in [Uuid::new_v4().to_string(), foreign_group.clone()] {
        let (st, e, _) = w
            .call("POST", &assign, &m, Some(json!({"group_id": g})))
            .await;
        not_found(st, &e, "group_id");
    }
    // The coordinator of site A does not see site B's group.
    let (st, e, _) = w
        .call("POST", &assign, &c, Some(json!({"group_id": g_b})))
        .await;
    not_found(st, &e, "group_id");
    let (st, r, _) = w
        .call("POST", &assign, &c, Some(json!({"group_id": g_a})))
        .await;
    assert_eq!(
        (st, r["group_id"].as_str()),
        (StatusCode::OK, Some(g_a.as_str())),
        "{r}"
    );
    // Org units: another tenant's site does not exist here (create and update).
    let (st, e, _) = w
        .call("POST", "/v1/records/learner", &m, Some(json!({"site_id": w.other_site, "first_name": "Eve", "last_name": "Stone", "level": "adult"})))
        .await;
    not_found(st, &e, "site_id");
    let (st, e, _) = w
        .call(
            "PATCH",
            &format!("/v1/records/learner/{a}"),
            &m,
            Some(json!({"site_id": w.other_site})),
        )
        .await;
    not_found(st, &e, "site_id");
    let (st, e, _) = w
        .call(
            "POST",
            "/v1/records/cohort",
            &m,
            Some(json!({"site_id": Uuid::new_v4(), "name": "Ghost"})),
        )
        .await;
    not_found(st, &e, "site_id");
    // Update allow-list: the group goes through its command, the status through the lifecycle, the creation
    // time is the kernel's.
    for (field, v) in [
        ("group_id", json!(g_a)),
        ("status", json!("archived")),
        ("created_at", json!("2020-01-01T00:00:00Z")),
    ] {
        let (st, e, _) = w
            .call(
                "PATCH",
                &format!("/v1/records/learner/{a}"),
                &m,
                Some(json!({ field: v })),
            )
            .await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{field}: {e}");
        assert!(
            ["field.not_updatable", "field.kernel_owned"].contains(&e["code"].as_str().unwrap()),
            "{field}: {e}"
        );
    }
    let (st, e, _) = w
        .call("POST", "/v1/records/learner", &m, Some(json!({"site_id": w.site_a, "first_name": "Eve", "last_name": "Stone", "level": "adult", "created_at": "2020-01-01T00:00:00Z"})))
        .await;
    assert_eq!(
        (st, e["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("field.kernel_owned")),
        "{e}"
    );
    let (st, r, _) = w
        .call(
            "PATCH",
            &format!("/v1/records/learner/{a}"),
            &m,
            Some(json!({"notes": "ok", "level": "adult"})),
        )
        .await;
    assert_eq!(
        (st, r["level"].as_str()),
        (StatusCode::OK, Some("adult")),
        "{r}"
    );
    let (_, meta, _) = w.call("GET", "/v1/meta/learner", &m, None).await;
    assert!(
        meta["update_fields"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f != "group_id")
    );
    let email = meta["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["rules"]["format"] == "email")
        .unwrap();
    assert_eq!(
        email["format_pattern"].as_str(),
        manifest::format_pattern("email"),
        "one source for the format"
    );
}

/// Another tenant sees nothing of this one through the generic edge; search treats LIKE metacharacters as text;
/// a coordinator's search stays inside their sites.
#[tokio::test]
async fn tenant_isolation_and_search_text() {
    let Some(w) = world().await else { return };
    let (m, c, o) = (
        w.manager.clone(),
        w.coord_a.clone(),
        w.other_manager.clone(),
    );
    let a = w.learner(&m, w.site_a, "Pct", "Fifty%Off", "high").await;
    w.learner(&m, w.site_a, "Und", "Snake_Case", "high").await;
    w.learner(&m, w.site_a, "Bsl", "Back\\Slash", "high").await;
    w.learner(&m, w.site_a, "Plain", "Fiftyxoff", "high").await;
    w.learner(&m, w.site_a, "Plain", "Snakeycase", "high").await;
    w.learner(&m, w.site_b, "Zed", "Faraway", "middle").await;
    let a = a["id"].as_str().unwrap().to_string();
    // Cross-tenant: empty list, zero counts, 404 on the record and its commands, empty export.
    let (_, l, _) = w.call("GET", "/v1/records/learner", &o, None).await;
    assert_eq!(
        (l["total"].as_i64(), l["items"].as_array().map(Vec::len)),
        (Some(0), Some(0)),
        "{l}"
    );
    let (_, n, _) = w
        .call("GET", "/v1/records/learner/count?by=level", &o, None)
        .await;
    assert_eq!(n["total"], 0);
    for (method, path, body) in [
        ("GET", format!("/v1/records/learner/{a}"), None),
        (
            "PATCH",
            format!("/v1/records/learner/{a}"),
            Some(json!({"notes": "x"})),
        ),
        ("POST", format!("/v1/records/learner/{a}/archive"), None),
    ] {
        let (st, e, _) = w.call(method, &path, &o, body).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{method} {path}: {e}");
    }
    let (_, _, csv) = w
        .raw("/v1/records/learner/export.csv?fields=last_name", &o)
        .await;
    assert_eq!(csv.lines().count(), 1, "header only: {csv}");
    // LIKE metacharacters are literal text.
    for (q, want) in [
        ("%25", "Fifty%Off"),
        ("y%25o", "Fifty%Off"),
        ("e_c", "Snake_Case"),
        ("k%5CS", "Back\\Slash"),
    ] {
        let (st, r, _) = w
            .call("GET", &format!("/v1/records/learner?q={q}"), &m, None)
            .await;
        assert_eq!(st, StatusCode::OK);
        let names: Vec<&str> = r["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["last_name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec![want], "q={q}");
    }
    // Coordinator search: a site-B name matches nothing for the site-A coordinator, everything for the manager.
    let (_, r, _) = w
        .call("GET", "/v1/records/learner?q=faraway", &c, None)
        .await;
    assert_eq!(r["total"], 0, "{r}");
    let (_, r, _) = w
        .call("GET", "/v1/records/learner/count?q=faraway", &c, None)
        .await;
    assert_eq!(r["total"], 0, "{r}");
    let (_, r, _) = w
        .call("GET", "/v1/records/learner?q=faraway", &m, None)
        .await;
    assert_eq!(r["total"], 1, "{r}");
}

/// Page sizes follow the kernel's declared list limits and the tenant's `api.page_size_max`; the export cap is a
/// declared limit (`records.export_max_rows`, pack overlay here), and a capped export says so.
#[tokio::test]
async fn list_and_export_limits_are_config() {
    let Some(w) = world_with(&[
        ("records.export_max_rows", json!(2)),
        // Platform-scoped in the registry; set through the kernel's overlay only to observe it with 3 rows.
        ("kernel.list_limit_default", json!(2)),
    ])
    .await
    else {
        return;
    };
    let m = w.manager.clone();
    for (f, l) in [("Ann", "Abel"), ("Bob", "Baker"), ("Cid", "Cole")] {
        w.learner(&m, w.site_a, f, l, "high").await;
    }
    let (_, r, _) = w.call("GET", "/v1/records/learner", &m, None).await;
    assert_eq!(
        (r["items"].as_array().unwrap().len(), r["total"].as_i64()),
        (2, Some(3)),
        "declared default page"
    );
    let (_, r, _) = w
        .call("GET", "/v1/records/learner?limit=50", &m, None)
        .await;
    assert_eq!(r["items"].as_array().unwrap().len(), 3);
    w.s.kernel
        .set_tenant_setting(&w.admin_ctx, "api.page_size_max", json!(1))
        .await
        .unwrap();
    let (_, r, _) = w
        .call("GET", "/v1/records/learner?limit=50", &m, None)
        .await;
    assert_eq!(
        r["items"].as_array().unwrap().len(),
        1,
        "tenant max clamps the client"
    );
    let (_, r, _) = w.call("GET", "/v1/records/learner", &m, None).await;
    assert_eq!(
        r["items"].as_array().unwrap().len(),
        1,
        "tenant max clamps the default"
    );
    let (st, h, csv) = w
        .raw("/v1/records/learner/export.csv?fields=last_name", &m)
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(csv.lines().count(), 3, "header + capped rows: {csv}");
    assert_eq!(
        h.get("x-export-truncated").and_then(|v| v.to_str().ok()),
        Some("3"),
        "the cut is signalled with the full count"
    );
    let (_, h, csv) = w
        .raw("/v1/records/learner/export.csv?fields=last_name&q=Abel", &m)
        .await;
    assert_eq!(
        (csv.lines().count(), h.get("x-export-truncated")),
        (2, None)
    );
}

/// `ref: org_unit` is checked against the caller's org reach (the org-unit view), not only the tenant: for a
/// coordinator of site A, site B answers exactly like a site that does not exist (404 `field.ref_not_found`), on
/// create and on update, so the API does not tell them which other sites exist.
#[tokio::test]
async fn org_reach_is_not_found() {
    let Some(w) = world().await else { return };
    let (m, c) = (w.manager.clone(), w.coord_a.clone());
    let a = w.learner(&m, w.site_a, "Ada", "Brook", "high").await;
    let a = a["id"].as_str().unwrap().to_string();
    let answer = |st: StatusCode, e: &J| {
        (
            st,
            e["code"].as_str().map(str::to_string),
            e["params"]["field"].clone(),
        )
    };
    let expected = (
        StatusCode::NOT_FOUND,
        Some("field.ref_not_found".to_string()),
        json!("site_id"),
    );
    for site in [w.site_b, Uuid::new_v4()] {
        // Create (coordinators create cohorts in their own sites).
        let (st, e, _) = w
            .call(
                "POST",
                "/v1/records/cohort",
                &c,
                Some(json!({"site_id": site, "name": "Ghost"})),
            )
            .await;
        assert_eq!(answer(st, &e), expected, "create, site {site}: {e}");
        // Update of a record they may edit.
        let (st, e, _) = w
            .call(
                "PATCH",
                &format!("/v1/records/learner/{a}"),
                &c,
                Some(json!({"site_id": site})),
            )
            .await;
        assert_eq!(answer(st, &e), expected, "update, site {site}: {e}");
    }
    // Inside the reach it works, and the manager reaches every site.
    w.cohort(&c, w.site_a, "Own group").await;
    let (st, r, _) = w
        .call(
            "PATCH",
            &format!("/v1/records/learner/{a}"),
            &m,
            Some(json!({"site_id": w.site_b})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    // The org-unit list is the same reach (the picker searches it).
    let (_, u, _) = w.call("GET", "/v1/records/org_unit", &c, None).await;
    assert_eq!(u["total"], 1, "{u}");
    assert_eq!(u["items"][0]["name"], "North site");
    let (_, u, _) = w.call("GET", "/v1/records/org_unit?q=site", &m, None).await;
    assert_eq!(u["total"], 2, "{u}");
}

/// A client never chooses a record's id, on any entity, create list or not: ids are unique per tenant, so a chosen
/// id of a hidden record would answer 409 `record.duplicate` and a fresh one 201 (an existence oracle, GA17).
/// Every chosen id, hidden, fresh or on a create-listed entity, written or previewed, gets the same refusal.
/// A chosen id is refused with the create's other field refusals, not instead of them (planning step 5): a body
/// with an id and a first name too short answers both, as a preview and as the write.
#[tokio::test]
async fn a_chosen_id_is_answered_with_the_other_field_refusals() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let body = json!({"id": Uuid::new_v4().to_string(), "site_id": w.site_a, "first_name": "Z",
        "last_name": "Stone", "level": "adult"});
    for q in ["", "?dry_run=true"] {
        let (st, e, _) = w
            .call(
                "POST",
                &format!("/v1/records/learner{q}"),
                &m,
                Some(body.clone()),
            )
            .await;
        let each: Vec<(String, String)> = e["errors"]
            .as_array()
            .unwrap_or_else(|| panic!("no errors list: {e}"))
            .iter()
            .map(|x| {
                (
                    x["code"].as_str().unwrap_or_default().to_string(),
                    x["params"]["field"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                )
            })
            .collect();
        assert_eq!(
            (st, each),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                vec![
                    ("field.not_creatable".to_string(), "id".to_string()),
                    ("field.too_short".to_string(), "first_name".to_string()),
                ]
            ),
            "{q}: a chosen id hid the create's other field refusals: {e}"
        );
    }
}

#[tokio::test]
async fn a_client_chosen_id_is_refused_on_every_create() {
    let Some(w) = world().await else { return };
    let (m, c) = (w.manager.clone(), w.coord_a.clone());
    let hidden = w.cohort(&m, w.site_b, "Hidden group").await;
    let (st, _, _) = w
        .call("GET", &format!("/v1/records/cohort/{hidden}"), &c, None)
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "the coordinator does not see it");
    let fresh = Uuid::new_v4().to_string();
    let refused = (
        StatusCode::UNPROCESSABLE_ENTITY,
        Some("field.not_creatable".to_string()),
        Some("id".to_string()),
    );
    let cases = [
        (
            "cohort",
            json!({"id": hidden, "site_id": w.site_a, "name": "Probe"}),
        ),
        (
            "cohort",
            json!({"id": fresh, "site_id": w.site_a, "name": "Probe"}),
        ),
        (
            "learner",
            json!({"id": fresh, "site_id": w.site_a, "first_name": "Eve",
            "last_name": "Stone", "level": "adult"}),
        ),
    ];
    for (entity, body) in &cases {
        for q in ["", "?dry_run=true"] {
            let (st, e, _) = w
                .call(
                    "POST",
                    &format!("/v1/records/{entity}{q}"),
                    &c,
                    Some(body.clone()),
                )
                .await;
            assert_eq!(
                (
                    st,
                    e["code"].as_str().map(str::to_string),
                    e["params"]["field"].as_str().map(str::to_string)
                ),
                refused,
                "a client-chosen id reached the kernel's create: {entity}{q} {body} -> {e}"
            );
        }
    }
    // Nothing was written under the chosen id, and without one the create goes through with the server's id.
    for entity in ["cohort", "learner"] {
        let (st, _, _) = w
            .call("GET", &format!("/v1/records/{entity}/{fresh}"), &m, None)
            .await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "{entity} created under the chosen id"
        );
    }
    let own = w.cohort(&c, w.site_a, "Own group").await;
    assert_ne!(own, fresh);
    assert_ne!(own, hidden);
}

/// Create takes only the blueprint's `create.fields`: the group is set through `assign_group`, never at create.
#[tokio::test]
async fn create_allow_list() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let g = w.cohort(&m, w.site_a, "Group A").await;
    let (st, e, _) = w
        .call(
            "POST",
            "/v1/records/learner",
            &m,
            Some(json!({"site_id": w.site_a, "first_name": "Eve",
            "last_name": "Stone", "level": "adult", "group_id": g})),
        )
        .await;
    assert_eq!(
        (st, e["code"].as_str(), e["params"]["field"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("field.not_creatable"),
            Some("group_id")
        ),
        "{e}"
    );
    let (_, meta, _) = w.call("GET", "/v1/meta/learner", &m, None).await;
    let create: Vec<&str> = meta["create_fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap())
        .collect();
    let update: Vec<&str> = meta["update_fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap())
        .collect();
    let (mut c2, mut u2) = (create.clone(), update.clone());
    c2.sort();
    u2.sort();
    assert_eq!(c2, u2, "create and update allow the same fields");
    assert!(!create.contains(&"group_id"));
}

/// Read model (H8): reference labels are declared columns the kernel sets on every write of the reference and
/// rewrites when the target's display changes; nobody writes them. Computed columns come from the blueprint's
/// closed expression; counts of related records only count what the caller sees. Each is sortable or filterable
/// only when the list contract says so.
#[tokio::test]
async fn reference_labels_and_computed_columns() {
    let Some(w) = world().await else { return };
    let (m, c) = (w.manager.clone(), w.coord_a.clone());
    let ga = w.cohort(&m, w.site_a, "Group A").await;
    let a = w.learner(&m, w.site_a, "Ada", "Brook", "high").await;
    let b = w.learner(&m, w.site_b, "Ben", "Ortiz", "middle").await;
    assert_eq!(a["site_label"], "North site", "{a}");
    assert_eq!(a["full_name"], "Ada Brook");
    assert_eq!(a["group_label"], J::Null);
    let (a, b) = (
        a["id"].as_str().unwrap().to_string(),
        b["id"].as_str().unwrap().to_string(),
    );
    // One group for learners of two sites; it ends at the first learner's.
    for (id, site) in [(&b, w.site_b), (&a, w.site_a)] {
        w.move_cohort(&m, &ga, site).await;
        let (st, r, _) = w
            .call(
                "POST",
                &format!("/v1/records/learner/{id}/assign_group"),
                &m,
                Some(json!({"group_id": ga})),
            )
            .await;
        assert_eq!(
            (st, r["group_label"].as_str()),
            (StatusCode::OK, Some("Group A")),
            "{r}"
        );
    }
    // The target's display changes: every copy follows, in the same transaction.
    let (st, r, _) = w
        .call(
            "PATCH",
            &format!("/v1/records/cohort/{ga}"),
            &m,
            Some(json!({"name": "Morning group"})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let (_, l, _) = w
        .call("GET", "/v1/records/learner?sort=group_label", &m, None)
        .await;
    let labels: Vec<&J> = l["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| &x["group_label"])
        .collect();
    assert_eq!(
        labels,
        vec![&json!("Morning group"), &json!("Morning group")],
        "label copies follow the target: {l}"
    );
    // A cleared reference clears its label; a moved record gets the new site's.
    let (_, r, _) = w
        .call(
            "POST",
            &format!("/v1/records/learner/{a}/assign_group"),
            &m,
            Some(json!({"group_id": null})),
        )
        .await;
    assert_eq!(r["group_label"], J::Null, "{r}");
    let (_, r, _) = w
        .call(
            "PATCH",
            &format!("/v1/records/learner/{a}"),
            &m,
            Some(json!({"site_id": w.site_b})),
        )
        .await;
    assert_eq!(r["site_label"], "South site", "{r}");
    w.call(
        "PATCH",
        &format!("/v1/records/learner/{a}"),
        &m,
        Some(json!({"site_id": w.site_a})),
    )
    .await;
    w.call(
        "POST",
        &format!("/v1/records/learner/{a}/assign_group"),
        &m,
        Some(json!({"group_id": ga})),
    )
    .await;
    // Nobody writes a read-model column (labels, computed).
    for (path, body) in [
        (
            "/v1/records/cohort".to_string(),
            json!({"site_id": w.site_a, "name": "Fake", "site_label": "Elsewhere"}),
        ),
        (
            "/v1/records/learner".to_string(),
            json!({"site_id": w.site_a, "first_name": "Eve", "last_name": "Stone", "level": "adult", "full_name": "X"}),
        ),
    ] {
        let (st, e, _) = w.call("POST", &path, &m, Some(body)).await;
        assert_eq!(
            (st, e["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some("field.kernel_owned")),
            "{e}"
        );
    }
    let (st, e, _) = w
        .call(
            "PATCH",
            &format!("/v1/records/cohort/{ga}"),
            &m,
            Some(json!({"site_label": "Elsewhere"})),
        )
        .await;
    assert_eq!(
        (st, e["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("field.kernel_owned")),
        "{e}"
    );
    // Sort by computed and label columns, as declared.
    let (st, l, _) = w
        .call("GET", "/v1/records/learner?sort=-full_name", &m, None)
        .await;
    assert_eq!(
        (st, l["items"][0]["full_name"].as_str()),
        (StatusCode::OK, Some("Ben Ortiz")),
        "{l}"
    );
    let (st, _, _) = w
        .call(
            "GET",
            "/v1/records/learner?f.full_name=Ada%20Brook",
            &m,
            None,
        )
        .await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "full_name is not declared filterable"
    );
    // Counts: the manager sees both learners of the group, the site-A coordinator only the one at site A.
    let count_of = |j: &J| {
        j["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["id"] == json!(ga))
            .unwrap()["learner_count"]
            .clone()
    };
    let (_, gm, _) = w
        .call("GET", "/v1/records/cohort?sort=-learner_count", &m, None)
        .await;
    assert_eq!(count_of(&gm), json!(2), "{gm}");
    let (_, gc, _) = w.call("GET", "/v1/records/cohort", &c, None).await;
    assert_eq!(
        count_of(&gc),
        json!(1),
        "the coordinator counts a learner they cannot see: {gc}"
    );
    w.cohort(&m, w.site_a, "Empty group").await;
    let (_, gm, _) = w
        .call("GET", "/v1/records/cohort?sort=learner_count", &m, None)
        .await;
    assert_eq!(gm["items"][0]["learner_count"], 0, "{gm}");
    let (st, _, _) = w
        .call("GET", "/v1/records/cohort?f.learner_count=0", &m, None)
        .await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "learner_count is not declared filterable"
    );
    // The meta says which column carries a reference's label, and what the read model holds.
    let (_, meta, _) = w.call("GET", "/v1/meta/learner", &m, None).await;
    let group = meta["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "group_id")
        .unwrap();
    assert_eq!(
        (group["ref"].as_str(), group["label_column"].as_str()),
        (Some("cohort"), Some("group_label"))
    );
    let kinds: Vec<&str> = meta["read_model"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, vec!["label", "label", "computed"]);
}

/// A stored reference label never shows more than its target would: a site-A learner is in a group
/// that moved to site B; the site-A coordinator sees the learner but not the group, so its label reads as null in the
/// detail, the list, the response of their own write, and sorting on it reveals no order (S66).
#[tokio::test]
async fn labels_follow_the_readers_view() {
    let Some(w) = world().await else { return };
    let (m, c) = (w.manager.clone(), w.coord_a.clone());
    let secret = w.cohort(&m, w.site_a, "Aaa secret south group").await;
    let visible = w.cohort(&m, w.site_a, "Mmm north group").await;
    let x = w.learner(&m, w.site_a, "Xavi", "Hidden", "high").await;
    let y = w.learner(&m, w.site_a, "Yara", "Shown", "high").await;
    let (x, y) = (
        x["id"].as_str().unwrap().to_string(),
        y["id"].as_str().unwrap().to_string(),
    );
    for (id, g) in [(&x, &secret), (&y, &visible)] {
        let (st, r, _) = w
            .call(
                "POST",
                &format!("/v1/records/learner/{id}/assign_group"),
                &m,
                Some(json!({ "group_id": g })),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{r}");
    }
    w.move_cohort(&m, &secret, w.site_b).await;
    // The coordinator cannot see the group itself ...
    let (st, _, _) = w
        .call("GET", &format!("/v1/records/cohort/{secret}"), &c, None)
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // ... so neither its label through the learner: detail, list, sorted list, a write's response.
    let (_, d, _) = w
        .call("GET", &format!("/v1/records/learner/{x}"), &c, None)
        .await;
    assert_eq!(d["group_label"], J::Null, "hidden label in the detail: {d}");
    assert_eq!(
        d["group_id"],
        json!(secret),
        "the reference itself stays (it is the learner's field)"
    );
    let (_, l, _) = w
        .call("GET", "/v1/records/learner?sort=group_label", &c, None)
        .await;
    let rows: Vec<(String, J)> = l["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["id"].as_str().unwrap().to_string(),
                r["group_label"].clone(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        vec![(y.clone(), json!("Mmm north group")), (x.clone(), J::Null)],
        "hidden label in the list, or the sort order follows it: {l}"
    );
    let (_, r, _) = w
        .call(
            "PATCH",
            &format!("/v1/records/learner/{x}"),
            &c,
            Some(json!({"notes": "seen"})),
        )
        .await;
    assert_eq!(
        r["group_label"],
        J::Null,
        "hidden label in a write's response: {r}"
    );
    // The manager sees the group, so its label.
    let (_, d, _) = w
        .call("GET", &format!("/v1/records/learner/{x}"), &m, None)
        .await;
    assert_eq!(d["group_label"], "Aaa secret south group");
    let (_, l, _) = w
        .call("GET", "/v1/records/learner?sort=group_label", &m, None)
        .await;
    assert_eq!(l["items"][0]["id"], json!(x), "{l}");
}

/// G-PCW-38: an export takes the computed columns the list shows (labels, a computed name), headed in the reader's
/// language, and holds for each what that reader reads in the list: a group of a site they do not see is an empty
/// cell, a learner of that site no row.
#[tokio::test]
async fn the_export_holds_what_the_reader_s_list_shows() {
    let Some(w) = world().await else { return };
    let (m, c) = (w.manager.clone(), w.coord_a.clone());
    // A learner joins a group of their own site; two are left in one that moved to the other site.
    let south = w.cohort(&m, w.site_a, "South group").await;
    let north = w.cohort(&m, w.site_b, "North group").await;
    let mut ids = vec![];
    for (site, last) in [
        (w.site_a, "Ash"),
        (w.site_a, "Birch"),
        (w.site_b, "Cedar"),
        (w.site_b, "Dune"),
    ] {
        let l = w.learner(&m, site, "Kim", last, "high").await;
        ids.push(l["id"].as_str().unwrap().to_string());
    }
    for (id, g, moved_to) in [
        (&ids[0], &south, Some(w.site_b)),
        (&ids[3], &north, Some(w.site_a)),
        (&ids[1], &north, None),
        (&ids[2], &south, None),
    ] {
        let path = format!("/v1/records/learner/{id}/assign_group");
        let (st, r, _) = w
            .call("POST", &path, &m, Some(json!({ "group_id": g })))
            .await;
        assert_eq!(st, StatusCode::OK, "{r}");
        if let Some(site) = moved_to {
            w.move_cohort(&m, g, site).await;
        }
    }
    let path =
        "/v1/records/learner/export.csv?fields=full_name,site_label,group_label,level&locale=fr";
    let (st, _, csv) = w.raw(path, &m).await;
    assert_eq!(st, StatusCode::OK, "A LIST COLUMN IS NOT EXPORTED: {csv}");
    assert_eq!(
        csv.lines().next(),
        Some(r#""Nom","Site","Groupe","Niveau""#),
        "THE HEADERS ARE NOT IN THE READER'S LANGUAGE"
    );
    let rows = |csv: &str| csv.lines().skip(1).map(str::to_string).collect::<Vec<_>>();
    assert_eq!(
        rows(&csv),
        [
            r#""Kim Ash","North site","South group","Lycée""#,
            r#""Kim Birch","North site","North group","Lycée""#,
            r#""Kim Cedar","South site","South group","Lycée""#,
            r#""Kim Dune","South site","North group","Lycée""#,
        ]
    );
    let (st, _, csv) = w.raw(path, &c).await;
    assert_eq!(st, StatusCode::OK, "{csv}");
    assert!(
        !csv.contains("Cedar"),
        "THE FILE HOLDS A ROW OUT OF REACH: {csv}"
    );
    assert!(
        !csv.contains("South"),
        "THE FILE NAMES A HIDDEN GROUP: {csv}"
    );
    assert_eq!(
        rows(&csv),
        [
            r#""Kim Ash","North site","","Lycée""#,
            r#""Kim Birch","North site","North group","Lycée""#,
        ]
    );
    // A count is each reader's own: the coordinator's leaves out the learner of the other site.
    let path = "/v1/records/cohort/export.csv?fields=name,learner_count";
    let (_, _, csv) = w.raw(path, &m).await;
    assert!(csv.contains(r#""South group","2""#), "{csv}");
    assert!(csv.contains(r#""North group","2""#), "{csv}");
    let (_, _, csv) = w.raw(path, &c).await;
    assert!(
        csv.contains(r#""North group","1""#),
        "THE FILE COUNTS A LEARNER OUT OF REACH: {csv}"
    );
    // A name that is no column of the list.
    let (st, _, e) = w
        .raw(
            "/v1/records/learner/export.csv?fields=last_name,tenant_id",
            &m,
        )
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    assert!(
        e.contains("field.unknown") && e.contains("tenant_id"),
        "{e}"
    );
}

/// The agency's own words head and fill the file, as they do the list, with `fields` and without.
#[tokio::test]
async fn an_export_speaks_the_agency_s_own_words() {
    let Some(w) = world().await else { return };
    w.learner(&w.manager, w.site_a, "Kim", "Ash", "high").await;
    let admin = w.s.auth.issue(w.tenant, w.admin_ctx.actor, 3600).unwrap();
    let labels = json!({ "fr": {
        "field.learner.level": "Classe",
        "option.learner.level.high": "Terminale",
    } });
    let draft =
        json!({ "version": 0, "draft": { "format": "screen-overlays/1", "labels": labels } });
    let (st, d, _) = w
        .call("PUT", "/v1/screen-overlays/draft", &admin, Some(draft))
        .await;
    assert_eq!(st, StatusCode::OK, "{d}");
    let publish = json!({ "version": d["version"], "reason": "our words" });
    let (st, d, _) = w
        .call("POST", "/v1/screen-overlays/publish", &admin, Some(publish))
        .await;
    assert_eq!(st, StatusCode::OK, "{d}");
    let path = "/v1/records/learner/export.csv?locale=fr";
    let (_, _, csv) = w
        .raw(&format!("{path}&fields=last_name,level"), &w.manager)
        .await;
    assert_eq!(
        csv.lines().collect::<Vec<_>>(),
        [r#""Nom","Classe""#, r#""Ash","Terminale""#],
        "THE FILE LOST THE AGENCY'S OWN WORDS"
    );
    let (_, _, csv) = w.raw(path, &w.manager).await;
    let head = csv.lines().next().unwrap_or_default();
    assert!(
        head.contains(r#""Classe""#) && !head.contains(r#""Niveau""#),
        "THE WHOLE FILE LOST THE AGENCY'S OWN WORDS: {head}"
    );
}

/// Every computed column of every entity the generic edge serves can be exported: a new kind of column is not
/// left out.
#[tokio::test]
async fn every_computed_column_can_be_exported() {
    let Some(w) = world().await else { return };
    let mut seen = 0;
    for b in w.s.manifest.blueprints.iter().filter(|b| b.generic_api) {
        let cols: Vec<&str> = b.read_columns().collect();
        if cols.is_empty() {
            continue;
        }
        seen += cols.len();
        let path = format!(
            "/v1/records/{}/export.csv?fields={}",
            b.entity,
            cols.join(",")
        );
        let (st, _, csv) = w.raw(&path, &w.manager).await;
        assert_eq!(st, StatusCode::OK, "{}: {csv}", b.entity);
        let header = csv.lines().next().unwrap_or_default();
        assert_eq!(header.matches("\",\"").count() + 1, cols.len(), "{header}");
    }
    assert!(seen > 10, "{seen} computed columns");
}

/// A typed filter as the `filter` query parameter (percent-encoded JSON).
fn fq(j: &J) -> String {
    let mut out = String::from("filter=");
    for b in j.to_string().bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn last_names(j: &J) -> Vec<String> {
    let mut v: Vec<String> = j["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no items: {j}"))
        .iter()
        .map(|x| x["last_name"].as_str().unwrap().to_string())
        .collect();
    v.sort();
    v
}

/// The typed filter vocabulary over HTTP: AND with OR groups, every operator kind on real rows, the operator
/// table in the meta, and refusals with their reason codes.
#[tokio::test]
async fn typed_filters_combine_and_refuse_what_the_contract_lacks() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let g = w.cohort(&m, w.site_a, "North group").await;
    let rows = [
        ("Ada", "Brook", "high", Some("2010-05-01"), true),
        ("Ben", "Ortiz", "middle", Some("2012-01-01"), false),
        ("Chen", "Wei", "high", None, false),
        ("Dina", "Ali", "primary", Some("2011-12-31"), true),
    ];
    for (f, l, lv, birth, grouped) in rows {
        let j = w.learner(&m, w.site_a, f, l, lv).await;
        let id = j["id"].as_str().unwrap();
        if let Some(b) = birth {
            let (st, e, _) = w
                .call(
                    "PATCH",
                    &format!("/v1/records/learner/{id}"),
                    &m,
                    Some(json!({ "birth_date": b })),
                )
                .await;
            assert_eq!(st, StatusCode::OK, "{e}");
        }
        if grouped {
            let (st, e, _) = w
                .call(
                    "POST",
                    &format!("/v1/records/learner/{id}/assign_group"),
                    &m,
                    Some(json!({ "group_id": g })),
                )
                .await;
            assert_eq!(st, StatusCode::OK, "{e}");
        }
    }
    let list = |f: J| {
        let w = &w;
        let m = m.clone();
        async move {
            let (st, j, _) = w
                .call("GET", &format!("/v1/records/learner?{}", fq(&f)), &m, None)
                .await;
            (st, j)
        }
    };
    let cases = [
        (
            json!({"field": "level", "op": "in", "values": ["high", "primary"]}),
            vec!["Ali", "Brook", "Wei"],
        ),
        (
            json!({"field": "level", "op": "not_in", "values": ["high"]}),
            vec!["Ali", "Ortiz"],
        ),
        (
            json!({"field": "group_id", "op": "is_empty"}),
            vec!["Ortiz", "Wei"],
        ),
        (
            json!({"field": "group_id", "op": "not_in", "values": [g]}),
            vec!["Ortiz", "Wei"],
        ),
        (
            json!({"field": "birth_date", "op": "range", "from": "2011-01-01", "to": "2012-01-01"}),
            vec!["Ali"],
        ),
        (
            json!({"field": "birth_date", "op": "range", "to": "2012-01-01"}),
            vec!["Ali", "Brook"],
        ),
        (
            json!({"field": "last_name", "op": "contains", "value": "RT"}),
            vec!["Ortiz"],
        ),
        (
            json!({"and": [
                {"field": "level", "op": "eq", "value": "high"},
                {"or": [{"field": "group_id", "op": "eq", "value": g}, {"field": "birth_date", "op": "is_empty"}]},
            ]}),
            vec!["Brook", "Wei"],
        ),
    ];
    for (f, want) in cases {
        let (st, j) = list(f.clone()).await;
        assert_eq!(st, StatusCode::OK, "{f}: {j}");
        assert_eq!(last_names(&j), want, "{f}");
        assert_eq!(j["total"], want.len(), "{f}");
    }
    // Counts and exports read the same filter.
    let f = json!({"field": "level", "op": "eq", "value": "high"});
    let (_, n, _) = w
        .call(
            "GET",
            &format!("/v1/records/learner/count?by=mode&{}", fq(&f)),
            &m,
            None,
        )
        .await;
    assert_eq!(
        (n["total"].as_i64(), n["by"]["mode"]["in_person"].as_i64()),
        (Some(2), Some(2)),
        "{n}"
    );
    let (_, _, csv) = w
        .raw(
            &format!("/v1/records/learner/export.csv?fields=last_name&{}", fq(&f)),
            &m,
        )
        .await;
    assert_eq!(csv.lines().count(), 3, "{csv}");
    // Refusals carry their reason code.
    for (f, code) in [
        (
            json!({"field": "notes", "op": "eq", "value": "x"}),
            "list.not_filterable",
        ),
        (
            json!({"field": "level", "op": "range", "from": "a"}),
            "filter.bad_operator",
        ),
        (
            json!({"field": "level", "op": "eq", "value": "postgrad"}),
            "filter.not_an_option",
        ),
        (
            json!({"field": "notes", "op": "contains", "value": "x"}),
            "filter.not_searchable",
        ),
        (
            json!({"or": (0..21).map(|_| json!({"field": "level", "op": "eq", "value": "high"})).collect::<Vec<_>>()}),
            "filter.too_many_terms",
        ),
        (
            json!({"and": [{"and": [{"and": [{"and": [{"field": "level", "op": "eq", "value": "high"}]}]}]}]}),
            "filter.too_deep",
        ),
    ] {
        let (st, j) = list(f.clone()).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code)),
            "{f}: {j}"
        );
    }
    let (st, j, _) = w
        .call("GET", "/v1/records/learner?filter=%7Bnot%20json", &m, None)
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("filter.malformed"))
    );
    // Plain `f.<field>` terms join a filter at the depth limit without adding a level (review F3).
    let deepest =
        json!({"or": [{"and": [{"or": [{"field": "level", "op": "eq", "value": "high"}]}]}]});
    let (st, j, _) = w
        .call(
            "GET",
            &format!("/v1/records/learner?f.mode=in_person&{}", fq(&deepest)),
            &m,
            None,
        )
        .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "f.<field> pushed a filter at the depth limit over it: {j}"
    );
    assert_eq!(last_names(&j), ["Brook", "Wei"]);
    // The meta serves the kernel's operator table and the relative periods.
    let (_, meta, _) = w.call("GET", "/v1/meta/learner", &m, None).await;
    assert_eq!(
        meta["list"]["operators"]["level"],
        json!(["eq", "in", "not_in"])
    );
    assert_eq!(
        meta["list"]["operators"]["birth_date"],
        json!(["range", "relative", "is_empty", "is_not_empty"])
    );
    assert_eq!(meta["list"]["operators"]["last_name"], json!(["contains"]));
    assert!(meta["list"]["operators"].get("notes").is_none(), "{meta}");
    assert_eq!(meta["list"]["spans"][1], "this_week");
}

/// A filter on a reference never tells a caller whether a record they cannot see exists: an id of a hidden
/// cohort answers exactly like an id that exists nowhere (status, rows, total, grouped counts, export), even when
/// a learner the caller can see points at that cohort.
#[tokio::test]
async fn filters_on_hidden_references_reveal_nothing() {
    let Some(w) = world().await else { return };
    let (m, c) = (w.manager.clone(), w.coord_a.clone());
    let hidden = w.cohort(&m, w.site_a, "South group").await;
    let seen = w.cohort(&m, w.site_a, "North group").await;
    // The group moves to site B once its learners joined; the site-A coordinator still sees them.
    let mut ids = vec![];
    for (f, l, g) in [
        ("Ada", "Brook", &hidden),
        ("Ben", "Ortiz", &seen),
        ("Chen", "Wei", &hidden),
    ] {
        let j = w.learner(&m, w.site_a, f, l, "high").await;
        let id = j["id"].as_str().unwrap().to_string();
        let (st, e, _) = w
            .call(
                "POST",
                &format!("/v1/records/learner/{id}/assign_group"),
                &m,
                Some(json!({ "group_id": g })),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{e}");
        ids.push(id);
    }
    w.move_cohort(&m, &hidden, w.site_b).await;
    let (_, all, _) = w.call("GET", "/v1/records/learner", &c, None).await;
    assert_eq!(
        all["total"], 3,
        "the coordinator sees the linked learners: {all}"
    );
    let (st, _, _) = w
        .call("GET", &format!("/v1/records/cohort/{hidden}"), &c, None)
        .await;
    assert_eq!(
        st,
        StatusCode::NOT_FOUND,
        "the cohort is hidden from the coordinator"
    );
    let missing = Uuid::new_v4().to_string();
    let shapes = |id: &str| {
        vec![
            json!({"field": "group_id", "op": "eq", "value": id}),
            json!({"field": "group_id", "op": "in", "values": [id, seen]}),
            json!({"field": "group_id", "op": "not_in", "values": [id]}),
            json!({"or": [{"field": "group_id", "op": "eq", "value": id}, {"field": "group_id", "op": "is_empty"}]}),
        ]
    };
    let answer = |f: J, tok: String| {
        let w = &w;
        async move {
            let (s1, list, _) = w
                .call(
                    "GET",
                    &format!("/v1/records/learner?{}", fq(&f)),
                    &tok,
                    None,
                )
                .await;
            let (s2, count, _) = w
                .call(
                    "GET",
                    &format!("/v1/records/learner/count?by=level&{}", fq(&f)),
                    &tok,
                    None,
                )
                .await;
            let (s3, _, csv) = w
                .raw(
                    &format!("/v1/records/learner/export.csv?fields=last_name&{}", fq(&f)),
                    &tok,
                )
                .await;
            let items: Vec<J> = list["items"].as_array().cloned().unwrap_or_default();
            (s1, s2, s3, items, list["total"].clone(), count, csv)
        }
    };
    for (h, x) in shapes(&hidden).into_iter().zip(shapes(&missing)) {
        let got = answer(h.clone(), c.clone()).await;
        let want = answer(x.clone(), c.clone()).await;
        assert_eq!(got.0, StatusCode::OK);
        assert_eq!(
            got, want,
            "a hidden cohort answers unlike a missing one: {h}"
        );
    }
    // A shared view never hands its reader a hidden id (review F2): the manager's view names both cohorts; shared
    // with the coordinator role (set by the owner database here: sharing itself is tested elsewhere), the
    // coordinator gets the visible one and a reason, and the hidden id appears nowhere in the response.
    let (st, v, _) = w
        .call(
            "POST",
            "/v1/views/learner",
            &m,
            Some(json!({ "name": "Both", "definition": {"filter": {"and": [
                {"field": "group_id", "op": "in", "values": [hidden, seen]},
                {"or": [{"field": "group_id", "op": "eq", "value": hidden}, {"field": "level", "op": "eq", "value": "high"}]},
            ]}} })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    w.db.exec(&format!(
        "UPDATE saved_views SET role = 'coordinator' WHERE id = '{}'",
        v["id"].as_str().unwrap()
    ))
    .await;
    let (_, own, own_text) = w.call("GET", "/v1/views/learner", &m, None).await;
    assert!(
        own_text.contains(&hidden),
        "the owner, who sees the cohort, keeps it: {own}"
    );
    let (_, cv, text) = w.call("GET", "/v1/views/learner", &c, None).await;
    assert!(
        !text.contains(&hidden),
        "a shared view gave its reader a hidden id: {text}"
    );
    let view = &cv["items"][0];
    assert_eq!(
        view["definition"]["filter"],
        json!({"and": [
            {"field": "group_id", "op": "in", "values": [seen]},
            {"or": [{"field": "level", "op": "eq", "value": "high"}]},
        ]})
    );
    let reasons: Vec<(&str, i64)> = view["degraded"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["code"].as_str().unwrap(),
                r["params"]["count"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        reasons,
        [("view.value_hidden", 1), ("view.value_hidden", 1)]
    );
    // The plain `f.<field>=<value>` filter goes through the same compiler and is bounded the same way.
    for path in ["/v1/records/learner", "/v1/records/learner/count"] {
        let (s1, a, _) = w
            .call("GET", &format!("{path}?f.group_id={hidden}"), &c, None)
            .await;
        let (s2, b, _) = w
            .call("GET", &format!("{path}?f.group_id={missing}"), &c, None)
            .await;
        assert_eq!(
            (s1, &a),
            (s2, &b),
            "a hidden cohort answers unlike a missing one (f.group_id): {a}"
        );
    }
    let (_, j, _) = w
        .call(
            "GET",
            &format!("/v1/records/learner?f.group_id={hidden}"),
            &m,
            None,
        )
        .await;
    assert_eq!(last_names(&j), ["Brook", "Wei"]);
    // The filter itself works where the cohort is visible: the manager finds the two linked learners.
    let (_, j, _) = w
        .call(
            "GET",
            &format!(
                "/v1/records/learner?{}",
                fq(&json!({"field": "group_id", "op": "eq", "value": hidden}))
            ),
            &m,
            None,
        )
        .await;
    assert_eq!(last_names(&j), ["Brook", "Wei"]);
    // And for the coordinator on the cohort they can see.
    let (_, j, _) = w
        .call(
            "GET",
            &format!(
                "/v1/records/learner?{}",
                fq(&json!({"field": "group_id", "op": "eq", "value": seen}))
            ),
            &c,
            None,
        )
        .await;
    assert_eq!(last_names(&j), ["Ortiz"]);
}

/// Relative periods are local days of the tenant's zone: across the autumn change in Paris "this week" runs from
/// Monday 00:00 CEST to the next Monday 00:00 CET (169 hours), and "today" on a date field is the Paris date.
#[tokio::test]
async fn relative_dates_follow_the_tenant_zone_across_dst() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    w.s.kernel
        .set_tenant_setting(&w.admin_ctx, "tenant.time_zone", json!("Europe/Paris"))
        .await
        .unwrap();
    let at = |s: &str| {
        chrono::DateTime::parse_from_rfc3339(s)
            .unwrap()
            .with_timezone(&chrono::Utc)
    };
    // Saturday 24 Oct 2026, 23:30 UTC = Sunday 25 Oct, 01:30 in Paris.
    w.s.test_clock.set(w.tenant, at("2026-10-24T23:30:00Z"));
    let created = [
        ("Before", "2026-10-18T21:59:59Z"), // Sun 18 Oct 23:59:59 CEST: last week
        ("First", "2026-10-18T22:00:00Z"),  // Mon 19 Oct 00:00 CEST
        ("Last", "2026-10-25T22:59:59Z"),   // Sun 25 Oct 23:59:59 CET
        ("After", "2026-10-25T23:00:00Z"),  // Mon 26 Oct 00:00 CET: next week
    ];
    for (name, ts) in created {
        let j = w.learner(&m, w.site_a, "Xi", name, "high").await;
        w.db.exec(&format!(
            "UPDATE learners SET created_at = '{ts}' WHERE id = '{}'",
            j["id"].as_str().unwrap()
        ))
        .await;
    }
    for (name, birth) in [("Today", "2026-10-25"), ("UtcToday", "2026-10-24")] {
        let j = w.learner(&m, w.site_a, "Yu", name, "middle").await;
        let (st, e, _) = w
            .call(
                "PATCH",
                &format!("/v1/records/learner/{}", j["id"].as_str().unwrap()),
                &m,
                Some(json!({ "birth_date": birth })),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{e}");
    }
    let names = |f: J| {
        let w = &w;
        let m = m.clone();
        async move {
            let (st, j, _) = w
                .call("GET", &format!("/v1/records/learner?{}", fq(&f)), &m, None)
                .await;
            assert_eq!(st, StatusCode::OK, "{f}: {j}");
            last_names(&j)
        }
    };
    let week = json!({"and": [
        {"field": "level", "op": "eq", "value": "high"},
        {"field": "created_at", "op": "relative", "span": "this_week"},
    ]});
    assert_eq!(names(week.clone()).await, ["First", "Last"]);
    assert_eq!(
        names(json!({"field": "birth_date", "op": "relative", "span": "today"})).await,
        ["Today"]
    );
    // The same instants in UTC would be another week: the zone is what decides.
    w.s.kernel
        .set_tenant_setting(&w.admin_ctx, "tenant.time_zone", json!("UTC"))
        .await
        .unwrap();
    assert_eq!(names(week).await, ["After", "Last"]);
    assert_eq!(
        names(json!({"field": "birth_date", "op": "relative", "span": "today"})).await,
        ["UtcToday"]
    );
}

/// Saved views: personal to their owner, shared with a role by an admin only, checked strictly when saved, and
/// degraded (never failing) when read after the contract changed.
#[tokio::test]
async fn saved_views_are_personal_or_shared_and_degrade() {
    let Some(w) = world().await else { return };
    // In the pack the manager is the admin role (`admin.roles`); the coordinator is not: the coordinator keeps a
    // personal view, the manager shares one with the coordinators.
    let (m, c) = (w.coord_a.clone(), w.manager.clone());
    w.learner(&c, w.site_a, "Ada", "Brook", "high").await;
    w.learner(&c, w.site_a, "Ben", "Ortiz", "middle").await;
    let def = json!({
        "filter": {"and": [{"field": "level", "op": "eq", "value": "high"}, {"field": "mode", "op": "eq", "value": "in_person"}]},
        "columns": ["last_name", "level", "notes"],
        "sort": {"field": "last_name", "dir": "desc"},
    });
    let (st, mine, _) = w
        .call(
            "POST",
            "/v1/views/learner",
            &m,
            Some(json!({ "name": "  High  ", "definition": def })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{mine}");
    assert_eq!(
        (mine["name"].as_str(), mine["mine"].as_bool()),
        (Some("High"), Some(true))
    );
    let id = mine["id"].as_str().unwrap().to_string();
    // Applying it: the stored filter is a list filter like any other.
    let (_, rows, _) = w
        .call(
            "GET",
            &format!("/v1/records/learner?{}", fq(&mine["definition"]["filter"])),
            &m,
            None,
        )
        .await;
    assert_eq!(last_names(&rows), ["Brook"]);
    // Personal: the manager neither sees nor reaches it, and a missing id answers the same.
    let (_, cv, _) = w.call("GET", "/v1/views/learner", &c, None).await;
    assert_eq!(
        cv["items"],
        json!([]),
        "a personal view is visible to another user: {cv}"
    );
    for target in [id.clone(), Uuid::new_v4().to_string()] {
        for (method, body) in [("PATCH", Some(json!({"name": "x"}))), ("DELETE", None)] {
            let (st, e, _) = w
                .call(method, &format!("/v1/views/learner/{target}"), &c, body)
                .await;
            assert_eq!(
                (st, e["code"].as_str()),
                (StatusCode::NOT_FOUND, Some("record.not_found")),
                "{method}: {e}"
            );
        }
    }
    // Sharing needs an admin role.
    let (st, e, _) = w
        .call(
            "PATCH",
            &format!("/v1/views/learner/{id}"),
            &m,
            Some(json!({ "role": "coordinator" })),
        )
        .await;
    assert_eq!(
        (st, e["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("view.share_not_allowed")),
        "shared without an admin role: {e}"
    );
    let (st, e, _) = w
        .call(
            "POST",
            "/v1/views/learner",
            &m,
            Some(json!({ "name": "All", "role": "coordinator", "definition": {} })),
        )
        .await;
    assert_eq!(
        (st, e["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("view.share_not_allowed")),
        "shared without an admin role: {e}"
    );
    let (st, shared, _) = w
        .call(
            "POST",
            "/v1/views/learner",
            &c,
            Some(json!({ "name": "Middle", "role": "coordinator", "definition": {"filter": {"field": "level", "op": "eq", "value": "middle"}} })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{shared}");
    let sid = shared["id"].as_str().unwrap().to_string();
    let (_, mv, _) = w.call("GET", "/v1/views/learner", &m, None).await;
    let names: Vec<(&str, bool)> = mv["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| (v["name"].as_str().unwrap(), v["mine"].as_bool().unwrap()))
        .collect();
    assert_eq!(names, [("High", true), ("Middle", false)]);
    // A holder of the role reads a shared view but cannot change or delete it.
    for (method, body) in [
        ("PATCH", Some(json!({"name": "Mine now"}))),
        ("DELETE", None),
    ] {
        let (st, e, _) = w
            .call(method, &format!("/v1/views/learner/{sid}"), &m, body)
            .await;
        assert_eq!(
            (st, e["code"].as_str()),
            (StatusCode::FORBIDDEN, Some("view.share_not_allowed")),
            "{method}: {e}"
        );
    }
    // Strict at save: the contract decides.
    for (def, code) in [
        (
            json!({"filter": {"field": "notes", "op": "eq", "value": "x"}}),
            "list.not_filterable",
        ),
        (
            json!({"columns": ["last_name", "tenant_id"]}),
            "view.bad_column",
        ),
        (json!({"sort": {"field": "notes"}}), "list.not_sortable"),
        (json!({"order": []}), "filter.malformed"),
    ] {
        let (st, e, _) = w
            .call(
                "POST",
                "/v1/views/learner",
                &m,
                Some(json!({ "name": "Bad", "definition": def })),
            )
            .await;
        assert_eq!(
            (st, e["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code)),
            "{def}: {e}"
        );
    }
    for name in ["", "   ", &"x".repeat(81)] {
        let (st, e, _) = w
            .call(
                "POST",
                "/v1/views/learner",
                &m,
                Some(json!({ "name": name, "definition": {} })),
            )
            .await;
        assert_eq!(
            (st, e["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some("view.name_invalid")),
            "{e}"
        );
    }
    // The contract changes under a stored view (a field removed, a filter or sort withdrawn): it still opens,
    // without the parts that no longer apply, and says why.
    w.db.exec(&format!(
        r#"UPDATE saved_views SET definition = '{{"filter": {{"and": [{{"field": "level", "op": "eq", "value": "high"}}, {{"field": "old_field", "op": "eq", "value": "x"}}]}}, "columns": ["last_name", "gone"], "sort": {{"field": "gone", "dir": "asc"}}}}' WHERE id = '{id}'"#
    ))
    .await;
    let (st, mv, _) = w.call("GET", "/v1/views/learner", &m, None).await;
    assert_eq!(st, StatusCode::OK);
    let v = &mv["items"][0];
    assert_eq!(
        v["definition"]["filter"],
        json!({"and": [{"field": "level", "op": "eq", "value": "high"}]})
    );
    assert_eq!(v["definition"]["columns"], json!(["last_name"]));
    assert_eq!(v["definition"]["sort"], J::Null);
    let codes: Vec<(&str, &str)> = v["degraded"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["code"].as_str().unwrap(),
                r["params"]["field"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        codes,
        [
            ("view.filter_dropped", "old_field"),
            ("view.column_dropped", "gone"),
            ("view.sort_dropped", "gone")
        ]
    );
    // The owner deletes their own view; the admin deletes the shared one.
    let (st, _, _) = w
        .call("DELETE", &format!("/v1/views/learner/{id}"), &m, None)
        .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, _, _) = w
        .call("DELETE", &format!("/v1/views/learner/{sid}"), &c, None)
        .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (_, mv, _) = w.call("GET", "/v1/views/learner", &m, None).await;
    assert_eq!(mv["items"], json!([]));
    // A member whose roles read no learner has no views of the learner list to keep (review F5). A guardian: a
    // tutor reads the learners of their active pairs (G3).
    let tutor = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(tutor), w.site_a, "parent", &[])
        .await;
    let tt = w.s.auth.issue(w.tenant, ActorId(tutor), 3600).unwrap();
    let (st, e, _) = w
        .call(
            "POST",
            "/v1/views/learner",
            &tt,
            Some(json!({ "name": "Mine", "definition": {} })),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "a view saved on a list its owner cannot read: {e}"
    );
    let (_, tv, _) = w.call("GET", "/v1/views/learner", &tt, None).await;
    assert_eq!(tv["items"], json!([]));
    // Every change is in the trail.
    let trail = w.db.trail(w.tenant, sid.parse().unwrap()).await;
    let actions: Vec<&str> = trail.iter().map(|t| t.0.as_str()).collect();
    assert_eq!(actions, ["view.save", "view.delete"]);
}

/// OR groups never widen a list beyond the caller's access: for a coordinator scoped to one site, a filter that is
/// a tautology (empty OR not empty) gives exactly the unfiltered rows, flat or nested, on list and count; and a group
/// nested in an AND keeps its own parentheses (same rows as the term alone).
#[tokio::test]
async fn or_groups_stay_inside_the_access_residual() {
    let Some(w) = world().await else { return };
    let (m, c) = (w.manager.clone(), w.coord_a.clone());
    for (site, last, level) in [
        (w.site_a, "Brook", "high"),
        (w.site_a, "Ortiz", "middle"),
        (w.site_b, "Faraway", "high"),
        (w.site_b, "Distant", "middle"),
    ] {
        let j = w.learner(&m, site, "Xi", last, level).await;
        // One visible learner outside `level = high` has a group, so a misplaced OR is visible in the rows.
        if last == "Ortiz" {
            let g = w.cohort(&m, w.site_a, "North group").await;
            let id = j["id"].as_str().unwrap();
            let (st, e, _) = w
                .call(
                    "POST",
                    &format!("/v1/records/learner/{id}/assign_group"),
                    &m,
                    Some(json!({ "group_id": g })),
                )
                .await;
            assert_eq!(st, StatusCode::OK, "{e}");
        }
    }
    let either = json!({"or": [
        {"field": "group_id", "op": "is_empty"},
        {"field": "group_id", "op": "is_not_empty"},
    ]});
    let high = json!({"field": "level", "op": "eq", "value": "high"});
    let get = |q: String| {
        let w = &w;
        let c = c.clone();
        async move {
            let (st, list, _) = w
                .call("GET", &format!("/v1/records/learner?{q}"), &c, None)
                .await;
            let (_, count, _) = w
                .call(
                    "GET",
                    &format!("/v1/records/learner/count?by=level&{q}"),
                    &c,
                    None,
                )
                .await;
            assert_eq!(st, StatusCode::OK, "{list}");
            (last_names(&list), list["total"].clone(), count)
        }
    };
    let plain = get(String::new()).await;
    assert_eq!(plain.0, ["Brook", "Ortiz"], "the coordinator's own site");
    for f in [
        either.clone(),
        json!({"and": [either.clone()]}),
        json!({"or": [either.clone(), {"and": [either.clone()]}]}),
    ] {
        assert_eq!(
            get(fq(&f)).await,
            plain,
            "an OR group widened the list past the access residual: {f}"
        );
    }
    let alone = get(fq(&high)).await;
    assert_eq!(alone.0, ["Brook"]);
    let nested = get(fq(&json!({"and": [high.clone(), either.clone()]}))).await;
    assert_eq!(nested, alone, "a nested OR group lost its parentheses");
}

/// GT13 at the edge: a record PATCH without the version it was computed from is 422, a stale one 409
/// `record.stale` (the body names the stored version), the right one 200 with the next version. A command with
/// fields needs one too. A read-model label rewrite (the referenced cohort renamed) is not a change of the learner:
/// its version stays, so a form opened before the rename still saves.
#[tokio::test]
async fn versions_refuse_stale_and_blind_updates() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let a = w.learner(&m, w.site_a, "Ada", "Brook", "high").await;
    assert_eq!(a["version"], json!(1), "{a}");
    let id = a["id"].as_str().unwrap().to_string();
    let path = format!("/v1/records/learner/{id}");
    let (st, e, _) = w
        .exact("PATCH", &path, &m, Some(json!({"notes": "blind"})))
        .await;
    assert_eq!(
        (st, e["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("record.version_required")
        ),
        "{e}"
    );
    let (st, r, _) = w
        .exact(
            "PATCH",
            &path,
            &m,
            Some(json!({"notes": "one", "version": 1})),
        )
        .await;
    assert_eq!((st, &r["version"]), (StatusCode::OK, &json!(2)), "{r}");
    let (st, e, _) = w
        .exact(
            "PATCH",
            &path,
            &m,
            Some(json!({"notes": "lost", "version": 1})),
        )
        .await;
    assert_eq!(
        (st, e["code"].as_str(), &e["params"]["current"]),
        (StatusCode::CONFLICT, Some("record.stale"), &json!(2)),
        "{e}"
    );
    let (_, cur, _) = w.call("GET", &path, &m, None).await;
    assert_eq!(
        cur["notes"],
        json!("one"),
        "the stale write changed nothing"
    );
    // A command with fields of its own needs the version as well.
    let g = w.cohort(&m, w.site_a, "Group A").await;
    let assign = format!("{path}/assign_group");
    let (st, e, _) = w
        .exact("POST", &assign, &m, Some(json!({"group_id": g})))
        .await;
    assert_eq!(
        e["code"].as_str(),
        Some("record.version_required"),
        "{st} {e}"
    );
    let (st, r, _) = w
        .exact(
            "POST",
            &assign,
            &m,
            Some(json!({"group_id": g, "version": 2})),
        )
        .await;
    assert_eq!((st, &r["version"]), (StatusCode::OK, &json!(3)), "{r}");
    // The cohort's rename rewrites the learner's label copy without a new learner version.
    let (st, _, _) = w
        .call(
            "PATCH",
            &format!("/v1/records/cohort/{g}"),
            &m,
            Some(json!({"name": "Morning group"})),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let (_, cur, _) = w.call("GET", &path, &m, None).await;
    assert_eq!(
        (&cur["group_label"], &cur["version"]),
        (&json!("Morning group"), &json!(3)),
        "{cur}"
    );
    let (st, r, _) = w
        .exact(
            "PATCH",
            &path,
            &m,
            Some(json!({"notes": "two", "version": 3})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{r}");
}

/// Every refusal at once (planning step 5, lesson C132): a create with four faulty fields answers all four, each at
/// its field with its declared code and status, as a preview and as the write alike; a form can show each at once.
#[tokio::test]
async fn previews_and_writes_answer_every_field_refusal_at_once() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let body = json!({ "site_id": w.site_a, "first_name": "Z", "level": "phd", "email": "nope" });
    let mut answers = vec![];
    for path in ["/v1/records/learner?dry_run=true", "/v1/records/learner"] {
        let (st, j, _) = w.call("POST", path, &m, Some(body.clone())).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{path}: {j}");
        let each: Vec<(String, String, u64)> = j["errors"]
            .as_array()
            .unwrap_or_else(|| panic!("{path}: no errors list: {j}"))
            .iter()
            .map(|e| {
                (
                    e["code"].as_str().unwrap_or_default().to_string(),
                    e["params"]["field"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                    e["status"].as_u64().unwrap_or_default(),
                )
            })
            .collect();
        let mut sorted = each.clone();
        sorted.sort();
        let want: Vec<(String, String, u64)> = [
            ("field.bad_format", "email"),
            ("field.missing", "last_name"),
            ("field.not_an_option", "level"),
            ("field.too_short", "first_name"),
        ]
        .iter()
        .map(|(c, f)| (c.to_string(), f.to_string(), 422))
        .collect();
        assert_eq!(
            sorted, want,
            "{path} answered fewer refusals than the body has faults: {j}"
        );
        assert_eq!(
            (j["code"].as_str(), j["params"]["field"].as_str()),
            (Some(each[0].0.as_str()), Some(each[0].1.as_str())),
            "the top-level refusal is the first of the list: {j}"
        );
        answers.push(j);
    }
    assert_eq!(answers[0], answers[1], "preview and write differ");
}

/// Live form validation (planning step 5): `?dry_run=true` on every generic write is a preview. Each refusal
/// below is asked as a preview and as the real write, and both answers must be identical (status, code, params);
/// an accepted preview answers the would-be record and leaves nothing behind (rows, trail, jobs, outbox).
#[tokio::test]
async fn previews_answer_like_the_write_and_write_nothing() {
    let Some(w) = world().await else { return };
    let (m, c) = (w.manager.clone(), w.coord_a.clone());
    let ben = w.learner(&m, w.site_b, "Ben", "Ortiz", "middle").await;
    let ben_id = ben["id"].as_str().unwrap().to_string();
    let ben_path = format!("/v1/records/learner/{ben_id}");
    let footprint = || async {
        let t = w.tenant.0;
        let n = |table: &str| format!("SELECT count(*) FROM {table} WHERE tenant_id = '{t}'");
        (
            w.db.scalar(&n("learners")).await,
            w.db.scalar(&n("trail")).await,
            w.db.jobs(w.tenant).await.len(),
            w.db.deliveries(w.tenant).await.len(),
        )
    };
    let before = footprint().await;
    let bad_create = |f: J| {
        let mut b = json!({ "site_id": w.site_a, "first_name": "Zoe", "last_name": "Young", "level": "adult" });
        for (k, v) in f.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    // (method, path, token, body, expected status, expected code): refused by fields, by the blueprint's
    // allow-list, by lifecycle, by access (another site) and by tenancy.
    let cases: Vec<(&str, String, String, J, StatusCode, &str)> = vec![
        (
            "POST",
            "/v1/records/learner".into(),
            m.clone(),
            bad_create(json!({"first_name": "Z"})),
            StatusCode::UNPROCESSABLE_ENTITY,
            "field.too_short",
        ),
        (
            "POST",
            "/v1/records/learner".into(),
            m.clone(),
            bad_create(json!({"level": "phd"})),
            StatusCode::UNPROCESSABLE_ENTITY,
            "field.not_an_option",
        ),
        (
            "POST",
            "/v1/records/learner".into(),
            m.clone(),
            bad_create(json!({"email": "nope"})),
            StatusCode::UNPROCESSABLE_ENTITY,
            "field.bad_format",
        ),
        (
            "POST",
            "/v1/records/learner".into(),
            m.clone(),
            json!({"site_id": w.site_a, "first_name": "Zoe", "level": "adult"}),
            StatusCode::UNPROCESSABLE_ENTITY,
            "field.missing",
        ),
        (
            "POST",
            "/v1/records/learner".into(),
            m.clone(),
            bad_create(json!({"group_id": null})),
            StatusCode::UNPROCESSABLE_ENTITY,
            "field.not_creatable",
        ),
        (
            "POST",
            "/v1/records/learner".into(),
            c.clone(),
            bad_create(json!({"site_id": w.site_b})),
            StatusCode::FORBIDDEN,
            "",
        ),
        (
            "PATCH",
            ben_path.clone(),
            m.clone(),
            json!({"last_name": "O"}),
            StatusCode::UNPROCESSABLE_ENTITY,
            "field.too_short",
        ),
        (
            "PATCH",
            ben_path.clone(),
            c.clone(),
            json!({"last_name": "Orr"}),
            StatusCode::NOT_FOUND,
            "",
        ),
        (
            "PATCH",
            ben_path.clone(),
            w.other_manager.clone(),
            json!({"last_name": "Orr"}),
            StatusCode::NOT_FOUND,
            "",
        ),
        (
            "POST",
            format!("{ben_path}/reactivate"),
            m.clone(),
            json!({}),
            StatusCode::CONFLICT,
            "",
        ),
        (
            "POST",
            format!("{ben_path}/archive"),
            c.clone(),
            json!({}),
            StatusCode::NOT_FOUND,
            "",
        ),
        (
            "POST",
            format!("{ben_path}/archive"),
            m.clone(),
            json!({"inputs": {"why": "x"}}),
            StatusCode::UNPROCESSABLE_ENTITY,
            "command.input_unknown",
        ),
        (
            "POST",
            format!("/v1/commands/learners/{ben_id}/archive"),
            c.clone(),
            json!({}),
            StatusCode::NOT_FOUND,
            "",
        ),
    ];
    for (method, path, tok, body, status, code) in &cases {
        let sep = if path.contains('?') { '&' } else { '?' };
        let (ps, pj, _) = w
            .call(
                method,
                &format!("{path}{sep}dry_run=true"),
                tok,
                Some(body.clone()),
            )
            .await;
        assert_eq!(
            footprint().await,
            before,
            "preview {method} {path} {body} wrote"
        );
        let (rs, rj, _) = w.call(method, path, tok, Some(body.clone())).await;
        assert_eq!(
            (ps, &pj),
            (rs, &rj),
            "preview and write differ: {method} {path} {body}"
        );
        assert_eq!(ps, *status, "{method} {path} {body}: {pj}");
        if !code.is_empty() {
            assert_eq!(pj["code"], *code, "{method} {path} {body}");
        }
        assert!(
            pj["code"].is_string(),
            "every refusal has a reason code: {pj}"
        );
    }
    assert_eq!(footprint().await, before, "a refused write wrote");

    // Accepted previews: the would-be record, and nothing stays.
    let (st, j, _) = w
        .call(
            "POST",
            "/v1/records/learner?dry_run=true",
            &m,
            Some(bad_create(json!({}))),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        (j["dry_run"].as_bool(), j["record"]["last_name"].as_str()),
        (Some(true), Some("Young"))
    );
    assert_eq!(
        j["record"]["status"], "active",
        "lifecycle and defaults ran: {j}"
    );
    let (st, j, _) = w
        .call(
            "PATCH",
            &format!("{ben_path}?dry_run=true"),
            &m,
            Some(json!({"last_name": "Orr"})),
        )
        .await;
    assert_eq!(
        (st, j["record"]["last_name"].as_str()),
        (StatusCode::OK, Some("Orr")),
        "{j}"
    );
    for path in [
        format!("{ben_path}/archive?dry_run=true"),
        format!("/v1/commands/learners/{ben_id}/archive?dry_run=true"),
    ] {
        let (st, j, _) = w.call("POST", &path, &m, Some(json!({}))).await;
        assert_eq!(
            (st, j["record"]["status"].as_str()),
            (StatusCode::OK, Some("archived")),
            "{path}: {j}"
        );
    }
    assert_eq!(footprint().await, before, "an accepted preview wrote");
    let (_, now, _) = w.call("GET", &ben_path, &m, None).await;
    assert_eq!(
        (now["last_name"].as_str(), now["status"].as_str()),
        (Some("Ortiz"), Some("active"))
    );

    // `dry_run` is a flag: anything else is a coded refusal, never a silent real write.
    for (path, body) in [
        (
            "/v1/records/learner?dry_run=yes".to_string(),
            bad_create(json!({})),
        ),
        (
            format!("/v1/commands/learners/{ben_id}/archive?dry_run=1"),
            json!({}),
        ),
    ] {
        let (st, j, _) = w.call("POST", &path, &m, Some(body)).await;
        assert_eq!(
            (st, j["code"].as_str(), j["params"]["field"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("field.wrong_type"),
                Some("dry_run")
            ),
            "{path}: {j}"
        );
    }
    assert_eq!(footprint().await, before);
}

/// The people link (fix/people-actor-link): a learner record names the person it is about, a user holding a learner
/// membership at the record's site. The rule reads only those memberships (relation `where`/`also`), which the
/// site's coordinator sees in full: the person's other roles and sites never change the answer. The rule runs when
/// the link changes, not when a form sends it back unchanged. A manager, who reads no learner membership, gets 403
/// for a real learner and 422 for an unknown id: pinned for the wall fix (pal-2). Not unique (GA17).
#[tokio::test]
async fn a_learner_record_links_the_person_it_is_about() {
    let Some(w) = world().await else { return };
    let (kid_a, kid_b, kid_a2, tutor) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    for (who, site, role) in [
        (kid_a, w.site_a, "learner"),
        // kid_a also holds roles this coordinator may not see: a learner at site B, a tutor at site B.
        (kid_a, w.site_b, "learner"),
        (kid_a, w.site_b, "tutor"),
        (kid_a2, w.site_a, "learner"),
        (kid_b, w.site_b, "learner"),
        (tutor, w.site_a, "tutor"),
    ] {
        w.db.bootstrap_member(w.tenant, ActorId(who), site, role, &[])
            .await;
    }
    let (c, m) = (w.coord_a.clone(), w.manager.clone());
    let rule = (
        StatusCode::UNPROCESSABLE_ENTITY,
        json!("learner.person_not_eligible"),
    );
    let code = |st: StatusCode, j: &J| (st, j["code"].clone());
    let create = |person: Uuid| json!({ "site_id": w.site_a, "first_name": "Ada", "last_name": "Hart", "level": "middle", "person_id": person });

    // The create path, by a manager: a tutor is refused by the rule (422); a site-A learner, whose memberships a
    // manager may not read, 403; an id nobody holds 422 (pal-2: the wall fix changes these two together).
    let (st, j, _) = w
        .call("POST", "/v1/records/learner", &m, Some(create(tutor)))
        .await;
    assert_eq!(code(st, &j), rule, "manager, a tutor: {j}");
    let (st, j, _) = w
        .call("POST", "/v1/records/learner", &m, Some(create(kid_a)))
        .await;
    assert_eq!(
        code(st, &j),
        (StatusCode::FORBIDDEN, json!("access.forbidden")),
        "manager, a hidden learner: {j}"
    );
    let (st, j, _) = w
        .call(
            "POST",
            "/v1/records/learner",
            &m,
            Some(create(Uuid::new_v4())),
        )
        .await;
    assert_eq!(code(st, &j), rule, "manager, an unknown id: {j}");

    // The site's coordinator links on update. Refused by the rule alike: a tutor, an id nobody holds, a learner of
    // another site (never read: the relation reads site A's learner memberships only).
    let rec = w.learner(&m, w.site_a, "Ben", "Hart", "middle").await;
    assert_eq!(rec["person_id"], J::Null, "{rec}");
    let path = format!("/v1/records/learner/{}", rec["id"].as_str().unwrap());
    for (p, who) in [
        (tutor, "a tutor"),
        (Uuid::new_v4(), "an unknown id"),
        (kid_b, "a site-B learner"),
    ] {
        let (st, j, _) = w
            .call("PATCH", &path, &c, Some(json!({ "person_id": p })))
            .await;
        assert_eq!(code(st, &j), rule, "{who}: {j}");
        // The same answer in a dry run.
        let (_, cur, _) = w.call("GET", &path, &c, None).await;
        let (st, j, _) = w
            .exact(
                "PATCH",
                &format!("{path}?dry_run=true"),
                &c,
                Some(json!({ "person_id": p, "version": cur["version"] })),
            )
            .await;
        assert_eq!(code(st, &j), rule, "{who}, dry run: {j}");
    }
    let (_, j, _) = w.call("GET", &path, &c, None).await;
    assert_eq!(
        j["person_id"],
        J::Null,
        "a refused link leaves the record unlinked: {j}"
    );

    // A site-A learner links, whatever else they hold that this coordinator cannot see.
    let (st, j, _) = w
        .call("PATCH", &path, &c, Some(json!({ "person_id": kid_a })))
        .await;
    assert_eq!(
        (st, &j["person_id"]),
        (StatusCode::OK, &json!(kid_a.to_string())),
        "{j}"
    );

    // Not unique: a second record may name the same person (a refusal would tell of another site's record, GA17).
    let other = w.learner(&m, w.site_a, "Cy", "Hart", "middle").await;
    let other_path = format!("/v1/records/learner/{}", other["id"].as_str().unwrap());
    let (st, j, _) = w
        .call(
            "PATCH",
            &other_path,
            &c,
            Some(json!({ "person_id": kid_a })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");

    // Checked when the link changes, not after: kid_a2 is linked, then loses their learner membership. A whole-form
    // edit that sends the same person back is a notes edit (200: the link was right when it was set, and the rule is
    // not an invariant); changing the link to kid_a2 anew is refused.
    let (st, j, _) = w
        .call(
            "PATCH",
            &other_path,
            &c,
            Some(json!({ "person_id": kid_a2 })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    w.db.exec(&format!(
        "DELETE FROM memberships WHERE tenant_id = '{}' AND actor_id = '{kid_a2}'",
        w.tenant.0
    ))
    .await;
    let (st, j, _) = w
        .call(
            "PATCH",
            &other_path,
            &c,
            Some(json!({ "person_id": kid_a2, "notes": "Prefers mornings" })),
        )
        .await;
    assert_eq!(
        (st, &j["notes"], &j["person_id"]),
        (
            StatusCode::OK,
            &json!("Prefers mornings"),
            &json!(kid_a2.to_string())
        ),
        "an unchanged link on a whole-form edit: {j}"
    );
    let (st, j, _) = w
        .call("PATCH", &path, &c, Some(json!({ "person_id": kid_a2 })))
        .await;
    assert_eq!(
        code(st, &j),
        rule,
        "a new link to someone who lost the role: {j}"
    );

    // The site decides what the rule reads, so moving a linked record runs it too, even when a whole-form edit sends
    // the same person back: a coordinator of both sites moves kid_a's record to site B (kid_a learns there too: 200)
    // and kid_c's (a learner of site A only: 422).
    let kid_c = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(kid_c), w.site_a, "learner", &[])
        .await;
    let wide = Uuid::new_v4();
    w.db.bootstrap_member(
        w.tenant,
        ActorId(wide),
        w.site_a,
        "coordinator",
        &[w.site_a, w.site_b],
    )
    .await;
    let c2 = w.s.auth.issue(w.tenant, ActorId(wide), 3600).unwrap();
    for (person, want, who) in [
        (kid_a, StatusCode::OK, "a learner of both sites"),
        (
            kid_c,
            StatusCode::UNPROCESSABLE_ENTITY,
            "a learner of the old site only",
        ),
    ] {
        let r = w.learner(&m, w.site_a, "Dee", "Hart", "middle").await;
        let rp = format!("/v1/records/learner/{}", r["id"].as_str().unwrap());
        let (st, j, _) = w
            .call("PATCH", &rp, &c2, Some(json!({ "person_id": person })))
            .await;
        assert_eq!(st, StatusCode::OK, "{who}, linked at site A: {j}");
        let (st, j, _) = w
            .call(
                "PATCH",
                &rp,
                &c2,
                Some(json!({ "site_id": w.site_b, "person_id": person })),
            )
            .await;
        assert_eq!(st, want, "{who}, moved to site B with the same person: {j}");
        if want != StatusCode::OK {
            assert_eq!(j["code"], json!("learner.person_not_eligible"), "{j}");
        }
    }

    // Unlinking always passes.
    let (st, j, _) = w
        .call("PATCH", &path, &c, Some(json!({ "person_id": null })))
        .await;
    assert_eq!((st, &j["person_id"]), (StatusCode::OK, &J::Null), "{j}");
}

/// A character the database cannot store is the caller's mistake, wherever the text goes: a field, a change of one,
/// a filter, a search, or a document kept as JSON.
#[tokio::test]
async fn a_null_character_is_refused_in_words() {
    let Some(w) = world().await else { return };
    let m = w.manager.clone();
    let j = w.learner(&m, w.site_a, "Ada", "Brook", "high").await;
    let one = format!("/v1/records/learner/{}", j["id"].as_str().unwrap());
    let nul = "Bro\u{0}ok";
    let term = json!({"field": "last_name", "op": "contains", "value": nul});
    let cases = [
        (
            "a create",
            "POST",
            "/v1/records/learner".to_string(),
            Some(
                json!({ "site_id": w.site_a, "first_name": "Ben", "last_name": nul, "level": "high" }),
            ),
        ),
        ("an update", "PATCH", one, Some(json!({ "last_name": nul }))),
        (
            "a filter",
            "GET",
            format!("/v1/records/learner?{}", fq(&term)),
            None,
        ),
        (
            "a search",
            "GET",
            "/v1/records/learner?q=Bro%00ok".to_string(),
            None,
        ),
        (
            "a stored document",
            "POST",
            "/v1/views/learner".to_string(),
            Some(json!({ "name": "High", "definition": { "filter": term } })),
        ),
    ];
    for (what, method, path, body) in cases {
        let (st, e, _) = w.call(method, &path, &m, body).await;
        assert_eq!(
            (st, e["code"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("text.null_character")
            ),
            "NULL CHARACTER in {what}: {e}"
        );
    }
}
