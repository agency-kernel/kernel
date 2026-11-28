//! Gap 4, the kernel wall: every records entry point refuses an entity whose module is off for the tenant, with the
//! answer of a route that does not exist (`route.not_found`, no parameters), and serves it when the module is on
//! (the same call, the same data: the check is not vacuous). A stored module set this build does not accept fails
//! closed (`module.set_invalid`) until it is published again.
use std::sync::Arc;

use kernel_api::{
    ActorId, ListQuery, PortError, PortResult, Record, RecordId, Records, Value, Write,
};
use manifest::Manifest;
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::{Browse, Kernel, PrincipalInfo, StaticDirectory};

/// The tutoring pack with `modules.enabled` set to `on` at pack level.
fn pack_on(on: &[&str]) -> &'static Manifest {
    let mut m = manifest::tutoring().clone();
    m.pack_config
        .insert("modules.enabled".into(), serde_json::json!(on));
    Box::leak(Box::new(m))
}

/// Every entry point, on one occurrence (module `scheduling`): (name, outcome).
async fn every_entry_point(
    k: &Kernel,
    c: &kernel_api::RequestCtx,
    occ: Uuid,
    site: Uuid,
    t: &TenantFx,
) -> Vec<(&'static str, PortResult<()>)> {
    let id = RecordId(occ);
    let title = || Record::from([("title".to_string(), Value::Text("renamed".into()))]);
    let reason = || Record::from([("reason".to_string(), Value::Text("site_closed".into()))]);
    let cancel = || Write::Command {
        entity: "occurrences".into(),
        id,
        command: "cancel".into(),
        inputs: reason(),
        fields: Record::new(),
    };
    let new_occ = Record::from([
        ("id".to_string(), Value::Uuid(Uuid::new_v4())),
        ("site_id".to_string(), Value::Uuid(site)),
        ("provider_id".to_string(), Value::Uuid(t.tutors[0])),
        ("beneficiary_id".to_string(), Value::Uuid(t.children[0])),
        ("title".to_string(), Value::Text("new".into())),
        (
            "starts_at".to_string(),
            Value::Time(chrono::DateTime::from_timestamp(NOW + 7200, 0).unwrap()),
        ),
        (
            "ends_at".to_string(),
            Value::Time(chrono::DateTime::from_timestamp(NOW + 10800, 0).unwrap()),
        ),
    ]);
    let row = k.get(c, "occurrences", id).await;
    vec![
        (
            "list",
            ok(k.list(c, "occurrences", ListQuery::default()).await),
        ),
        ("get", ok(row.clone())),
        (
            "browse",
            ok(k.browse(c, "occurrences", Browse::default()).await),
        ),
        (
            "permits",
            match &row {
                Ok(r) => ok(k.record_permits(c, "occurrences", r).await),
                // With the module off there is no row to ask about: the module check comes first anyway.
                Err(_) => ok(k
                    .record_permits(
                        c,
                        "occurrences",
                        &Record::from([("id".to_string(), Value::Uuid(occ))]),
                    )
                    .await),
            },
        ),
        ("dry_run", ok(k.dry_run(c, vec![cancel()]).await)),
        // A fresh row: the update is computed from version 1, the batch after it from version 2.
        (
            "update",
            ok(k.update(c, "occurrences", id, at_version(title(), 1)).await),
        ),
        (
            "batch",
            ok(k.batch(
                c,
                vec![Write::Update {
                    entity: "occurrences".into(),
                    id,
                    fields: at_version(title(), 2),
                }],
            )
            .await),
        ),
        ("create", ok(k.create(c, "occurrences", new_occ).await)),
        (
            "command",
            ok(
                k.command(c, "occurrences", id, "cancel", reason(), Record::new())
                    .await,
            ),
        ),
    ]
}

async fn occ_count(admin: &tokio_postgres::Client, t: kernel_api::TenantId) -> i64 {
    admin
        .query_one(
            "SELECT count(*) FROM public.occurrences WHERE tenant_id = $1",
            &[&t.0],
        )
        .await
        .expect("count")
        .get(0)
}

fn ok<T>(r: PortResult<T>) -> PortResult<()> {
    r.map(|_| ())
}

fn hidden(r: &PortResult<()>) -> bool {
    matches!(r, Err(PortError::Refused(x)) if x.code == "route.not_found" && x.params.is_empty())
}

#[tokio::test]
async fn every_entry_point_refuses_an_off_module_and_serves_an_on_one() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let t = seed_tenant(&admin, "public").await;
    add_tenant(&admin, t.id.0, "shared", None, None).await;
    let coord = Uuid::new_v4();
    let dir = Arc::new(StaticDirectory::default());
    dir.insert(
        t.id,
        ActorId(coord),
        PrincipalInfo {
            roles: vec!["coordinator".into()],
            scope: vec![t.org.net],
            children: vec![],
        },
    );
    let c = ctx(t.id, coord);
    let site = t.org.sites[0][0];
    let seed = || Occ {
        site,
        provider: t.tutors[0],
        beneficiary: t.children[0],
        substitute: None,
        status: "planned",
        starts_at: NOW + 3600,
    };
    // Module off: every entry point gives the unknown-route answer, nothing is written.
    let off = db.kernel_for(dir.clone(), NOW, pack_on(&["roster"]));
    let occ = insert_occ(&admin, "public", t.id, &seed()).await;
    let before = occ_count(&admin, t.id).await;
    for (name, r) in every_entry_point(&off, &c, occ, site, &t).await {
        assert!(hidden(&r), "{name} with the module off: {r:?}");
    }
    assert_eq!(occ_count(&admin, t.id).await, before, "nothing written");
    // Module on, fresh occurrence: every entry point gets past the module check.
    let on = db.kernel_for(dir.clone(), NOW, pack_on(&["scheduling", "roster"]));
    let occ = insert_occ(&admin, "public", t.id, &seed()).await;
    for (name, r) in every_entry_point(&on, &c, occ, site, &t).await {
        assert!(!hidden(&r), "{name} with the module on: {r:?}");
        assert!(r.is_ok(), "{name} with the module on: {r:?}");
    }
    // A stored set this build does not accept (here: a module it does not have) fails closed until republished.
    admin
        .execute(
            "INSERT INTO public.config_values (tenant_id, id, key, value) VALUES ($1, $2, 'modules.enabled', $3)",
            &[&t.id.0, &Uuid::new_v4(), &serde_json::json!(["scheduling", "retired_module"])],
        )
        .await
        .expect("stored set");
    let e = on
        .list(&c, "occurrences", ListQuery::default())
        .await
        .expect_err("stale set");
    let r = e.reason();
    assert_eq!(
        (r.code.as_str(), r.params["refusal"].as_str()),
        ("module.set_invalid", Some("module.unknown")),
        "{r:?}"
    );
    assert!(
        on.enabled_modules(&c).await.is_err(),
        "the edge sees it too"
    );
    db.drop_all(&[]).await;
}
