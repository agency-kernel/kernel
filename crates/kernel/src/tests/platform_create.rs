//! A platform admin adds a tenant: all of it or nothing, and its first administrator is the person whose verified
//! address was invited, nobody else and never the operator. Refusals follow the positive case on the same data (GQ1).
use std::sync::Arc;

use kernel_api::{PortResult, RequestCtx, TenantId};
use serde_json::json;

use crate::platform::Operator;
use crate::platform::audit::AuditPage;
use crate::platform::create::NewTenant;
use crate::testkit::TestDb;
use crate::{FixedClock, Kernel, KernelError, SettingsChange};

const ISS: &str = "https://id.example.test";
const FIRST: &str = "first@example.test";

fn code<T: std::fmt::Debug>(r: PortResult<T>) -> String {
    r.expect_err("refused").reason().code
}

fn refusal<T: std::fmt::Debug>(r: Result<T, KernelError>) -> String {
    code(r.map_err(Into::into))
}

async fn world() -> Option<(TestDb, Kernel)> {
    let db = TestDb::new().await?;
    let k = db.kernel(Arc::new(FixedClock(0)));
    Some((db, k))
}

async fn operator(db: &TestDb, k: &Kernel, role: &str) -> Operator {
    db.exec(&format!(
        "INSERT INTO platform_operators (id, issuer, subject, email, role)
         VALUES (gen_random_uuid(), '{ISS}', '{role}', '{role}@example.test', '{role}')"
    ))
    .await;
    k.operator_sign_in(ISS, role).await.expect("operator")
}

fn new(name: &str) -> NewTenant {
    NewTenant {
        name: name.into(),
        environment: "test".into(),
        admin_email: FIRST.into(),
        settings: [("tenant.time_zone".to_string(), json!("Europe/Paris"))].into(),
        reason: "signed".into(),
    }
}

#[tokio::test]
async fn the_invited_person_alone_becomes_the_first_administrator() {
    let Some((db, k)) = world().await else {
        return;
    };
    let by = operator(&db, &k, "platform_admin").await;
    let made = k.create_tenant(&by, &new(" North ")).await.expect("made");
    assert_eq!(made.tenant.name, "North");
    assert_eq!(made.tenant.environment, "test");
    assert_eq!(made.tenant.placement, "shared");
    assert!(made.expires_at.is_some(), "the invitation is never sent");
    let t = TenantId(made.tenant.id);

    // Nobody is in before the redeem, the operator included, and a wrong or unverified address stays out.
    let redeem = |sub: &'static str, mail: Option<&'static str>| {
        k.accept_invitation(t, made.invitation, ISS, sub, mail)
    };
    for (sub, mail) in [
        ("platform_admin", Some("platform_admin@example.test")),
        ("stranger", Some("stranger@example.test")),
        ("stranger", None),
    ] {
        assert_eq!(
            redeem(sub, mail).await.map_err(|e| refusal::<()>(Err(e))),
            Err("identity.invitation_email_mismatch".into()),
            "THE FIRST ADMINISTRATOR is someone else: {sub}"
        );
        assert!(k.sign_in(t, ISS, sub).await.is_err(), "{sub} is in");
    }
    let a = redeem("first", Some("First@example.test"))
        .await
        .expect("the invited person");
    assert!(
        redeem("second", Some(FIRST)).await.is_err(),
        "the invitation worked twice"
    );
    assert_eq!(k.sign_in(t, ISS, "first").await, Ok(a));

    // A tenant-wide administrator, with the settings the operator gave.
    let ctx = RequestCtx::user(t, a);
    let doc = k.settings(&ctx).await.expect("settings");
    let change = SettingsChange {
        version: doc.version,
        values: [("tenant.time_zone".to_string(), Some(json!("Europe/Rome")))].into(),
        reason: Some("moved".into()),
        ..Default::default()
    };
    k.change_settings(&ctx, change, false).await.expect("admin");
    let log = k.tenant_audit(&ctx, AuditPage::default()).await.unwrap();
    let named = db
        .scalar(
            "SELECT count(*) FROM audit_log WHERE action = 'tenant.create' \
             AND to_value::jsonb -> 'settings' = '[\"tenant.time_zone\"]'",
        )
        .await;
    assert_eq!(named, 1, "THE CREATE'S ROW HOLDS A SETTING'S VALUE");
    let zone = log
        .iter()
        .find(|e| e.reason == "moved")
        .expect("their change");
    assert_eq!(
        zone.from,
        Some(json!("Europe/Paris")),
        "the operator's setting was not kept"
    );
    let row = log
        .iter()
        .find(|e| e.by_operator)
        .expect("the operator's row");
    assert_eq!(
        (row.actor, row.action.as_str(), row.reason.as_str()),
        (by.id(), "tenant.create", "signed")
    );
    assert!(
        !format!("{log:?}").contains(FIRST),
        "THE AUDIT LOG HOLDS THE FIRST ADMINISTRATOR'S EMAIL"
    );
    assert_eq!(db.count(t, "memberships").await, 1, "one administrator");
    assert_eq!(db.count(t, "org_units").await, 1, "one root unit");
    db.drop_db().await;
}

#[tokio::test]
async fn a_refused_tenant_leaves_nothing_behind() {
    let Some((db, k)) = world().await else {
        return;
    };
    let by = operator(&db, &k, "platform_admin").await;
    k.create_tenant(&by, &new("North")).await.expect("made");
    let all = "SELECT (SELECT count(*) FROM tenants) + (SELECT count(*) FROM memberships)
                 + (SELECT count(*) FROM org_units) + (SELECT count(*) FROM invitations)
                 + (SELECT count(*) FROM trail) + (SELECT count(*) FROM audit_log)";
    let before = db.scalar(all).await;
    for role in ["support", "read_only"] {
        let o = operator(&db, &k, role).await;
        assert_eq!(
            k.create_tenant(&o, &new("South"))
                .await
                .map(|_| ())
                .map_err(|e| e.reason().code),
            Err("platform.not_allowed".into()),
            "A TENANT ADDED by a {role} operator"
        );
    }
    type Edit = fn(&mut NewTenant);
    let cases: [(Edit, &str); 10] = [
        (|n| n.reason = " ".into(), "field.missing"),
        (|n| n.name = " ".into(), "field.too_short"),
        (|n| n.name = "x".repeat(121), "field.too_long"),
        (|n| n.environment = "live".into(), "field.not_an_option"),
        // Found by the last step, the invitation: everything before it is undone.
        (|n| n.admin_email = "nobody".into(), "field.bad_format"),
        (|n| n.admin_email = String::new(), "field.bad_format"),
        (
            |n| drop(n.settings.insert("tenant.time_zone".into(), json!("Mars"))),
            "config.unknown_time_zone",
        ),
        (
            |n| drop(n.settings.insert("admin.roles".into(), json!(["tutor"]))),
            "config.not_tenant_scoped",
        ),
        // No version could be restored with a logo nobody uploaded.
        (
            |n| {
                let icon = json!({ "favicon": "0".repeat(64) });
                n.settings.insert("brand.pictures".into(), icon);
            },
            "brand.picture_unknown",
        ),
        (|n| n.name = "NORTH".into(), "platform.tenant_exists"),
    ];
    for (i, (edit, want)) in cases.into_iter().enumerate() {
        let mut n = new("South");
        edit(&mut n);
        let refused = k.create_tenant(&by, &n).await.err();
        assert_eq!(
            refused.map_or_else(String::new, |e| e.reason().code),
            want,
            "NOT REFUSED, case {i}: {want}"
        );
        assert_eq!(
            db.scalar(all).await,
            before,
            "A REFUSED TENANT LEFT rows behind: {want}"
        );
    }
    // The same name twice at once: one tenant.
    let n = new("South");
    let two = tokio::join!(k.create_tenant(&by, &n), k.create_tenant(&by, &n));
    assert_eq!(
        [two.0.is_ok(), two.1.is_ok()]
            .iter()
            .filter(|x| **x)
            .count(),
        1,
        "ONE NAME, not one tenant: {two:?}"
    );
    db.drop_db().await;
}

/// Only the agency's own admin confirms a sensitive field (ADR 041): the platform's form cannot set one, and says so.
#[tokio::test]
async fn an_operator_confirms_no_sensitive_field_for_the_agency() {
    let Some((db, k)) = world().await else {
        return;
    };
    let by = operator(&db, &k, "platform_admin").await;
    let mut n = new("North");
    n.settings
        .insert("crm.sensitive_fields".into(), json!(["birth_date"]));
    let made = k.create_tenant(&by, &n).await.map(|_| ());
    assert_eq!(
        made.map_err(|e| e.reason().code),
        Err("settings.confirm_needed".into()),
        "AN OPERATOR CONFIRMED A SENSITIVE FIELD"
    );
    assert_eq!(db.scalar("SELECT count(*) FROM tenants").await, 0);
    db.drop_db().await;
}

/// A tenant added by an operator sees its own rows only, and nobody of another tenant gets in.
#[tokio::test]
async fn a_new_tenant_is_walled_off_from_the_others() {
    let Some((db, k)) = world().await else {
        return;
    };
    let by = operator(&db, &k, "platform_admin").await;
    let mut in_each = vec![];
    for (name, sub) in [("North", "n"), ("South", "s")] {
        let m = k.create_tenant(&by, &new(name)).await.expect("made");
        let t = TenantId(m.tenant.id);
        let a = k
            .accept_invitation(t, m.invitation, ISS, sub, Some(FIRST))
            .await
            .expect("in");
        in_each.push((RequestCtx::user(t, a), m.invitation));
    }
    let (north, south) = (&in_each[0], &in_each[1]);
    k.settings(&north.0).await.expect("their own");
    assert!(
        k.settings(&RequestCtx::user(south.0.tenant, north.0.actor))
            .await
            .is_err(),
        "an administrator of one new tenant reads another"
    );
    assert_eq!(
        refusal(
            k.accept_invitation(south.0.tenant, north.1, ISS, "x", Some(FIRST))
                .await
        ),
        "identity.not_member"
    );
    assert_eq!(
        refusal(k.sign_in(south.0.tenant, ISS, "n").await),
        "identity.not_member"
    );
    db.drop_db().await;
}
