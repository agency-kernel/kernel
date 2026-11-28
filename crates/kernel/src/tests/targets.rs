//! Config values by target (ADR 011, H10) through the kernel's `Settings` port, on a real database: the most
//! specific pack value wins, the tenant level answers first, unknown target values are refused, and the audience
//! is the principal's roles, never what the caller says.
use std::sync::Arc;

use kernel_api::targets::Targets;
use kernel_api::{ActorId, ConfigKey, PortError, RequestCtx, Settings, TenantId};
use manifest::{Manifest, Sources};
use uuid::Uuid;

use crate::FixedClock;
use crate::testkit::TestDb;

const LATE: ConfigKey = ConfigKey("occurrence.late_alert_minutes");

/// The tutoring pack with `occurrence.late_alert_minutes` targetable by mode and audience, and three targeted
/// pack values (the combined one settles the tie between the other two).
fn manifest() -> Manifest {
    let edits = [
        (
            "packs/core/config-registry.yaml",
            "    label: config.occurrence.late_alert_minutes",
            "    label: config.occurrence.late_alert_minutes\n    targets: [mode, audience]",
        ),
        (
            "packs/tutoring/config.yaml",
            "  test_api.roles: [test_admin]\n",
            "  test_api.roles: [test_admin]\ntargeted:\n  \
             - { key: occurrence.late_alert_minutes, applies_when: { mode: remote }, value: 3 }\n  \
             - { key: occurrence.late_alert_minutes, applies_when: { audience: coordinator }, value: 20 }\n  \
             - { key: occurrence.late_alert_minutes, applies_when: { mode: remote, audience: coordinator }, value: 15 }\n",
        ),
    ];
    let mut files: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    for (path, from, to) in edits {
        let f = files.iter_mut().find(|(p, _)| p == path).unwrap();
        assert!(f.1.contains(from), "{path}");
        f.1 = f.1.replacen(from, to, 1);
    }
    Manifest::from_sources(&Sources {
        files: files
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .expect("pack with targeted values")
}

fn mode(m: &str) -> Targets {
    Targets {
        mode: Some(m.into()),
        ..Default::default()
    }
}

#[tokio::test]
async fn settings_resolve_by_target_with_the_principals_audience() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let net = Uuid::new_v4();
    db.add_org(tenant, &[(net, None)]).await;
    let (coordinator, tutor) = (ActorId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
    db.bootstrap_member(tenant, coordinator, net, "coordinator", &[net])
        .await;
    db.bootstrap_member(tenant, tutor, net, "tutor", &[]).await;
    let k = Arc::new(
        db.kernel(Arc::new(FixedClock(0)))
            .with_manifest(&manifest()),
    );
    let (co, tu) = (
        RequestCtx::user(tenant, coordinator),
        RequestCtx::user(tenant, tutor),
    );
    let get = |ctx: RequestCtx, t: Targets| {
        let k = k.clone();
        async move { k.setting_for(&ctx, LATE, &t).await }
    };

    // The pack's untargeted value (none: the platform default 5) when nothing more specific holds.
    assert_eq!(get(tu, Targets::default()).await.unwrap(), 5);
    assert_eq!(get(tu, mode("in_person")).await.unwrap(), 5);
    // The audience is the principal's roles: a caller naming one is refused, not ignored.
    let mut claim = mode("remote");
    claim.audience.insert("coordinator".into());
    match get(tu, claim).await {
        Err(PortError::Invalid(r)) => assert_eq!(r.code, "config.unknown_target"),
        other => panic!("a caller-supplied audience was accepted: {other:?}"),
    }
    assert_eq!(
        get(co, Targets::default()).await.unwrap(),
        20,
        "the audience comes from the principal's roles"
    );

    // Most specific match: mode alone, audience alone, both.
    assert_eq!(get(tu, mode("remote")).await.unwrap(), 3);
    assert_eq!(get(co, Targets::default()).await.unwrap(), 20);
    assert_eq!(get(co, mode("remote")).await.unwrap(), 15);

    // Unknown values are refused, not ignored.
    for t in [
        mode("hybrid"),
        Targets {
            org_unit: Some(net.to_string()),
            ..Default::default()
        },
    ] {
        match get(tu, t).await {
            Err(PortError::Invalid(r)) => assert_eq!(r.code, "config.unknown_target"),
            other => panic!("unknown target accepted: {other:?}"),
        }
    }

    // The tenant level answers before the pack level, targeted or not.
    k.set_tenant_setting(&co, LATE.0, serde_json::json!(8))
        .await
        .unwrap();
    assert_eq!(get(co, mode("remote")).await.unwrap(), 8);
    assert_eq!(get(tu, mode("remote")).await.unwrap(), 8);
    db.drop_db().await;
}
