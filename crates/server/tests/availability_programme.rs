//! Availability windows of a programme (gap G99, `packs/tutoring/blueprints/availability.yaml`) over HTTP on a real
//! database: a window names a party, a programme or both, never neither (`availability.owner_missing`); a programme's
//! windows are listed by `f.programme_id` with the programme's label, added and archived as the weekly grid does
//! (create, then the archive row command); who reads and keeps one follows its site, as for any window: the manager,
//! the site's coordinator; a coordinator of another site neither writes nor sees it; a tutor sees only windows naming
//! them (a programme window names no party); another agency's programme cannot be named.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// The manager is on the network; `coord` coordinates the north site, `south` the south site; `tutor` is at the north
/// site; `other` manages another agency.
const PEOPLE: [&str; 5] = ["manager", "coord", "south", "tutor", "other"];

struct W {
    s: Shared,
    _db: TestDb,
    tok: BTreeMap<&'static str, String>,
    id: BTreeMap<&'static str, Uuid>,
    north: Uuid,
    south: Uuid,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site, south) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[
            (net, None, "Network"),
            (site, Some(net), "North site"),
            (south, Some(net), "South site"),
        ],
    )
    .await;
    let id: BTreeMap<&'static str, Uuid> = PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    for (who, unit, role, scope) in [
        ("manager", net, "manager", vec![]),
        ("coord", site, "coordinator", vec![site]),
        ("south", south, "coordinator", vec![south]),
        ("tutor", site, "tutor", vec![]),
    ] {
        db.bootstrap_member(tenant, ActorId(id[who]), unit, role, &scope)
            .await;
    }
    let other_tenant = TenantId(Uuid::new_v4());
    db.add_tenant(other_tenant, true).await;
    let other_site = Uuid::new_v4();
    db.add_org(other_tenant, &[(other_site, None)]).await;
    db.bootstrap_member(
        other_tenant,
        ActorId(id["other"]),
        other_site,
        "manager",
        &[],
    )
    .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(server::edge::widest_rates(man).into_iter().fold(
            db.kernel(clock.clone()).with_manifest(man),
            |k, (key, v)| k.with_platform_setting(key, v).unwrap(),
        )),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        test_clock,
        edge: Default::default(),
    });
    let mut tok = BTreeMap::new();
    for who in PEOPLE {
        let t = if who == "other" { other_tenant } else { tenant };
        tok.insert(who, s.auth.issue(t, ActorId(id[who]), 3600).unwrap());
    }
    Some(W {
        s,
        _db: db,
        tok,
        id,
        north: site,
        south,
    })
}

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]));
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

    /// Creates a record as `who`, expecting 201, and returns its id.
    async fn create(&self, who: &str, entity: &str, body: J) -> String {
        let (st, j) = self
            .call(
                "POST",
                &format!("/v1/records/{entity}"),
                who,
                Some(body.clone()),
            )
            .await;
        assert_eq!(
            st,
            StatusCode::CREATED,
            "{who} creates {entity} {body}: {j}"
        );
        j["id"].as_str().expect("id").to_string()
    }

    fn code(j: &J) -> Option<&str> {
        j["code"].as_str()
    }
}

/// A weekly window body as the weekly grid sends it (`site_id` and the owner from the page, the typed window).
fn window(site: Uuid, owner: J) -> J {
    let mut b = json!({ "site_id": site, "kind": "available", "weekday": "mon", "start_minute": 540, "end_minute": 600, "valid_from": "2026-12-07" });
    for (k, v) in owner.as_object().unwrap() {
        b[k] = v.clone();
    }
    b
}

/// The items of a list as `who`.
async fn items(w: &W, who: &str, query: &str) -> Vec<J> {
    let (st, j) = w
        .call(
            "GET",
            &format!("/v1/records/availability?{query}"),
            who,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{who} lists {query}: {j}");
    j["items"].as_array().cloned().unwrap_or_default()
}

/// G99: the manager adds a programme's window and removes it, as the grid does; the list by programme holds only the
/// programme's windows, each with the programme's label; the site's coordinator reads them too.
#[tokio::test]
async fn a_programme_keeps_its_windows() {
    let Some(w) = world().await else { return };
    let prog = w
        .create("manager", "programme", json!({ "label": "Saturday club" }))
        .await;
    let tutor = w.id["tutor"].to_string();
    let party_window = w
        .create(
            "manager",
            "availability",
            window(w.north, json!({ "party_id": tutor })),
        )
        .await;
    let win = w
        .create(
            "manager",
            "availability",
            window(w.north, json!({ "programme_id": prog })),
        )
        .await;
    let by_programme = format!("f.programme_id={prog}");
    for who in ["manager", "coord"] {
        let got = items(&w, who, &by_programme).await;
        assert_eq!(
            got.iter()
                .map(|x| (
                    x["id"].as_str(),
                    x["programme_label"].as_str(),
                    x["party_id"].is_null()
                ))
                .collect::<Vec<_>>(),
            vec![(Some(win.as_str()), Some("Saturday club"), true)],
            "{who}: the programme's windows only, with its label"
        );
    }
    // a window may name both: it is the party's and the programme's
    let both = w
        .create(
            "manager",
            "availability",
            window(w.north, json!({ "programme_id": prog, "party_id": tutor })),
        )
        .await;
    assert_eq!(items(&w, "manager", &by_programme).await.len(), 2);
    // removed as the grid removes it: the archive row command
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/availability/{win}/archive"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "manager archives the window: {j}");
    let active: Vec<String> = items(&w, "manager", &format!("{by_programme}&f.status=active"))
        .await
        .iter()
        .map(|x| x["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(active, vec![both.clone()]);
    // the programme is fixed once the window exists (not an update field)
    let path = format!("/v1/records/availability/{party_window}");
    let (_, cur) = w.call("GET", &path, "manager", None).await;
    let (st, j) = w
        .call(
            "PATCH",
            &path,
            "manager",
            Some(json!({ "programme_id": prog, "version": cur["version"] })),
        )
        .await;
    assert_ne!(
        st,
        StatusCode::OK,
        "programme_id is not an update field: {j}"
    );
}

/// G99: whose window it is: a window naming neither a party nor a programme is refused with its declared reason, on
/// create and on a dry run, and nothing is written.
#[tokio::test]
async fn a_window_names_a_party_or_a_programme() {
    let Some(w) = world().await else { return };
    for path in [
        "/v1/records/availability",
        "/v1/records/availability?dry_run=true",
    ] {
        for owner in [json!({}), json!({ "party_id": null, "programme_id": null })] {
            let (st, j) = w
                .call(
                    "POST",
                    path,
                    "manager",
                    Some(window(w.north, owner.clone())),
                )
                .await;
            assert_eq!(
                (st, W::code(&j)),
                (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Some("availability.owner_missing")
                ),
                "a window naming neither a party nor a programme must be refused ({path} {owner}): {j}"
            );
        }
    }
    assert!(
        items(&w, "manager", "limit=100").await.is_empty(),
        "nothing written"
    );
}

/// G99: a programme window follows its site: a coordinator of another site cannot add one there, nor read, list,
/// change or archive it; a tutor (no party on it) does not see it; another agency's manager neither reads it nor
/// names our programme; our manager cannot name theirs.
#[tokio::test]
async fn programme_windows_stay_in_their_scope() {
    let Some(w) = world().await else { return };
    let prog = w
        .create("manager", "programme", json!({ "label": "Holiday camp" }))
        .await;
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/availability",
            "south",
            Some(window(w.north, json!({ "programme_id": prog }))),
        )
        .await;
    assert_eq!(
        (st, W::code(&j)),
        (StatusCode::NOT_FOUND, Some("field.ref_not_found")),
        "south coordinator adds a north programme window (the site is out of their view: not found): {j}"
    );
    let win = w
        .create(
            "manager",
            "availability",
            window(w.north, json!({ "programme_id": prog })),
        )
        .await;
    let path = format!("/v1/records/availability/{win}");
    for who in ["south", "tutor", "other"] {
        let (st, j) = w.call("GET", &path, who, None).await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "{who} reads a north programme window: {j}"
        );
        let (st, j) = w
            .call("POST", &format!("{path}/archive"), who, Some(json!({})))
            .await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "{who} archives a north programme window: {j}"
        );
        let (st, j) = w
            .call(
                "PATCH",
                &path,
                who,
                Some(json!({ "note": "x", "version": 1 })),
            )
            .await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "{who} edits a north programme window: {j}"
        );
    }
    for who in ["south", "tutor"] {
        let ids: Vec<J> = items(&w, who, &format!("f.programme_id={prog}"))
            .await
            .iter()
            .map(|x| x["id"].clone())
            .collect();
        assert!(
            !ids.contains(&json!(win)),
            "{who} lists a north programme window: {ids:?}"
        );
    }
    // the coordinator of the window's site keeps it
    let (st, j) = w.call("GET", &path, "coord", None).await;
    assert_eq!(st, StatusCode::OK, "north coordinator reads it: {j}");
    // across agencies: neither side names the other's programme
    let theirs = w
        .create("other", "programme", json!({ "label": "Their programme" }))
        .await;
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/availability",
            "manager",
            Some(window(w.north, json!({ "programme_id": theirs }))),
        )
        .await;
    assert_ne!(
        st,
        StatusCode::CREATED,
        "our manager names another agency's programme: {j}"
    );
    assert!(
        items(&w, "manager", &format!("f.programme_id={theirs}"))
            .await
            .is_empty(),
        "no window names their programme"
    );
}

/// Owner decision (4 Dec): a programme's windows say when the programme runs, so only managers add or change them.
/// The coordinator of the window's own site reads them but neither adds, changes nor archives one; they still keep
/// the people's windows of their site. The protection the mutation `availability-programme-manager-only` removes.
#[tokio::test]
async fn only_managers_set_a_programmes_windows() {
    let Some(w) = world().await else { return };
    let prog = w
        .create("manager", "programme", json!({ "label": "Holiday camp" }))
        .await;
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/availability",
            "coord",
            Some(window(w.north, json!({ "programme_id": prog }))),
        )
        .await;
    assert!(
        st == StatusCode::FORBIDDEN || st == StatusCode::NOT_FOUND,
        "a coordinator must not add a programme window, even at their own site: {st} {j}"
    );
    assert!(
        items(&w, "manager", &format!("f.programme_id={prog}"))
            .await
            .is_empty(),
        "the refused window was not stored"
    );
    // nor the south coordinator at theirs
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/availability",
            "south",
            Some(window(w.south, json!({ "programme_id": prog }))),
        )
        .await;
    assert!(
        st == StatusCode::FORBIDDEN || st == StatusCode::NOT_FOUND,
        "a coordinator must not add a programme window, even at their own site (south): {st} {j}"
    );
    let win = w
        .create(
            "manager",
            "availability",
            window(w.north, json!({ "programme_id": prog })),
        )
        .await;
    let path = format!("/v1/records/availability/{win}");
    let (st, j) = w.call("GET", &path, "coord", None).await;
    assert_eq!(st, StatusCode::OK, "the site's coordinator reads it: {j}");
    let version = j["version"].clone();
    let (st, j) = w
        .call(
            "PATCH",
            &path,
            "coord",
            Some(json!({ "note": "moved", "version": version })),
        )
        .await;
    assert!(
        st == StatusCode::FORBIDDEN || st == StatusCode::NOT_FOUND,
        "a coordinator must not change a programme window: {st} {j}"
    );
    let (st, j) = w
        .call("POST", &format!("{path}/archive"), "coord", Some(json!({})))
        .await;
    assert!(
        st.is_client_error(),
        "a coordinator must not archive a programme window: {st} {j}"
    );
    let (st, j) = w.call("GET", &path, "manager", None).await;
    assert_eq!(
        (st, j["status"].as_str(), j["note"].as_str()),
        (StatusCode::OK, Some("active"), None),
        "the window is unchanged: {j}"
    );
    // the manager changes it; the coordinator still keeps a person's window of their site
    let (st, j) = w
        .call(
            "PATCH",
            &path,
            "manager",
            Some(json!({ "note": "moved", "version": version })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "the manager changes it: {j}");
    let party = w.id["tutor"];
    w.create(
        "coord",
        "availability",
        window(w.north, json!({ "party_id": party })),
    )
    .await;
}
