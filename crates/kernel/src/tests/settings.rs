//! Agency settings (docs/ui-directory-settings-api.md §2) on a real database: the document's keys, sources and
//! bounds, access (staff view, `admin.roles` edit, everyone else nothing), the typed per-key refusals, the stale
//! version, a dry run that writes nothing, `null` back to the pack or platform value, and strict tenancy (one
//! tenant's values and version are never read or written from another).
use std::sync::Arc;

use kernel_api::{ActorId, PortError, Reason, RequestCtx, TenantId};
use serde_json::{Value as J, json};
use uuid::Uuid;

use crate::testkit::TestDb;
use crate::{FixedClock, Kernel, SettingSource, SettingsChange, SettingsDoc};

/// A pack-set int key (`series.max_occurrences`: 120 in the tutoring pack, declared 1..=1000).
const PACKED: &str = "series.max_occurrences";
/// A key only the platform and tenant set (`tenant.time_zone`, default UTC).
const ZONE: &str = "tenant.time_zone";
/// A `ceiling` key (`edge.read_per_minute`, declared 1..=100000): the platform value bounds a tenant's.
const CEILING: &str = "edge.read_per_minute";
const PLATFORM_CEILING: i64 = 300;

struct World {
    db: TestDb,
    k: Arc<Kernel>,
    tenant: TenantId,
    admin: RequestCtx,
    tutor: RequestCtx,
    parent: RequestCtx,
}

async fn tenant_with_members(db: &TestDb) -> (TenantId, RequestCtx, RequestCtx, RequestCtx) {
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let net = Uuid::new_v4();
    db.add_org(tenant, &[(net, None)]).await;
    let (a, t, p) = (
        ActorId(Uuid::new_v4()),
        ActorId(Uuid::new_v4()),
        ActorId(Uuid::new_v4()),
    );
    // The pack's `admin.roles` is [manager]; the admin coordinates the network too.
    db.bootstrap_admin(tenant, a, net, &[net]).await;
    db.bootstrap_member(tenant, t, net, "tutor", &[]).await;
    db.bootstrap_member(tenant, p, net, "parent", &[]).await;
    (
        tenant,
        RequestCtx::user(tenant, a),
        RequestCtx::user(tenant, t),
        RequestCtx::user(tenant, p),
    )
}

async fn world() -> Option<World> {
    let db = TestDb::new().await?;
    let (tenant, admin, tutor, parent) = tenant_with_members(&db).await;
    let k = Arc::new(
        db.kernel(Arc::new(FixedClock(0)))
            .with_manifest(manifest::tutoring())
            .with_platform_setting(CEILING, json!(PLATFORM_CEILING))
            .unwrap(),
    );
    Some(World {
        db,
        k,
        tenant,
        admin,
        tutor,
        parent,
    })
}

fn change(version: i64, values: &[(&str, Option<J>)]) -> SettingsChange {
    SettingsChange {
        confirmed: Default::default(),
        version,
        values: values
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect(),
        reason: None,
    }
}

fn item<'a>(d: &'a SettingsDoc, key: &str) -> &'a crate::SettingItem {
    d.items
        .iter()
        .find(|i| i.key == key)
        .unwrap_or_else(|| panic!("{key} is in the document"))
}

impl World {
    async fn stored(&self, tenant: TenantId) -> i64 {
        self.db.count(tenant, "config_values").await
    }
    async fn trail(&self, tenant: TenantId) -> i64 {
        self.db
            .scalar(&format!(
                "SELECT count(*) FROM trail WHERE tenant_id = '{}' AND entity = 'config_values'",
                tenant.0
            ))
            .await
    }
}

/// Waits until `n` backends of this test's database wait on a lock (polled from `pg_stat_activity`, at most 30 s),
/// so a concurrency test acts once its writers are really held, not after a guessed sleep. Polled on a connection of
/// its own outside any transaction: inside one, `pg_stat_activity` is a snapshot taken at its first read.
pub(super) async fn waiting_on_locks(db: &TestDb, n: i64) {
    let (c, conn) = tokio_postgres::connect(&db.owner_url(), tokio_postgres::NoTls)
        .await
        .unwrap();
    tokio::spawn(conn);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let waiting: i64 = c
            .query_one(
                "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock'",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        if waiting >= n {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{n} writer(s) waiting on a lock within 30 s (saw {waiting})"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// The refusal of `r`; a change or read that went through fails with `why` (the assertion a mutation looks for).
fn refused(r: kernel_api::PortResult<SettingsDoc>, why: &str) -> PortError {
    match r {
        Ok(d) => panic!("{why}: it went through (version {})", d.version),
        Err(e) => e,
    }
}

fn refusals(e: PortError) -> Vec<Reason> {
    match e {
        PortError::Invalid(r) | PortError::Refused(r) => r.each(),
        other => panic!("a typed refusal, got {other:?}"),
    }
}

/// G-PCL-30: a duration key says the unit its value counts in, so a settings screen shows it in a unit people read;
/// any other key says none.
#[tokio::test]
async fn a_duration_key_says_its_unit() {
    let Some(w) = world().await else { return };
    let d = w.k.settings(&w.admin).await.unwrap();
    assert_eq!(
        item(&d, "occurrence.justify_window_minutes").unit,
        Some("minutes"),
        "G-PCL-30: A DURATION SAYS ITS UNIT"
    );
    assert_eq!(
        item(&d, "tenant.time_zone").unit,
        None,
        "another key says none"
    );
    let durations = d.items.iter().filter(|i| i.unit.is_some()).count();
    assert!(
        durations > 1,
        "every duration a tenant sets says its unit ({durations})"
    );
}

#[tokio::test]
async fn the_document_lists_every_tenant_key_in_registry_order_with_its_source_and_bounds() {
    let Some(w) = world().await else { return };
    let d = w.k.settings(&w.admin).await.unwrap();
    let declared: Vec<&str> = manifest::tutoring()
        .registry
        .iter()
        .filter(|k| k.scopes.contains(&manifest::Scope::Tenant))
        .map(|k| k.key.as_str())
        .collect();
    let got: Vec<&str> = d.items.iter().map(|i| i.key.as_str()).collect();
    assert_eq!(
        got, declared,
        "every tenant key, registry order, nothing else"
    );
    assert_eq!(d.version, 0, "no tenant value yet");
    let p = item(&d, PACKED);
    assert_eq!(
        (p.ty, &p.value, p.source, &p.default, p.min, p.max),
        (
            "int",
            &json!(120),
            SettingSource::Pack,
            &json!(120),
            Some(1),
            Some(1000)
        )
    );
    let z = item(&d, ZONE);
    assert_eq!(
        (z.ty, &z.value, z.source, z.label.as_str()),
        (
            "time_zone",
            &json!("UTC"),
            SettingSource::Platform,
            "config.tenant.time_zone"
        )
    );
    // A ceiling key: the platform value is the effective maximum.
    let c = item(&d, CEILING);
    assert_eq!(
        (&c.value, c.source, c.min, c.max),
        (
            &json!(PLATFORM_CEILING),
            SettingSource::Platform,
            Some(1),
            Some(PLATFORM_CEILING)
        )
    );
    assert_eq!(
        item(&d, "series.monthly_short_month").options,
        vec!["skip".to_string(), "last_day".to_string()]
    );
    assert!(d.items.iter().all(|i| i.can_edit), "the admin edits");
}

#[tokio::test]
async fn staff_view_admin_roles_edit_and_everyone_else_gets_nothing() {
    let Some(w) = world().await else { return };
    assert_eq!(
        refused(w.k.settings(&w.parent).await, "a family sees nothing"),
        PortError::Forbidden,
        "a family sees nothing"
    );
    // Tutors get no settings view (tenant keys can hold addresses or party ids): the same answer as a family's.
    assert_eq!(
        refused(w.k.settings(&w.tutor).await, "a tutor sees no settings"),
        PortError::Forbidden,
        "a tutor sees no settings"
    );
    for who in [&w.tutor, &w.parent] {
        for dry in [false, true] {
            assert_eq!(
                w.k.change_settings(who, change(0, &[(PACKED, Some(json!(50)))]), dry)
                    .await
                    .unwrap_err(),
                PortError::Forbidden,
                "a tutor edits nothing, nor a family"
            );
        }
    }
    // A non-editor learns nothing from the refusal: a stale version and a bad value answer the same 403.
    assert_eq!(
        w.k.change_settings(
            &w.tutor,
            change(99, &[("no.such_key", Some(json!(1)))]),
            false
        )
        .await
        .unwrap_err(),
        PortError::Forbidden
    );
    assert_eq!((w.stored(w.tenant).await, w.trail(w.tenant).await), (0, 0));
}

#[tokio::test]
async fn every_per_key_refusal_is_answered_at_once_and_nothing_is_written() {
    let Some(w) = world().await else { return };
    let e =
        w.k.change_settings(
            &w.admin,
            change(
                0,
                &[
                    (PACKED, Some(json!(5000))),
                    (CEILING, Some(json!(PLATFORM_CEILING + 1))),
                    ("admin.roles", Some(json!(["tutor"]))),
                    ("no.such_key", Some(json!(1))),
                    ("kernel.list_limit_max", None),
                    (ZONE, Some(json!("Mars/Olympus"))),
                    ("series.monthly_short_month", Some(json!("never"))),
                ],
            ),
            false,
        )
        .await
        .unwrap_err();
    let mut got: Vec<(String, J)> = refusals(e)
        .into_iter()
        .map(|r| (r.code, json!(r.params)))
        .collect();
    got.sort_by(|a, b| a.1["key"].as_str().cmp(&b.1["key"].as_str()));
    assert_eq!(
        got,
        vec![
            (
                "config.not_tenant_scoped".into(),
                json!({ "key": "admin.roles" })
            ),
            (
                "config.out_of_range".into(),
                json!({ "key": CEILING, "min": 1, "max": PLATFORM_CEILING })
            ),
            (
                "config.not_tenant_scoped".into(),
                json!({ "key": "kernel.list_limit_max" })
            ),
            (
                "config.not_tenant_scoped".into(),
                json!({ "key": "no.such_key" })
            ),
            (
                "config.out_of_range".into(),
                json!({ "key": PACKED, "min": 1, "max": 1000 })
            ),
            (
                "config.bad_value".into(),
                json!({ "key": "series.monthly_short_month" })
            ),
            ("config.unknown_time_zone".into(), json!({ "key": ZONE })),
        ]
    );
    assert_eq!((w.stored(w.tenant).await, w.trail(w.tenant).await), (0, 0));
    assert_eq!(w.k.settings(&w.admin).await.unwrap().version, 0);
    // The ceiling itself is allowed.
    let d =
        w.k.change_settings(
            &w.admin,
            change(0, &[(CEILING, Some(json!(PLATFORM_CEILING)))]),
            false,
        )
        .await
        .unwrap();
    assert_eq!(item(&d, CEILING).source, SettingSource::Tenant);
}

#[tokio::test]
async fn a_stale_version_is_a_conflict_and_writes_nothing() {
    let Some(w) = world().await else { return };
    let d =
        w.k.change_settings(&w.admin, change(0, &[(PACKED, Some(json!(50)))]), false)
            .await
            .unwrap();
    assert_eq!(d.version, 1);
    let e = refused(
        w.k.change_settings(&w.admin, change(0, &[(PACKED, Some(json!(60)))]), false)
            .await,
        "a stale version is refused",
    );
    assert_eq!(
        refusals(e),
        vec![
            Reason::new("record.stale")
                .with("entity", "settings")
                .with("expected", 0)
                .with("current", 1)
        ]
    );
    // A dry run answers the same refusal.
    let e =
        w.k.change_settings(&w.admin, change(0, &[(PACKED, Some(json!(60)))]), true)
            .await
            .unwrap_err();
    assert_eq!(refusals(e)[0].code, "record.stale");
    let d = w.k.settings(&w.admin).await.unwrap();
    assert_eq!((d.version, &item(&d, PACKED).value), (1, &json!(50)));
    assert_eq!(w.trail(w.tenant).await, 1);
    // The version moves only on a real change; another writer of tenant values moves it too.
    let d =
        w.k.change_settings(&w.admin, change(1, &[(PACKED, Some(json!(50)))]), false)
            .await
            .unwrap();
    assert_eq!(d.version, 1, "an unchanged value is no change");
    w.k.set_tenant_setting(&w.admin, ZONE, json!("Europe/Paris"))
        .await
        .unwrap();
    assert_eq!(w.k.settings(&w.admin).await.unwrap().version, 2);
}

#[tokio::test]
async fn a_dry_run_answers_the_would_be_document_and_writes_nothing() {
    let Some(w) = world().await else { return };
    let d =
        w.k.change_settings(
            &w.admin,
            change(0, &[(ZONE, Some(json!("Europe/Paris")))]),
            true,
        )
        .await
        .unwrap();
    assert_eq!(
        (d.version, &item(&d, ZONE).value, item(&d, ZONE).source),
        (1, &json!("Europe/Paris"), SettingSource::Tenant)
    );
    assert_eq!((w.stored(w.tenant).await, w.trail(w.tenant).await), (0, 0));
    let d = w.k.settings(&w.admin).await.unwrap();
    assert_eq!((d.version, &item(&d, ZONE).value), (0, &json!("UTC")));
}

#[tokio::test]
async fn null_removes_the_tenant_value_back_to_the_pack_or_platform_value() {
    let Some(w) = world().await else { return };
    let d =
        w.k.change_settings(
            &w.admin,
            change(
                0,
                &[
                    (PACKED, Some(json!(50))),
                    (ZONE, Some(json!("Europe/Paris"))),
                ],
            ),
            false,
        )
        .await
        .unwrap();
    assert_eq!(
        (
            item(&d, PACKED).source,
            item(&d, ZONE).source,
            &item(&d, PACKED).default
        ),
        (SettingSource::Tenant, SettingSource::Tenant, &json!(120))
    );
    let d =
        w.k.change_settings(&w.admin, change(1, &[(PACKED, None), (ZONE, None)]), false)
            .await
            .unwrap();
    assert_eq!(
        (
            &item(&d, PACKED).value,
            item(&d, PACKED).source,
            &item(&d, ZONE).value,
            item(&d, ZONE).source,
            d.version
        ),
        (
            &json!(120),
            SettingSource::Pack,
            &json!("UTC"),
            SettingSource::Platform,
            2
        )
    );
    assert_eq!(w.stored(w.tenant).await, 0);
    // One trail entry per change: two sets, two removals.
    let actions: i64 =
        w.db.scalar(&format!(
            "SELECT count(*) FROM trail WHERE tenant_id = '{}' AND action = 'settings.unset'",
            w.tenant.0
        ))
        .await;
    assert_eq!((w.trail(w.tenant).await, actions), (4, 2));
    // Removing what is not set is no change.
    let d =
        w.k.change_settings(&w.admin, change(2, &[(PACKED, None)]), false)
            .await
            .unwrap();
    assert_eq!(d.version, 2);
}

#[tokio::test]
async fn one_tenants_settings_and_version_are_never_read_or_written_from_another() {
    let Some(w) = world().await else { return };
    let (other, other_admin, _, _) = tenant_with_members(&w.db).await;
    w.k.change_settings(
        &w.admin,
        change(
            0,
            &[
                (ZONE, Some(json!("Europe/Paris"))),
                (PACKED, Some(json!(7))),
            ],
        ),
        false,
    )
    .await
    .unwrap();
    w.k.change_settings(&w.admin, change(1, &[(PACKED, Some(json!(8)))]), false)
        .await
        .unwrap();
    // The other tenant sees its own (untouched) document and version.
    let d = w.k.settings(&other_admin).await.unwrap();
    assert_eq!(d.version, 0);
    assert!(
        d.items.iter().all(|i| i.source != SettingSource::Tenant),
        "no tenant value leaks across"
    );
    // A write there with the first tenant's version is stale there; with its own it changes only itself.
    let e =
        w.k.change_settings(
            &other_admin,
            change(2, &[(ZONE, Some(json!("Asia/Tokyo")))]),
            false,
        )
        .await
        .unwrap_err();
    assert_eq!(
        refusals(e)[0].params.get("current"),
        Some(&json!(0)),
        "the other tenant's own version"
    );
    let d =
        w.k.change_settings(
            &other_admin,
            change(0, &[(ZONE, Some(json!("Asia/Tokyo")))]),
            false,
        )
        .await
        .unwrap();
    assert_eq!(d.version, 1);
    let mine = w.k.settings(&w.admin).await.unwrap();
    assert_eq!(
        (mine.version, &item(&mine, ZONE).value),
        (2, &json!("Europe/Paris"))
    );
    // The first tenant's admin, aimed at the other tenant, is nobody there: refused, nothing read or written.
    let stray = RequestCtx::user(other, w.admin.actor);
    assert_eq!(
        w.k.settings(&stray).await.unwrap_err(),
        PortError::Forbidden
    );
    assert_eq!(
        w.k.change_settings(&stray, change(1, &[(ZONE, None)]), false)
            .await
            .unwrap_err(),
        PortError::Forbidden
    );
    assert_eq!(
        (
            w.stored(w.tenant).await,
            w.stored(other).await,
            w.trail(other).await
        ),
        (2, 1, 1)
    );
    // Each tenant holds exactly one version row, its own.
    assert_eq!(
        (
            w.db.count(w.tenant, "config_versions").await,
            w.db.count(other, "config_versions").await
        ),
        (1, 1)
    );
}

#[tokio::test]
async fn a_change_waits_for_a_concurrent_one_on_the_version_row_and_is_then_stale() {
    let Some(w) = world().await else { return };
    w.k.change_settings(&w.admin, change(0, &[(PACKED, Some(json!(50)))]), false)
        .await
        .unwrap();
    // Another writer holds the tenant's version row (as a concurrent change does between its check and commit).
    let (owner, conn) = tokio_postgres::connect(&w.db.owner_url(), tokio_postgres::NoTls)
        .await
        .unwrap();
    tokio::spawn(conn);
    owner.batch_execute("BEGIN").await.unwrap();
    owner
        .query(
            "SELECT version FROM config_versions WHERE tenant_id = $1 FOR UPDATE",
            &[&w.tenant.0],
        )
        .await
        .unwrap();
    let (k, ctx) = (w.k.clone(), w.admin);
    let pending = tokio::spawn(async move {
        k.change_settings(&ctx, change(1, &[(PACKED, Some(json!(60)))]), false)
            .await
    });
    // The concurrent version lands only once the change is really held on the row (its `FOR UPDATE` read; without
    // that lock, its version bump): after a guessed sleep, a slow start under load read version 2 after the commit
    // and was refused as stale without ever waiting, so the test passed with the lock removed.
    waiting_on_locks(&w.db, 1).await;
    owner
        .execute(
            "UPDATE config_versions SET version = 2 WHERE tenant_id = $1",
            &[&w.tenant.0],
        )
        .await
        .unwrap();
    owner.batch_execute("COMMIT").await.unwrap();
    let e = refused(
        pending.await.unwrap(),
        "the change computed from version 1 must not land over the concurrent one",
    );
    assert_eq!(
        refusals(e),
        vec![
            Reason::new("record.stale")
                .with("entity", "settings")
                .with("expected", 1)
                .with("current", 2)
        ],
        "the change computed from version 1 must not land over the concurrent one"
    );
    let d = w.k.settings(&w.admin).await.unwrap();
    assert_eq!(&item(&d, PACKED).value, &json!(50));
}

/// The settings document's change holds for every org unit: only a tenant-wide admin makes it. A site's
/// coordinator holds the admin role (Cedar `edit`) but manages one site: refused, nothing written.
#[tokio::test]
async fn only_a_tenant_wide_admin_changes_the_settings_document() {
    let Some(w) = world().await else { return };
    let tenant = TenantId(Uuid::new_v4());
    w.db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    w.db.add_org(tenant, &[(net, None), (site, Some(net))])
        .await;
    let (n, c) = (ActorId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
    // Both hold the admin role (`admin.roles`: manager) beside the coordinator role.
    w.db.bootstrap_admin(tenant, n, net, &[net]).await;
    w.db.bootstrap_admin(tenant, c, site, &[site]).await;
    let (net_coord, site_coord) = (RequestCtx::user(tenant, n), RequestCtx::user(tenant, c));
    // The document tells each what they may do: the site coordinator edits nothing, the network coordinator all.
    let site_view =
        w.k.settings(&site_coord)
            .await
            .expect("a site coordinator sees the settings");
    assert!(
        site_view.items.iter().all(|i| !i.can_edit),
        "a site coordinator is not offered an edit"
    );
    let net_view = w.k.settings(&net_coord).await.unwrap();
    assert!(
        net_view.items.iter().all(|i| i.can_edit),
        "the network coordinator is offered every edit"
    );
    for dry in [true, false] {
        let e = refused(
            w.k.change_settings(&site_coord, change(0, &[(PACKED, Some(json!(50)))]), dry)
                .await,
            "a site coordinator changing a tenant key refused",
        );
        assert_eq!(
            refusals(e),
            vec![Reason::new("access.not_admin")],
            "a site coordinator changing a tenant key refused"
        );
    }
    assert_eq!(w.stored(tenant).await, 0);
    let d =
        w.k.change_settings(&net_coord, change(0, &[(PACKED, Some(json!(50)))]), false)
            .await
            .expect("the network coordinator changes it");
    assert_eq!((d.version, &item(&d, PACKED).value), (1, &json!(50)));
}

/// Two first writes of a tenant with no version row yet both take the insert-ignore path (held at the insert by
/// an uncommitted row until both wait there): exactly one lands, the other is stale or contended, never a 500 or
/// a lost update; the version ends at 1 with the winner's value.
#[tokio::test]
async fn two_first_writes_without_a_version_row_land_once() {
    let Some(w) = world().await else { return };
    assert_eq!(
        w.db.count(w.tenant, "config_versions").await,
        0,
        "no version row yet"
    );
    // An uncommitted version row holds both writers at their insert (the unique key waits for this transaction).
    let (owner, conn) = tokio_postgres::connect(&w.db.owner_url(), tokio_postgres::NoTls)
        .await
        .unwrap();
    tokio::spawn(conn);
    owner.batch_execute("BEGIN").await.unwrap();
    owner
        .execute(
            "INSERT INTO config_versions (tenant_id, id, version) VALUES ($1, $2, 0)",
            &[&w.tenant.0, &Uuid::new_v4()],
        )
        .await
        .unwrap();
    let write = |v: i64| {
        let (k, ctx) = (w.k.clone(), w.admin);
        tokio::spawn(async move {
            k.change_settings(&ctx, change(0, &[(PACKED, Some(json!(v)))]), false)
                .await
        })
    };
    let (a, b) = (write(40), write(60));
    waiting_on_locks(&w.db, 2).await;
    assert!(
        !a.is_finished() && !b.is_finished(),
        "both writers wait at the version row's insert"
    );
    owner.batch_execute("ROLLBACK").await.unwrap();
    let results = [(40, a.await.unwrap()), (60, b.await.unwrap())];
    let won: Vec<i64> = results
        .iter()
        .filter(|(_, r)| r.is_ok())
        .map(|(v, _)| *v)
        .collect();
    assert_eq!(won.len(), 1, "exactly one first write lands: {results:?}");
    for (_, r) in &results {
        if let Err(e) = r {
            let codes: Vec<String> = refusals(e.clone()).into_iter().map(|r| r.code).collect();
            assert!(
                codes == ["record.stale"] || codes == ["write.contended"],
                "the other is stale or contended, never another answer: {codes:?}"
            );
        }
    }
    let d = w.k.settings(&w.admin).await.unwrap();
    assert_eq!(
        (d.version, &item(&d, PACKED).value),
        (1, &json!(won[0])),
        "version 1 with the winner's value"
    );
}

/// `set_tenant_setting` locks the version row before the value row, the settings document's order: a writer
/// holding the version row and then taking the value row (what a document change does) never deadlocks with it.
#[tokio::test]
async fn setting_a_tenant_value_locks_the_version_row_first() {
    let Some(w) = world().await else { return };
    w.k.set_tenant_setting(&w.admin, PACKED, json!(50))
        .await
        .unwrap();
    let (owner, conn) = tokio_postgres::connect(&w.db.owner_url(), tokio_postgres::NoTls)
        .await
        .unwrap();
    tokio::spawn(conn);
    owner
        .batch_execute("BEGIN; SET LOCAL lock_timeout = '5s'")
        .await
        .unwrap();
    owner
        .query(
            "SELECT version FROM config_versions WHERE tenant_id = $1 FOR UPDATE",
            &[&w.tenant.0],
        )
        .await
        .unwrap();
    let (k, ctx) = (w.k.clone(), w.admin);
    let pending = tokio::spawn(async move { k.set_tenant_setting(&ctx, PACKED, json!(60)).await });
    waiting_on_locks(&w.db, 1).await;
    // The document change's second lock: the value row. Free, since the setter waits at the version row.
    let value_lock = owner
        .query(
            "SELECT value FROM config_values WHERE tenant_id = $1 AND key = $2 FOR UPDATE",
            &[&w.tenant.0, &PACKED],
        )
        .await;
    assert!(
        value_lock.is_ok(),
        "the value row is free while the setter waits for the version row: {value_lock:?}"
    );
    owner.batch_execute("COMMIT").await.unwrap();
    assert_eq!(
        pending.await.unwrap(),
        Ok(()),
        "the setter lands once the version row is free"
    );
}

/// PERM-0014, 0016 (scr-console-tick): a manager is staff, so the agency's settings page opens for them
/// (policies.cedar `manager-sees-settings`): the same document an admin reads, every key and its value.
#[tokio::test]
async fn a_manager_reads_the_agencys_settings() {
    let Some(w) = world().await else { return };
    let net = Uuid::new_v4();
    w.db.add_org(w.tenant, &[(net, None)]).await;
    let m = ActorId(Uuid::new_v4());
    w.db.bootstrap_member(w.tenant, m, net, "manager", &[])
        .await;
    let manager = RequestCtx::user(w.tenant, m);
    let seen =
        w.k.settings(&manager)
            .await
            .expect("SETTINGS: A MANAGER READS THE AGENCY'S SETTINGS");
    let admin = w.k.settings(&w.admin).await.unwrap();
    let keys = |d: &SettingsDoc| {
        d.items
            .iter()
            .map(|i| (i.key.clone(), i.value.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        keys(&seen),
        keys(&admin),
        "a manager reads the same keys and values as an admin"
    );
    assert!(
        seen.items.iter().any(|i| i.key == PACKED),
        "the pack's keys are among them"
    );
}

/// The tutoring pack's admin role is the manager (owner decision, 30 Dec 2026; ADR 004 amendment): a coordinator of
/// the whole network, who before was the agency's admin, is refused every admin act, and a manager of the network is
/// not. The acts: the settings document (the theme is one of its keys), a tenant value, the config draft's publish,
/// the screens draft and the agency's own policies.
#[tokio::test]
async fn a_coordinator_is_no_admin_a_manager_is() {
    let Some(w) = world().await else { return };
    assert_eq!(
        manifest::tutoring().pack_config["admin.roles"],
        json!(["manager"]),
        "THE PACK'S ADMIN ROLE IS THE MANAGER"
    );
    let tenant = TenantId(Uuid::new_v4());
    w.db.add_tenant(tenant, true).await;
    let net = Uuid::new_v4();
    w.db.add_org(tenant, &[(net, None)]).await;
    let (c, m) = (ActorId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
    w.db.bootstrap_member(tenant, c, net, "coordinator", &[net])
        .await;
    w.db.bootstrap_member(tenant, m, net, "manager", &[net])
        .await;
    let (coord, manager) = (RequestCtx::user(tenant, c), RequestCtx::user(tenant, m));
    let version = w.k.settings(&manager).await.unwrap().version;
    // A policy set the manager's publish refuses for what it says, never for who asks.
    let source = "";
    // An access refusal (`Forbidden` or `access.not_admin`), not a refusal of what was asked.
    let access = |r: &str| r.contains("Forbidden") || r.contains("access.not_admin");
    for who in [&coord, &manager] {
        let is_coord = std::ptr::eq(who, &coord);
        let answers = [
            (
                "SETTINGS",
                format!(
                    "{:?}",
                    w.k.change_settings(
                        who,
                        change(version, &[(ZONE, Some(json!("Europe/Paris")))]),
                        true
                    )
                    .await
                ),
            ),
            (
                "A TENANT VALUE",
                format!(
                    "{:?}",
                    w.k.set_tenant_setting(who, ZONE, json!("Europe/Paris"))
                        .await
                ),
            ),
            (
                "THE CONFIG PUBLISH",
                format!("{:?}", w.k.publish_config_draft(who, "x").await),
            ),
            (
                "THE SCREENS",
                format!(
                    "{:?}",
                    w.k.save_screen_draft(who, manifest::tutoring(), 0, &json!({}))
                        .await
                ),
            ),
            (
                "THE POLICIES",
                format!("{:?}", w.k.publish_policies(who, source).await),
            ),
        ];
        for (act, r) in answers {
            if is_coord {
                assert!(access(&r), "A NETWORK COORDINATOR IS NO ADMIN: {act}: {r}");
            } else {
                assert!(!access(&r), "A NETWORK MANAGER IS THE ADMIN: {act}: {r}");
            }
        }
    }
}

/// RULE-SES-036: the second sign-up reminder goes after the first (`below`). Every tenant writer refuses a change that
/// leaves it at or above the first, by either key, over the values the change leaves; a draft is checked again when
/// it is published, against the values then.
#[tokio::test]
async fn the_second_reminder_never_goes_before_the_first() {
    const FIRST: &str = "reminder.signup_first_minutes";
    const SECOND: &str = "reminder.signup_second_minutes";
    let Some(w) = world().await else { return };
    let order = |e: PortError| {
        refusals(e)
            .into_iter()
            .find(|r| r.code == "config.order")
            .map(|r| json!(r.params))
    };
    // the second alone, up to the first's 1440
    let e = refused(
        w.k.change_settings(&w.admin, change(0, &[(SECOND, Some(json!(1440)))]), false)
            .await,
        "THE SECOND REMINDER IS REFUSED AT OR ABOVE THE FIRST",
    );
    assert_eq!(
        order(e),
        Some(json!({ "key": SECOND, "above": FIRST, "value": 1440, "limit": 1440 })),
        "config.order names both keys and both values"
    );
    // both together, in order: the check reads the values the change leaves
    w.k.change_settings(
        &w.admin,
        change(
            0,
            &[(FIRST, Some(json!(2880))), (SECOND, Some(json!(1440)))],
        ),
        false,
    )
    .await
    .expect("both moved in one change, in order");
    // the other key alone: the first down to the second's value
    let Err(e) = w.k.set_tenant_setting(&w.admin, FIRST, json!(1440)).await else {
        panic!("THE FIRST REMINDER IS REFUSED AT OR BELOW THE SECOND: it went through");
    };
    assert!(
        order(e).is_some(),
        "THE FIRST REMINDER IS REFUSED AT OR BELOW THE SECOND"
    );
    // A draft is checked again at publish: an agency write would make it stale, but the platform's value may move
    // under it. Saved in order against the stored values, the draft is published by a kernel whose platform value of
    // the first is lower, once the agency's own first is taken off.
    w.k.change_settings(
        &w.admin,
        change(
            w.k.config_draft(&w.admin).await.unwrap().version,
            &[(FIRST, None), (SECOND, Some(json!(60)))],
        ),
        false,
    )
    .await
    .expect("back to the platform's first (1440) and a second of 60");
    let version = w.k.config_draft(&w.admin).await.unwrap().version;
    let draft = crate::config_versions::ConfigDraft {
        base_version: version,
        changes: [(SECOND.to_string(), Some(json!(1000)))].into(),
    };
    w.k.save_config_draft(&w.admin, draft)
        .await
        .expect("1000 is below the platform's 1440");
    let lower =
        w.db.kernel(Arc::new(FixedClock(0)))
            .with_manifest(manifest::tutoring())
            .with_platform_setting(FIRST, json!(900))
            .unwrap();
    let Err(e) = lower.publish_config_draft(&w.admin, "reminders").await else {
        panic!("A DRAFT LEFT OUT OF ORDER IS REFUSED AT PUBLISH: it went through");
    };
    assert_eq!(
        order(e),
        Some(json!({ "key": SECOND, "above": FIRST, "value": 1000, "limit": 900 })),
        "A DRAFT LEFT OUT OF ORDER IS REFUSED AT PUBLISH"
    );
}
