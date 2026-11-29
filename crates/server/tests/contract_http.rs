//! Contract v1 over HTTP (`docs/contract-v1.md` §2): the envelopes of the generic records edge, the command route
//! and the problem document, frozen in `contracts/v<n>/http.json` (`contract-v1-2`). A response is reduced to its
//! shape: JSON types, keys of envelopes, and a record's own fields folded into one `<field>` entry (their names
//! come from the pack, not from the contract), so only a change of envelope fails here. The meta document is
//! frozen as its key sets. A real reference-data blueprint of the built-in pack is exercised (`service_type`).
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, app};
use tower::ServiceExt;

use fitness::contract::http::{answer as status_and, keys, merge, record, shape};

const ENTITY: &str = "service_type";

#[tokio::test]
async fn contract_v1_http_envelopes_are_unchanged_or_bumped() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let net = Uuid::new_v4();
    db.add_org_named(tenant, &[(net, None, "Network")]).await;
    let m = Uuid::new_v4();
    db.bootstrap_member(tenant, ActorId(m), net, "manager", &[])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone()).with_manifest(man)),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let tok = s.auth.issue(tenant, ActorId(m), 3600).unwrap();
    let call = |method: &'static str, path: String, body: Option<J>| {
        let s = s.clone();
        let tok = tok.clone();
        async move {
            let b = Request::builder()
                .method(method)
                .uri(&path)
                .header("authorization", format!("Bearer {tok}"));
            let req = match body {
                Some(j) => b
                    .header("content-type", "application/json")
                    .body(Body::from(j.to_string()))
                    .unwrap(),
                None => b.body(Body::empty()).unwrap(),
            };
            let resp = app(s).oneshot(req).await.unwrap();
            let st = resp.status().as_u16();
            let bytes = resp.into_body().collect().await.unwrap().to_bytes();
            let text = String::from_utf8_lossy(&bytes).to_string();
            // JSON, else no body (null), else the text itself (CSV).
            let body = match serde_json::from_str::<J>(&text) {
                Ok(j) => j,
                Err(_) if text.is_empty() => J::Null,
                Err(_) => J::String(text),
            };
            (st, body)
        }
    };
    let base = format!("/v1/records/{ENTITY}");
    let mut out: BTreeMap<&str, J> = BTreeMap::new();

    let new = json!({ "name": "Homework help" });
    let (st, b) = call("POST", format!("{base}?dry_run=true"), Some(new.clone())).await;
    out.insert(
        "records.create.dry_run",
        status_and(
            st,
            // Every envelope key, not only the known ones: a key added to the answer is a change of shape.
            {
                let mut env = shape(&b);
                env["record"] = record(&b["record"]);
                env
            },
        ),
    );
    assert_eq!(b.as_object().map(|o| o.len()), Some(2), "{b}");
    let (st, b) = call("POST", base.clone(), Some(new)).await;
    assert_eq!(st, 201, "{b}");
    out.insert("records.create", status_and(st, record(&b)));
    let id = b["id"].as_str().unwrap().to_string();
    let version = b["version"].clone();

    let (st, b) = call("GET", format!("{base}/{id}"), None).await;
    out.insert("records.detail", status_and(st, record(&b)));
    let (st, b) = call("GET", base.clone(), None).await;
    let items: Vec<J> = b["items"].as_array().unwrap().iter().map(record).collect();
    let mut list = b.clone();
    list["items"] = json!([items.iter().cloned().reduce(|p, q| merge(&p, &q))]);
    let list = match list {
        J::Object(o) => J::Object(
            o.into_iter()
                .map(|(k, v)| {
                    let v = if k == "items" { v } else { shape(&v) };
                    (k, v)
                })
                .collect(),
        ),
        _ => unreachable!(),
    };
    out.insert("records.list", status_and(st, list));
    let (st, b) = call("GET", format!("{base}/count"), None).await;
    out.insert("records.count", status_and(st, shape(&b)));

    let (st, b) = call(
        "PATCH",
        format!("{base}/{id}"),
        Some(json!({ "name": "Homework club", "version": version })),
    )
    .await;
    assert_eq!(st, 200, "{b}");
    out.insert("records.update", status_and(st, record(&b)));
    // Stale write: the problem document with its declared parameters.
    let (st, b) = call(
        "PATCH",
        format!("{base}/{id}"),
        Some(json!({ "name": "Again", "version": version })),
    )
    .await;
    assert_eq!(b["code"], "record.stale", "{b}");
    out.insert("problem.stale", status_and(st, shape(&b)));
    let (st, b) = call("GET", format!("{base}/{}", Uuid::new_v4()), None).await;
    out.insert("problem.not_found", status_and(st, shape(&b)));
    let (st, b) = call("POST", base.clone(), Some(json!({ "nope": 1 }))).await;
    out.insert("problem.invalid", status_and(st, shape(&b)));

    let (st, b) = call("POST", format!("{base}/{id}/archive"), None).await;
    assert_eq!(st, 200, "{b}");
    out.insert("records.command", status_and(st, record(&b)));
    let (st, b) = call(
        "POST",
        format!("/v1/commands/service_types/{id}/reactivate?dry_run=true"),
        Some(json!({})),
    )
    .await;
    assert_eq!(st, 200, "{b}");
    out.insert(
        "commands.run",
        status_and(
            st,
            // Every envelope key, not only the known ones: a key added to the answer is a change of shape.
            {
                let mut env = shape(&b);
                env["record"] = record(&b["record"]);
                env
            },
        ),
    );

    let (st, b) = call("GET", format!("/v1/meta/{ENTITY}"), None).await;
    let fields = b["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(keys)
        .reduce(|p, q| merge(&p, &q))
        .unwrap();
    let commands = b["commands"]
        .as_object()
        .unwrap()
        .values()
        .map(keys)
        .reduce(|p, q| merge(&p, &q))
        .unwrap();
    out.insert("records.meta", status_and(st, json!({ "keys": keys(&b), "fields[]": fields, "commands.*": commands, "list": keys(&b["list"]) })));

    // Saved views of the list: save, read, rename, delete.
    let (st, b) = call(
        "POST",
        format!("/v1/views/{ENTITY}"),
        Some(
            json!({ "name": "Mine", "definition": { "sort": { "field": "name", "dir": "asc" } } }),
        ),
    )
    .await;
    assert_eq!(st, 201, "{b}");
    out.insert("views.create", status_and(st, shape(&b)));
    let vid = b["id"].as_str().unwrap().to_string();
    let (st, b) = call("GET", format!("/v1/views/{ENTITY}"), None).await;
    out.insert("views.list", status_and(st, shape(&b)));
    let (st, b) = call(
        "PATCH",
        format!("/v1/views/{ENTITY}/{vid}"),
        Some(json!({ "name": "Ours" })),
    )
    .await;
    assert_eq!(st, 200, "{b}");
    out.insert("views.update", status_and(st, shape(&b)));
    let (st, b) = call("DELETE", format!("/v1/views/{ENTITY}/{vid}"), None).await;
    out.insert("views.delete", status_and(st, shape(&b)));
    // The CSV export: a text body whose first line holds the quoted field labels.
    let (st, b) = call("GET", format!("{base}/export.csv"), None).await;
    let csv = b.as_str().unwrap_or_default();
    let header = csv.lines().next().unwrap_or_default();
    let quoted = !header.is_empty()
        && header
            .split(',')
            .all(|c| c.starts_with('"') && c.ends_with('"'));
    out.insert("records.export_csv", status_and(st, json!({ "header_cells_quoted": quoted, "line_end": if csv.contains("\r\n") { "crlf" } else { "lf" } })));

    // Agency settings (docs/ui-directory-settings-api.md §2): the document, a change and its preview, read and
    // written by the pack's admin role. Each item's `value` and `default` take the key's declared type, so they fold
    // to one `value` entry (the registry decides them, not the contract); the rest is merged over the items.
    let admin = Uuid::new_v4();
    db.bootstrap_member(tenant, ActorId(admin), net, "coordinator", &[net])
        .await;
    let admin_tok = s.auth.issue(tenant, ActorId(admin), 3600).unwrap();
    let settings_call = |method: &'static str, path: &'static str, body: Option<J>| {
        let s = s.clone();
        let tok = admin_tok.clone();
        async move {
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
            let resp = app(s).oneshot(req).await.unwrap();
            let st = resp.status().as_u16();
            let bytes = resp.into_body().collect().await.unwrap().to_bytes();
            (st, serde_json::from_slice::<J>(&bytes).unwrap())
        }
    };
    let settings_doc = |b: &J| {
        let mut env = shape(b);
        env["items"] = json!([b["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| {
                let mut x = shape(i);
                x["value"] = json!("value");
                x["default"] = json!("value");
                x
            })
            .reduce(|p, q| merge(&p, &q))]);
        env
    };
    let (st, b) = settings_call("GET", "/v1/settings", None).await;
    assert_eq!(st, 200, "{b}");
    out.insert("settings.get", status_and(st, settings_doc(&b)));
    let change =
        json!({ "version": b["version"], "values": { "tenant.week_starts_on": "sunday" } });
    let (st, b) = settings_call("PATCH", "/v1/settings?dry_run=true", Some(change.clone())).await;
    assert_eq!(st, 200, "{b}");
    out.insert("settings.patch.dry_run", status_and(st, settings_doc(&b)));
    let (st, b) = settings_call("PATCH", "/v1/settings", Some(change)).await;
    assert_eq!(st, 200, "{b}");
    out.insert("settings.patch", status_and(st, settings_doc(&b)));

    let text = serde_json::to_string_pretty(&out).unwrap() + "\n";
    if let Ok(p) = std::env::var("CONTRACT_DUMP") {
        std::fs::write(p, &text).unwrap();
    }
    if let Err(e) = fitness::contract::check(
        &fitness::root(),
        "http.json",
        &text,
        std::env::var("CONTRACT_BLESS").as_deref() == Ok("1"),
    ) {
        panic!("{e}");
    }
}

/// The reduction keeps what the contract fixes and folds what the pack decides: a renamed envelope key, a new one,
/// or a changed type is a different shape; a different record field is not.
#[test]
fn shapes_tell_envelopes_from_pack_fields() {
    let a = record(&json!({ "id": "x", "version": 1, "name": "a", "_can": { "edit": true } }));
    let b = record(
        &json!({ "id": "y", "version": 2, "title": "b", "size": 3, "_can": { "edit": false, "archive": true } }),
    );
    assert_eq!(a, b);
    assert_ne!(
        a,
        record(&json!({ "id": "x", "rev": 1, "name": "a", "_can": { "edit": true } }))
    );
    assert_ne!(
        a,
        record(&json!({ "id": "x", "version": "1", "name": "a", "_can": { "edit": true } }))
    );
    assert_ne!(
        a,
        record(&json!({ "id": "x", "version": 1, "tenant_id": "t", "_can": { "edit": true } }))
    );
    assert_ne!(
        shape(&json!({ "code": "a", "params": {}, "status": 404 })),
        shape(&json!({ "code": "a", "params": {}, "status": "404" }))
    );
    assert_eq!(
        merge(&json!("null"), &json!("string")),
        json!("null|string")
    );
}
