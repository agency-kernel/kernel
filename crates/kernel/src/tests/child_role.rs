//! The load-time check of `identity.child_role` (f-guardian-child): the role a guardian's new child gets must rank
//! below every guardian role, since the kernel writes that membership itself, outside the record rules.
use std::sync::Arc;

use super::fixtures::*;
use super::harness::TestDb;
use crate::StaticDirectory;

#[tokio::test]
async fn a_child_role_a_guardian_could_not_hand_out_does_not_load() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let load = |role: &str| {
        let mut m = manifest::tutoring().clone();
        m.pack_config
            .insert("identity.child_role".into(), serde_json::json!(role));
        db.kernel_for(Arc::new(StaticDirectory::default()), NOW, &m)
            .roles_from_tenant_data()
            .err()
            .map(|e| e.to_string())
    };
    assert_eq!(load("learner"), None, "the pack's learner loads");
    assert_eq!(load(""), None, "no child role: guardians add no children");
    for (role, says, what) in [
        (
            "tutr",
            "tutr is no role of access.role_order",
            "a role the order does not list",
        ),
        (
            "parent",
            "parent does not rank below the guardian role parent",
            "the guardian role itself",
        ),
        (
            "coordinator",
            "coordinator does not rank below the guardian role parent",
            "a staff role",
        ),
    ] {
        let got = load(role);
        assert!(
            got.as_deref().is_some_and(|e| e.contains(says)),
            "a child role that is {what} loads: {got:?}"
        );
    }
}

/// Only the pack names the child role: the load check runs while the kernel is built, so a platform value set on a
/// running server would skip it, and the kernel writes that membership past the record rules (review). The platform
/// is refused the key, as it is `support.role`.
#[tokio::test]
async fn the_platform_may_not_name_the_child_role() {
    let Some(db) = crate::testkit::TestDb::new().await else {
        return;
    };
    const ISS: &str = "https://id.example.test";
    let k = db.kernel(Arc::new(crate::FixedClock(0)));
    db.exec(&format!(
        "INSERT INTO platform_operators (id, issuer, subject, email, role)
         VALUES (gen_random_uuid(), '{ISS}', 'op', 'op@example.test', 'platform_admin')"
    ))
    .await;
    let by = k.operator_sign_in(ISS, "op").await.expect("operator");
    let set = crate::platform::values::PlatformValuesChange {
        version: 0,
        values: [(
            "identity.child_role".to_string(),
            Some(serde_json::json!("coordinator")),
        )]
        .into(),
        reason: "x".into(),
    };
    let got = k
        .set_platform_values(&by, &set)
        .await
        .map(|v| format!("allowed: {v:?}"))
        .unwrap_or_else(|e| e.reason().code);
    assert_eq!(
        got, "config.undeclared_key",
        "the platform named the child role"
    );
    db.drop_db().await;
}

/// The role order and the guardian roles keep a platform level: on a pack that names a child role but no order, an
/// operator's later change could rank the child role above its guardian. The role is read through the load check
/// again, so add_child is refused from then on.
#[tokio::test]
async fn a_later_platform_order_is_checked_on_every_read() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    const ISS: &str = "https://id.example.test";
    const ORDER: &str = "access.role_order";
    let mut m = manifest::tutoring().clone();
    m.pack_config.remove(ORDER);
    let k = db.kernel_for(Arc::new(StaticDirectory::default()), NOW, &m);
    db.admin()
        .await
        .batch_execute(&format!(
            "INSERT INTO platform_operators (id, issuer, subject, email, role)
             VALUES (gen_random_uuid(), '{ISS}', 'op', 'op@example.test', 'platform_admin')"
        ))
        .await
        .expect("operator");
    let by = k.operator_sign_in(ISS, "op").await.expect("operator");
    let order = |v: i64, roles: &[&str]| crate::platform::values::PlatformValuesChange {
        version: v,
        values: [(ORDER.to_string(), Some(serde_json::json!(roles)))].into(),
        reason: "x".into(),
    };
    let staff = [
        "tutor",
        "referent",
        "remote_coordinator",
        "coordinator",
        "manager",
    ];
    let good: Vec<&str> = ["learner", "parent"]
        .iter()
        .chain(&staff)
        .copied()
        .collect();
    k.set_platform_values(&by, &order(0, &good))
        .await
        .expect("set");
    assert_eq!(
        k.child_role().expect("read"),
        "learner",
        "the pack's learner, ranked below parent"
    );
    let bad: Vec<&str> = ["parent", "learner"]
        .iter()
        .chain(&staff)
        .copied()
        .collect();
    k.set_platform_values(&by, &order(1, &bad))
        .await
        .expect("set");
    let got = k.child_role().err().map(|e| e.to_string());
    assert!(
        got.as_deref()
            .is_some_and(|e| e.contains("learner does not rank below the guardian role parent")),
        "a child role ranked above its guardian by a later platform order is read: {got:?}"
    );
    db.drop_all(&[]).await;
}
