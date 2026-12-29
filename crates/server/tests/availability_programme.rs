//! Availability windows of a programme (gap G99, `packs/tutoring/blueprints/availability.yaml`) over HTTP on a real
//! database: a window names a party, a programme or both, never neither (`availability.owner_missing`); a programme's
//! windows are listed by `f.programme_id` with the programme's label, added and archived as the weekly grid does
//! (create, then the archive row command); who reads and keeps one follows its site, as for any window: the manager,
//! the site's coordinator; a coordinator of another site neither writes nor sees it; a tutor sees only windows naming
//! them (a programme window names no party); another agency's programme cannot be named. A programme's window may
//! name no site (k-programme-window-site): it is then read by the staff who read the programme, set by the managers,
//! and a person's window still names its site (`availability.site_missing`).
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
/// site; `remote` coordinates remote delivery across the agency; `other` manages another agency.
const PEOPLE: [&str; 6] = ["manager", "coord", "south", "tutor", "remote", "other"];

struct W {
    s: Shared,
    _db: TestDb,
    tok: BTreeMap<&'static str, String>,
    id: BTreeMap<&'static str, Uuid>,
    north: Uuid,
    south: Uuid,
    tenant: TenantId,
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
        ("remote", net, "remote_coordinator", vec![net]),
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
        tenant,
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

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// G-PCW-18: people are listed by a weekly window (`list.related` availability, `exists`): a Monday window that
/// covers 16:00 to 18:00 keeps Ann, not Bob (a Tuesday), nor Cid (an archived window), nor Eve (unavailable then).
/// Dan's window is at the south site: the manager finds him, the north coordinator, who may not see that window, does
/// not. A condition on a field the set does not name (whatever it holds), an `exists` inside another, an unknown set
/// and a set without conditions are refused.
#[tokio::test]
async fn people_are_listed_by_an_availability_slot() {
    let Some(w) = world().await else { return };
    let mut wins = BTreeMap::new();
    for (last, site, day, kind) in [
        ("Ann", w.north, "mon", "available"),
        ("Bob", w.north, "tue", "available"),
        ("Cid", w.north, "mon", "available"),
        ("Dan", w.south, "mon", "available"),
        ("Eve", w.north, "mon", "unavailable"),
    ] {
        let actor = Uuid::new_v4();
        w._db
            .bootstrap_member(w.tenant, ActorId(actor), w.north, "tutor", &[])
            .await;
        w.create(
            "manager",
            "individual",
            json!({ "site_id": w.north, "first_name": "Sam", "last_name": last, "kind": "tutor", "actor_id": actor }),
        )
        .await;
        let mut b = window(site, json!({ "party_id": actor }));
        b["weekday"] = json!(day);
        b["kind"] = json!(kind);
        b["start_minute"] = json!(960);
        b["end_minute"] = json!(1140);
        wins.insert(last, w.create("manager", "availability", b).await);
    }
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/availability/{}/archive", wins["Cid"]),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let slot = json!({ "and": [
        { "field": "weekday", "op": "eq", "value": "mon" },
        { "field": "start_minute", "op": "range", "to": 961 },
        { "field": "end_minute", "op": "range", "from": 1080 },
    ] });
    let ask = |who: &'static str, inner: J| {
        let w = &w;
        async move {
            let f = json!({ "field": "availability", "op": "exists", "where": inner });
            let q = format!(
                "/v1/records/individual?sort=last_name&filter={}",
                enc(&f.to_string())
            );
            w.call("GET", &q, who, None).await
        }
    };
    let names = |j: &J| -> Vec<String> {
        (j["items"].as_array().into_iter().flatten())
            .map(|r| r["last_name"].as_str().unwrap_or_default().to_string())
            .collect()
    };
    let (st, j) = ask("manager", slot.clone()).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        names(&j),
        ["Ann", "Dan"],
        "RELATED EXISTS: the people with that slot"
    );
    let (st, j) = ask("coord", slot.clone()).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        names(&j),
        ["Ann"],
        "RELATED EXISTS: a window the reader may not see makes a person match"
    );
    for (inner, code) in [
        (
            json!({ "field": "party_id", "op": "eq", "value": Uuid::new_v4() }),
            "list.not_filterable",
        ),
        (
            json!({ "field": "note", "op": "eq", "value": "x" }),
            "list.not_filterable",
        ),
        (
            json!({ "field": "status", "op": "eq", "value": "archived" }),
            "list.not_filterable",
        ),
        (
            json!({ "field": "availability", "op": "exists", "where": { "field": "weekday", "op": "eq", "value": "mon" } }),
            "filter.nested_exists",
        ),
    ] {
        let (st, j) = ask("manager", inner.clone()).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code)),
            "RELATED REFUSED: {inner}: {j}"
        );
    }
    for f in [
        json!({ "field": "slots", "op": "exists", "where": slot }),
        json!({ "field": "availability", "op": "exists" }),
    ] {
        let q = format!("/v1/records/individual?filter={}", enc(&f.to_string()));
        let (st, j) = w.call("GET", &q, "manager", None).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{f}: {j}");
    }
}

/// G-PCW-18: a saved view keeps its `exists` filter whole, on save and on read, and opens filtered.
#[tokio::test]
async fn a_saved_view_keeps_its_exists_filter() {
    let Some(w) = world().await else { return };
    let f = json!({ "field": "availability", "op": "exists", "where": { "field": "weekday", "op": "eq", "value": "mon" } });
    let (st, j) = w
        .call(
            "POST",
            "/v1/views/individual",
            "manager",
            Some(json!({ "name": "Mondays", "definition": { "filter": f } })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(
        j["definition"]["filter"], f,
        "VIEW EXISTS: a saved view drops its exists filter: {j}"
    );
    let (st, j) = w.call("GET", "/v1/views/individual", "manager", None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let v = (j["items"].as_array().into_iter().flatten())
        .find(|v| v["name"] == "Mondays")
        .unwrap_or_else(|| panic!("{j}"));
    assert_eq!(v["definition"]["filter"], f, "VIEW EXISTS: read back: {v}");
    assert_eq!(v["degraded"], json!([]), "{v}");
}

/// G-PCW-18: with the module of the related set's records off, an `exists` term matches nobody and the meta
/// offers no set, as a count of that module reads nothing.
#[tokio::test]
async fn an_exists_term_reads_nothing_of_a_module_that_is_off() {
    let Some(w) = world().await else { return };
    let actor = Uuid::new_v4();
    w._db
        .bootstrap_member(w.tenant, ActorId(actor), w.north, "tutor", &[])
        .await;
    w.create(
        "manager",
        "individual",
        json!({ "site_id": w.north, "first_name": "Sam", "last_name": "Ann", "kind": "tutor", "actor_id": actor }),
    )
    .await;
    w.create(
        "manager",
        "availability",
        window(w.north, json!({ "party_id": actor })),
    )
    .await;
    let f = json!({ "field": "availability", "op": "exists", "where": { "field": "weekday", "op": "eq", "value": "mon" } });
    let q = format!("/v1/records/individual?filter={}", enc(&f.to_string()));
    let (st, on) = w.call("GET", &q, "manager", None).await;
    assert_eq!(st, StatusCode::OK, "{on}");
    assert!(!on["items"].as_array().unwrap().is_empty(), "{on}");
    let (_, meta) = w.call("GET", "/v1/meta/individual", "manager", None).await;
    assert_eq!(
        meta["list"]["operators"]["availability"],
        json!(["exists"]),
        "{meta}"
    );
    w._db
        .exec(&format!(
            "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', 'modules.enabled', '[]'::jsonb);",
            w.tenant.0,
            Uuid::new_v4(),
        ))
        .await;
    let (st, j) = w.call("GET", &q, "manager", None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        j["items"],
        json!([]),
        "EXISTS MODULE: an exists term reads the records of a module that is off: {j}"
    );
    let (_, meta) = w.call("GET", "/v1/meta/individual", "manager", None).await;
    assert!(
        meta["list"]["operators"].get("availability").is_none(),
        "EXISTS MODULE META: the meta offers a set of a module that is off: {meta}"
    );
}

/// A window body with no site: a programme's window for the whole agency (k-programme-window-site).
fn agency_window(owner: J) -> J {
    let mut b = window(Uuid::nil(), owner);
    b.as_object_mut().unwrap().remove("site_id");
    b
}

/// Can `who` read the window `win` (its own read and the programme's list agree)?
/// The list has no filter: one by a programme the reader cannot see would hide the window whatever the policies say.
async fn reads(w: &W, who: &str, win: &str) -> bool {
    let (st, _) = w
        .call("GET", &format!("/v1/records/availability/{win}"), who, None)
        .await;
    let listed = items(w, who, "limit=200")
        .await
        .iter()
        .any(|x| x["id"].as_str() == Some(win));
    assert_eq!(
        st == StatusCode::OK,
        listed,
        "{who}: the read ({st}) and the list must agree on {win}"
    );
    listed
}

/// k-programme-window-site: a programme's window may name no site (when it runs, for the whole agency). It is read by
/// the staff who read the programme: with no role listed, every coordinator and the remote coordinator; with roles,
/// only those listed, and a change of the programme's roles moves its windows with it (the copied `programme_roles`).
/// A tutor reads none. The protection the mutations `bok-pws-coordinator-follows-programme` and
/// `bok-pws-remote-follows-programme` remove.
#[tokio::test]
async fn an_agency_window_is_read_by_who_reads_its_programme() {
    let Some(w) = world().await else { return };
    let open = w
        .create("manager", "programme", json!({ "label": "Saturday club" }))
        .await;
    let listed = w
        .create(
            "manager",
            "programme",
            json!({ "label": "Tutor training", "roles": ["tutor"] }),
        )
        .await;
    let open_win = w
        .create(
            "manager",
            "availability",
            agency_window(json!({ "programme_id": open })),
        )
        .await;
    let listed_win = w
        .create(
            "manager",
            "availability",
            agency_window(json!({ "programme_id": listed })),
        )
        .await;
    let (_, j) = w
        .call(
            "GET",
            &format!("/v1/records/availability/{listed_win}"),
            "manager",
            None,
        )
        .await;
    assert_eq!(
        (j["site_id"].clone(), j["programme_roles"].clone()),
        (J::Null, json!(["tutor"])),
        "no site, the programme's roles copied: {j}"
    );
    for who in ["manager", "coord", "south", "remote"] {
        assert!(
            reads(&w, who, &open_win).await,
            "{who} reads the open programme's window"
        );
    }
    assert!(reads(&w, "manager", &listed_win).await);
    for who in ["coord", "south", "remote", "tutor", "other"] {
        assert!(
            !reads(&w, who, &listed_win).await,
            "{who} must not read a window of a programme that does not list them"
        );
    }
    assert!(
        !reads(&w, "tutor", &open_win).await,
        "a tutor reads no programme window"
    );
    // the programme now lists coordinators too: its windows follow, in the same write
    let path = format!("/v1/records/programme/{listed}");
    let (_, cur) = w.call("GET", &path, "manager", None).await;
    let (st, j) = w
        .call(
            "PATCH",
            &path,
            "manager",
            Some(json!({ "roles": ["tutor", "coordinator"], "version": cur["version"] })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "the manager lists coordinators: {j}");
    for who in ["coord", "south"] {
        assert!(reads(&w, who, &listed_win).await, "{who} now reads it");
    }
    assert!(
        !reads(&w, "remote", &listed_win).await,
        "the remote coordinator is still not listed"
    );
    // no role listed any more: every member who plans reads it
    let (_, cur) = w.call("GET", &path, "manager", None).await;
    let (st, j) = w
        .call(
            "PATCH",
            &path,
            "manager",
            Some(json!({ "roles": [], "version": cur["version"] })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "the manager lists no role: {j}");
    assert!(
        reads(&w, "remote", &listed_win).await,
        "the remote coordinator reads it"
    );
    assert!(
        !reads(&w, "tutor", &listed_win).await,
        "a tutor still reads no programme window"
    );
}

/// k-programme-window-site: an agency-wide window is the managers' to set, as every programme window (owner decision,
/// 4 Dec): a coordinator who reads it neither adds, changes nor archives one.
#[tokio::test]
async fn an_agency_window_is_set_by_the_managers() {
    let Some(w) = world().await else { return };
    let prog = w
        .create("manager", "programme", json!({ "label": "Saturday club" }))
        .await;
    for who in ["coord", "remote"] {
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/availability",
                who,
                Some(agency_window(json!({ "programme_id": prog }))),
            )
            .await;
        assert!(
            st == StatusCode::FORBIDDEN || st == StatusCode::NOT_FOUND,
            "{who} must not add an agency-wide programme window: {st} {j}"
        );
    }
    let win = w
        .create(
            "manager",
            "availability",
            agency_window(json!({ "programme_id": prog })),
        )
        .await;
    assert_eq!(
        items(&w, "manager", &format!("f.programme_id={prog}"))
            .await
            .len(),
        1
    );
    let path = format!("/v1/records/availability/{win}");
    for who in ["coord", "remote"] {
        let (st, j) = w.call("GET", &path, who, None).await;
        assert_eq!(st, StatusCode::OK, "{who} reads it: {j}");
        let (st, j) = w
            .call(
                "PATCH",
                &path,
                who,
                Some(json!({ "note": "moved", "version": j["version"] })),
            )
            .await;
        assert!(
            st == StatusCode::FORBIDDEN || st == StatusCode::NOT_FOUND,
            "{who} must not change it: {st} {j}"
        );
        let (st, j) = w
            .call("POST", &format!("{path}/archive"), who, Some(json!({})))
            .await;
        assert!(st.is_client_error(), "{who} must not archive it: {st} {j}");
    }
    let (_, j) = w.call("GET", &path, "manager", None).await;
    assert_eq!(
        (j["status"].as_str(), j["note"].as_str()),
        (Some("active"), None),
        "unchanged: {j}"
    );
}

/// k-programme-window-site: only a programme's window may name no site. A person's window, alone or with a programme,
/// is refused without one (`availability.site_missing`), on create and on a dry run, and nothing is written.
#[tokio::test]
async fn a_persons_window_names_its_site() {
    let Some(w) = world().await else { return };
    let prog = w
        .create("manager", "programme", json!({ "label": "Saturday club" }))
        .await;
    let tutor = w.id["tutor"].to_string();
    for path in [
        "/v1/records/availability",
        "/v1/records/availability?dry_run=true",
    ] {
        for owner in [
            json!({ "party_id": tutor }),
            json!({ "party_id": tutor, "programme_id": prog }),
        ] {
            let (st, j) = w
                .call("POST", path, "manager", Some(agency_window(owner.clone())))
                .await;
            assert_eq!(
                (st, W::code(&j)),
                (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Some("availability.site_missing")
                ),
                "a person's window with no site must be refused ({path} {owner}): {j}"
            );
        }
    }
    assert!(
        items(&w, "manager", "limit=100").await.is_empty(),
        "nothing written"
    );
}
