//! The org-unit level of declared config (tier 1, ADR 011): a value set at a unit answers for the unit and its
//! descendants, the nearest one first; a sibling's, a child's or another tenant's value never answers; `union`
//! keys add every unit of the branch to the tenant level; only admins write, only for the tenant's own units.
use std::sync::Arc;

use kernel_api::{ActorId, ConfigKey, PortError, RequestCtx, Settings, TenantId};
use serde_json::json;
use uuid::Uuid;

use crate::FixedClock;
use crate::testkit::TestDb;

const RETRO: ConfigKey = ConfigKey("series.retro_edit_days");
const POLICY: ConfigKey = ConfigKey("series.closed_day_policy");
const CLOSED: ConfigKey = ConfigKey("calendar.closed_days");
const MAX_OCC: ConfigKey = ConfigKey("series.max_occurrences");

#[tokio::test]
async fn org_unit_values_follow_the_units_own_branch() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    // Network N with sites A and B; room A1 under A. A second tenant with its own unit X.
    let (tenant, other) = (TenantId(Uuid::new_v4()), TenantId(Uuid::new_v4()));
    db.add_tenant(tenant, true).await;
    db.add_tenant(other, true).await;
    let (n, a, b, a1, x) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    db.add_org(
        tenant,
        &[(n, None), (a, Some(n)), (b, Some(n)), (a1, Some(a))],
    )
    .await;
    db.add_org(other, &[(x, None)]).await;
    let (admin, tutor, admin2) = (
        ActorId(Uuid::new_v4()),
        ActorId(Uuid::new_v4()),
        ActorId(Uuid::new_v4()),
    );
    db.bootstrap_member(tenant, admin, n, "coordinator", &[n])
        .await;
    db.bootstrap_member(tenant, tutor, a, "tutor", &[]).await;
    db.bootstrap_member(other, admin2, x, "coordinator", &[x])
        .await;
    let k = Arc::new(db.kernel(Arc::new(FixedClock(0))));
    let (ad, tu, ad2) = (
        RequestCtx::user(tenant, admin),
        RequestCtx::user(tenant, tutor),
        RequestCtx::user(other, admin2),
    );
    let at = |unit: Uuid, key: ConfigKey| {
        let (k, tu) = (k.clone(), tu);
        async move { k.setting_at(&tu, key, unit).await.unwrap() }
    };

    // Nothing set at any unit: the tenant level and below answer (registry default 7).
    assert_eq!(at(a1, RETRO).await, json!(7));
    k.set_tenant_setting(&ad, RETRO.0, json!(6)).await.unwrap();
    k.set_org_unit_setting(&ad, RETRO.0, n, json!(5))
        .await
        .unwrap();
    k.set_org_unit_setting(&ad, RETRO.0, a, json!(3))
        .await
        .unwrap();
    k.set_org_unit_setting(&ad, RETRO.0, b, json!(1))
        .await
        .unwrap();
    // Nearest unit of the branch wins: A1 inherits A, not N, never its sibling's B.
    assert_eq!(at(a1, RETRO).await, json!(3), "nearest ancestor answers");
    assert_eq!(at(a, RETRO).await, json!(3));
    assert_eq!(at(b, RETRO).await, json!(1), "a sibling's value answered");
    // A child's value never answers for its parent.
    assert_eq!(
        at(n, RETRO).await,
        json!(5),
        "only the unit and its ancestors"
    );
    // The tenant level is untouched by unit values.
    assert_eq!(k.setting(&tu, RETRO).await.unwrap(), json!(6));
    // Another tenant's unit reads as a unit with nothing set (the tenant level answers), and its value never leaks.
    k.set_org_unit_setting(&ad2, RETRO.0, x, json!(2))
        .await
        .unwrap();
    assert_eq!(at(x, RETRO).await, json!(6), "another tenant's unit value");
    // Rewriting a value replaces it.
    k.set_org_unit_setting(&ad, RETRO.0, a, json!(4))
        .await
        .unwrap();
    assert_eq!(at(a1, RETRO).await, json!(4));

    // A unit value outside the key's bounds is refused at write, like a tenant value.
    let e = k.set_org_unit_setting(&ad, RETRO.0, a, json!(400)).await;
    assert!(
        matches!(&e, Err(PortError::Invalid(r)) if r.code == "config.bad_value"),
        "{e:?}"
    );

    // Union keys: a site adds to what it inherits; siblings never mix.
    k.set_tenant_setting(&ad, CLOSED.0, json!(["2026-12-25"]))
        .await
        .unwrap();
    k.set_org_unit_setting(&ad, CLOSED.0, n, json!(["2027-01-01"]))
        .await
        .unwrap();
    k.set_org_unit_setting(&ad, CLOSED.0, a, json!(["2026-11-30", "2027-01-01"]))
        .await
        .unwrap();
    k.set_org_unit_setting(&ad, CLOSED.0, b, json!(["2026-12-01"]))
        .await
        .unwrap();
    assert_eq!(
        at(a1, CLOSED).await,
        json!(["2026-11-30", "2026-12-25", "2027-01-01"])
    );
    assert_eq!(
        at(b, CLOSED).await,
        json!(["2026-12-01", "2026-12-25", "2027-01-01"])
    );
    assert_eq!(at(n, CLOSED).await, json!(["2026-12-25", "2027-01-01"]));

    // Text keys resolve the same way.
    k.set_org_unit_setting(&ad, POLICY.0, a, json!("allow"))
        .await
        .unwrap();
    assert_eq!(at(a1, POLICY).await, json!("allow"));
    assert_eq!(at(b, POLICY).await, json!("skip"));

    // Writes: admins only; the tenant's own units only; keys with the org-unit scope only; typed values only.
    let e = k.set_org_unit_setting(&tu, RETRO.0, a, json!(2)).await;
    assert!(
        matches!(&e, Err(PortError::Refused(r)) if r.code == "access.not_admin"),
        "a non-admin wrote a unit value: {e:?}"
    );
    for unit in [x, Uuid::new_v4()] {
        let e = k.set_org_unit_setting(&ad, RETRO.0, unit, json!(2)).await;
        assert!(
            matches!(&e, Err(PortError::Invalid(r)) if r.code == "config.unknown_org_unit"),
            "a unit outside the tenant's tree was written: {e:?}"
        );
    }
    assert_eq!(at(x, RETRO).await, json!(6));
    let e = k.set_org_unit_setting(&ad, MAX_OCC.0, a, json!(10)).await;
    assert!(
        matches!(&e, Err(PortError::Refused(r)) if r.code == "config.scope_not_allowed"),
        "{e:?}"
    );
    let e = k
        .set_org_unit_setting(&ad, CLOSED.0, a, json!(["31/12/2026"]))
        .await;
    assert!(
        matches!(&e, Err(PortError::Invalid(r)) if r.code == "config.bad_value"),
        "{e:?}"
    );
    // A key without the org-unit scope ignores the unit.
    assert_eq!(
        k.setting_at(&tu, MAX_OCC, a).await.unwrap(),
        k.setting(&tu, MAX_OCC).await.unwrap()
    );
    db.drop_db().await;
}

/// The platform value of a ceiling key caps unit values: a site cannot widen what the platform allows.
#[tokio::test]
async fn org_unit_value_of_a_ceiling_key_is_capped() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (n, a) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(n, None), (a, Some(n))]).await;
    let admin = ActorId(Uuid::new_v4());
    db.bootstrap_member(tenant, admin, n, "coordinator", &[n])
        .await;
    // Platform value 2 (the host lowers the registry's 7).
    let k = db
        .kernel(Arc::new(FixedClock(0)))
        .with_platform_setting(RETRO.0, json!(2))
        .unwrap();
    let ad = RequestCtx::user(tenant, admin);
    k.set_org_unit_setting(&ad, RETRO.0, a, json!(30))
        .await
        .unwrap();
    assert_eq!(
        k.setting_at(&ad, RETRO, a).await.unwrap(),
        json!(2),
        "a unit value above the platform's answered"
    );
    k.set_org_unit_setting(&ad, RETRO.0, a, json!(1))
        .await
        .unwrap();
    assert_eq!(k.setting_at(&ad, RETRO, a).await.unwrap(), json!(1));
    db.drop_db().await;
}
