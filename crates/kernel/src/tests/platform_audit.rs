//! The audit log: a change and its row are one, each reader gets only its own scope, and no path rewrites a row.
use std::sync::Arc;

use kernel_api::{ActorId, PortResult, RequestCtx, TenantId};
use serde_json::{Value as J, json};
use uuid::Uuid;

use crate::config_versions::ConfigDraft;
use crate::platform::audit::{AuditCursor, AuditEntry, AuditPage, AuditScope};
use crate::platform::tx::PlatformTx;
use crate::testkit::TestDb;
use crate::{FixedClock, Kernel, SettingsChange};

const ISS: &str = "https://id.example.test";
const ZONE: &str = "tenant.time_zone";
/// A key an org unit may set.
const UNIT_KEY: &str = "series.retro_edit_days";

struct Tenant {
    id: TenantId,
    net: Uuid,
    admin: RequestCtx,
    tutor: RequestCtx,
    /// An admin of one site only.
    site_admin: RequestCtx,
}

async fn tenant(db: &TestDb) -> Tenant {
    let id = TenantId(Uuid::new_v4());
    db.add_tenant(id, true).await;
    let (net, site, a, t, sa) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        ActorId(Uuid::new_v4()),
        ActorId(Uuid::new_v4()),
        ActorId(Uuid::new_v4()),
    );
    db.add_org(id, &[(net, None), (site, Some(net))]).await;
    db.bootstrap_member(id, a, net, "coordinator", &[net]).await;
    db.bootstrap_member(id, t, net, "tutor", &[]).await;
    db.bootstrap_member(id, sa, site, "coordinator", &[site])
        .await;
    Tenant {
        id,
        net,
        admin: RequestCtx::user(id, a),
        tutor: RequestCtx::user(id, t),
        site_admin: RequestCtx::user(id, sa),
    }
}

fn kernel(db: &TestDb) -> Kernel {
    db.kernel(Arc::new(FixedClock(0)))
}

fn zone(version: i64, v: Option<&str>, reason: Option<&str>) -> SettingsChange {
    SettingsChange {
        version,
        values: [(ZONE.to_string(), v.map(|v| json!(v)))].into(),
        reason: reason.map(String::from),
        confirmed: Default::default(),
    }
}

/// A row of the platform's own, and one an operator wrote about `t`.
async fn operator_rows(db: &TestDb, t: TenantId) {
    db.exec(&format!(
        "INSERT INTO audit_log (id, tenant_id, by_operator, actor_id, actor_email, action, object, reason, reason_generated) VALUES
           ('{}', NULL, true, '{}', 'op@example.test', 'probe.platform', 'x', 'why', false),
           ('{}', '{}', true, '{}', 'op@example.test', 'probe.tenant', 'x', 'why', false)",
        Uuid::now_v7(),
        Uuid::new_v4(),
        Uuid::now_v7(),
        t.0,
        Uuid::new_v4()
    ))
    .await;
}

async fn rows(db: &TestDb) -> i64 {
    db.scalar("SELECT count(*) FROM audit_log").await
}

fn code<T: std::fmt::Debug>(r: PortResult<T>) -> String {
    r.expect_err("refused").reason().code
}

/// Object, values before and after, reason and whether the server wrote it.
fn told(l: &[AuditEntry]) -> Vec<J> {
    l.iter()
        .map(|e| json!([e.object, e.from, e.to, e.reason, e.reason_generated]))
        .collect()
}

/// Publishing a draft and restoring a version change values too: each value has its row, with the publisher's words.
#[tokio::test]
async fn a_published_and_a_restored_version_leave_their_rows() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let t = tenant(&db).await;
    let k = kernel(&db);
    let mut versions = vec![0];
    for (zone, why) in [("Europe/Paris", "moved"), ("UTC", "moved back")] {
        let draft = ConfigDraft {
            base_version: *versions.last().unwrap(),
            changes: [(ZONE.to_string(), Some(json!(zone)))].into(),
        };
        k.save_config_draft(&t.admin, draft).await.expect("draft");
        assert_eq!(
            rows(&db).await,
            versions.len() as i64 - 1,
            "a draft changes nothing"
        );
        versions.push(
            k.publish_config_draft(&t.admin, why)
                .await
                .expect("published"),
        );
    }
    k.restore_config_version(&t.admin, versions[1], "a mistake")
        .await
        .expect("restored");
    let log = k
        .tenant_audit(&t.admin, AuditPage::default())
        .await
        .expect("the admin's log");
    assert_eq!(
        told(&log),
        [
            json!([ZONE, "UTC", "Europe/Paris", "a mistake", false]),
            json!([ZONE, "Europe/Paris", "UTC", "moved back", false]),
            json!([ZONE, null, "Europe/Paris", "moved", false]),
        ],
        "A PUBLISHED VERSION'S ROWS miss its reason"
    );
    db.drop_db().await;
}

#[tokio::test]
async fn a_settings_change_and_its_audit_row_are_one() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let t = tenant(&db).await;
    let k = kernel(&db);
    k.change_settings(&t.admin, zone(0, Some("Europe/Paris"), Some("moved")), true)
        .await
        .expect("a preview");
    assert_eq!(rows(&db).await, 0, "a preview changes nothing");
    k.change_settings(
        &t.admin,
        zone(0, Some("Europe/Paris"), Some("moved")),
        false,
    )
    .await
    .expect("change");
    k.change_settings(&t.admin, zone(1, None, None), false)
        .await
        .expect("removed");
    k.set_org_unit_setting(&t.admin, UNIT_KEY, t.net, json!(3))
        .await
        .expect("unit value");
    // Refused changes leave no row: no reason text, a stale version, a caller who may not.
    for (ctx, c, want) in [
        (&t.admin, zone(2, Some("UTC"), Some("  ")), "field.missing"),
        (&t.admin, zone(0, Some("UTC"), Some("x")), "record.stale"),
    ] {
        assert_eq!(
            code(k.change_settings(ctx, c, false).await),
            want,
            "BLANK REASON OR STALE CHANGE accepted"
        );
    }
    let log = k
        .tenant_audit(&t.admin, AuditPage::default())
        .await
        .expect("the admin's log");
    let unit = format!("{UNIT_KEY} {}", t.net);
    assert!(
        log.iter()
            .all(|e| e.reason_generated == e.reason.starts_with("Changed: ")),
        "GENERATED REASON not marked as the server's"
    );
    let named = |k: &str| format!("Changed: {k}");
    assert_eq!(
        told(&log),
        [
            json!([unit, null, 3, named(UNIT_KEY), true]),
            json!([ZONE, "Europe/Paris", null, named(ZONE), true]),
            json!([ZONE, null, "Europe/Paris", "moved", false]),
        ],
        "AUDIT ROWS of the changes made"
    );
    assert!(log.iter().all(|e| e.actor == t.admin.actor.0
        && !e.by_operator
        && e.actor_email.is_none()
        && e.tenant == Some(t.id.0)));
    db.drop_db().await;
}

/// Settings refuse a secret key (ADR 034), but one declared secret after its value was stored in the clear can still
/// be removed: that row must not repeat the value.
#[tokio::test]
async fn a_secret_keys_change_holds_no_value() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let t = tenant(&db).await;
    kernel(&db)
        .change_settings(&t.admin, zone(0, Some("Europe/Paris"), Some("set")), false)
        .await
        .expect("a plain key");
    db.exec("DELETE FROM trail").await;
    let mut m = manifest::tutoring().clone();
    m.registry
        .iter_mut()
        .find(|d| d.key == ZONE)
        .expect("the key")
        .secret = true;
    let k = db.kernel_on(Arc::new(FixedClock(0)), &m);
    let refused = k
        .change_settings(&t.admin, zone(1, Some("Asia/Tokyo"), Some("no")), false)
        .await;
    assert_eq!(code(refused), "settings.secret_key");
    assert_eq!(rows(&db).await, 1, "a refused change has no row");
    let draft = ConfigDraft {
        base_version: 1,
        changes: [(ZONE.to_string(), None)].into(),
    };
    k.save_config_draft(&t.admin, draft).await.expect("draft");
    k.publish_config_draft(&t.admin, "now secret")
        .await
        .expect("removed");
    for (table, text) in [
        (
            "audit_log WHERE reason <> 'set' AND",
            "concat(from_value::text, to_value::text, object, reason)",
        ),
        ("trail WHERE", "inputs::text"),
    ] {
        let leaked = db
            .scalar(&format!(
                "SELECT count(*) FROM {table} {text} ~ 'Paris|Tokyo'"
            ))
            .await;
        assert_eq!(leaked, 0, "SECRET VALUE WRITTEN to {table}");
    }
    let log = k
        .tenant_audit(&t.admin, AuditPage::default())
        .await
        .expect("log");
    assert_eq!(
        told(&log)[0],
        json!([ZONE, {"secret": true}, null, "now secret", false])
    );
    db.drop_db().await;
}

#[tokio::test]
async fn a_tenants_log_is_its_own_and_for_its_admins() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (a, b) = (tenant(&db).await, tenant(&db).await);
    let k = kernel(&db);
    for t in [&a, &b] {
        k.change_settings(
            &t.admin,
            zone(0, Some("Europe/Paris"), Some("moved")),
            false,
        )
        .await
        .expect("change");
    }
    operator_rows(&db, a.id).await;
    let log = k
        .tenant_audit(&a.admin, AuditPage::default())
        .await
        .expect("log");
    let actions: Vec<&str> = log.iter().map(|e| e.action.as_str()).collect();
    assert_eq!(actions, ["probe.tenant", "settings.set"], "A's log");
    assert_eq!(
        code(k.tenant_audit(&a.tutor, AuditPage::default()).await),
        "access.forbidden",
        "AUDIT LOG OPEN to a member who may not see the settings"
    );
    assert_eq!(
        k.tenant_audit(&a.site_admin, AuditPage::default())
            .await
            .map(|l| l.len())
            .map_err(|e| e.reason().code),
        Err("access.not_admin".into()),
        "AUDIT LOG OPEN to an admin of one site"
    );
    // The database holds both scopes by itself: these statements name no tenant.
    let tx = k.begin(a.id, false).await.expect("tenant transaction");
    let seen = |others: &'static str| {
        let raw = tx.raw();
        async move {
            raw.query_one(
                &format!("SELECT count(*) FROM public.audit_log WHERE {others}"),
                &[],
            )
            .await
            .expect("count")
            .get::<_, i64>(0)
        }
    };
    assert_eq!(seen("tenant_id IS NOT NULL").await, 2);
    assert_eq!(
        seen("tenant_id IS NULL").await,
        0,
        "THE PLATFORM'S AUDIT ROWS answered in a tenant transaction"
    );
    tx.commit().await.expect("commit");
    let tx = PlatformTx::read(k.router.shared()).await.expect("platform");
    for (sql, want, what) in [
        (
            "SELECT count(*) FROM public.audit_log WHERE tenant_id IS NULL",
            1,
            "the platform's own rows",
        ),
        (
            "SELECT count(*) FROM public.audit_log WHERE tenant_id IS NOT NULL",
            0,
            "TENANT AUDIT ROWS answered in a platform transaction",
        ),
    ] {
        let n: i64 = tx.query(sql, &[]).await.expect("count")[0].get(0);
        assert_eq!(n, want, "{what}");
    }
    tx.commit().await.expect("commit");
    db.drop_db().await;
}

#[tokio::test]
async fn an_operator_reads_the_scope_they_name() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (a, b, own) = (
        tenant(&db).await,
        tenant(&db).await,
        TenantId(Uuid::new_v4()),
    );
    let k = kernel(&db);
    for t in [&a, &b] {
        k.change_settings(
            &t.admin,
            zone(0, Some("Europe/Paris"), Some("moved")),
            false,
        )
        .await
        .expect("change");
    }
    operator_rows(&db, a.id).await;
    // A tenant in its own schema: its rows are in public all the same.
    db.exec(&format!(
        "SELECT kernel_create_tenant_schema('t_own');
         INSERT INTO tenants (id, name, placement, schema_name) VALUES ('{0}', 'own', 'own_schema', 't_own');
         INSERT INTO platform_operators (id, issuer, subject, email, role)
           VALUES (gen_random_uuid(), '{ISS}', 'op-1', 'op-1@example.test', 'read_only')",
        own.0
    ))
    .await;
    operator_rows(&db, own).await;
    let by = k.operator_sign_in(ISS, "op-1").await.expect("operator");
    let all = AuditPage::default();
    let n = |s| {
        let (k, by) = (&k, &by);
        async move { k.platform_audit(by, s, all).await.expect("log").len() }
    };
    assert_eq!(n(AuditScope::Tenant(a.id)).await, 2);
    assert_eq!(n(AuditScope::Tenant(b.id)).await, 1);
    assert_eq!(n(AuditScope::Tenant(own)).await, 1);
    assert_eq!(n(AuditScope::Platform).await, 2);
    let every = k
        .platform_audit(&by, AuditScope::All, all)
        .await
        .expect("log");
    assert_eq!(every.len(), 6);
    assert!(
        every
            .windows(2)
            .all(|w| (w[0].at, w[0].id) > (w[1].at, w[1].id)),
        "newest first"
    );
    // Page by page: every row once.
    let (mut paged, mut before) = (vec![], None);
    loop {
        let p = AuditPage {
            before,
            limit: Some(2),
        };
        let l = k
            .platform_audit(&by, AuditScope::All, p)
            .await
            .expect("page");
        let Some(e) = l.last() else { break };
        assert!(l.len() <= 2);
        before = Some(AuditCursor { at: e.at, id: e.id });
        paged.extend(l);
    }
    assert_eq!(paged, every);
    let nobody = TenantId(Uuid::new_v4());
    assert_eq!(
        code(k.platform_audit(&by, AuditScope::Tenant(nobody), all).await),
        "platform.unknown_tenant"
    );
    let forged = by.with_role("owner");
    assert_eq!(
        k.platform_audit(&forged, AuditScope::All, all)
            .await
            .map(|l| l.len())
            .map_err(|e| e.reason().code),
        Err("platform.not_allowed".into()),
        "the audit log answered a role without the view action"
    );
    db.drop_db().await;
}

/// Append-only, for everyone the app is: no update or delete privilege, forced RLS, and an operator's row says who
/// and why.
#[tokio::test]
async fn no_path_rewrites_the_audit_log() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let t = tenant(&db).await;
    let k = kernel(&db);
    k.change_settings(
        &t.admin,
        zone(0, Some("Europe/Paris"), Some("moved")),
        false,
    )
    .await
    .expect("change");
    for sql in [
        "UPDATE public.audit_log SET reason = 'other'",
        "DELETE FROM public.audit_log",
        "TRUNCATE public.audit_log",
    ] {
        let tx = k.begin(t.id, true).await.expect("tenant transaction");
        let e = tx.raw().batch_execute(sql).await.err();
        assert_eq!(
            e.and_then(|e| e.code().map(|c| c.code().to_string())),
            Some("42501".into()),
            "AUDIT LOG REWRITTEN by {sql}"
        );
        let _ = tx.rollback().await;
    }
    assert_eq!(
        db.scalar("SELECT count(*) FROM pg_class WHERE relname = 'audit_log' AND relrowsecurity AND relforcerowsecurity")
            .await,
        1,
        "row security is forced on the audit log"
    );
    let (c, conn) = tokio_postgres::connect(&db.owner_url(), tokio_postgres::NoTls)
        .await
        .expect("owner");
    tokio::spawn(conn);
    // An operator's row: who and a typed reason, or it is not written.
    for (email, reason, generated, want) in [
        ("NULL", "'why'", false, "23514"),
        ("'o@example.test'", "'why'", true, "23514"),
        ("'o@example.test'", "' '", false, "23514"),
        ("'o@example.test'", "NULL", false, "23502"),
    ] {
        let e = c
            .batch_execute(&format!(
                "INSERT INTO audit_log (id, by_operator, actor_id, actor_email, action, object, reason, reason_generated)
                 VALUES (gen_random_uuid(), true, gen_random_uuid(), {email}, 'a', 'o', {reason}, {generated})"
            ))
            .await
            .expect_err("refused");
        assert_eq!(
            e.code().map(|c| c.code()),
            Some(want),
            "operator row {email} {reason} {generated}"
        );
    }
    db.drop_db().await;
}
