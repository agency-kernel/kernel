//! k-policy-overlay (ADR 004): what an upgrade does to a stored overlay, how an overlay permit charges its role, and
//! what the dry run reads of a tenant's stored policies. The decisions themselves: crates/server/tests/settings_access.rs.
use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::json;
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::access::{AccessEngine, unit_unlimited_roles};
use crate::catalog::Catalog;
use crate::pack_upgrade::{FORMAT, Kind, TenantChanges, dry_run};
use crate::policy_overlay::{Grant, compile};
use crate::{Kernel, StaticDirectory};

fn grant(effect: &str, role: &str, action: &str, entity: &str, reach: &str) -> Grant {
    serde_json::from_value(
        json!({"effect": effect, "role": role, "action": action, "entity": entity, "reach": reach}),
    )
    .unwrap()
}

fn codes_of(f: &[crate::pack_upgrade::Finding]) -> Vec<&'static str> {
    f.iter().map(|x| x.kind.as_str()).collect()
}

fn with_grants(g: Vec<Grant>) -> TenantChanges {
    TenantChanges {
        format: FORMAT.into(),
        access_grants: Some(g),
        ..Default::default()
    }
}

/// ADR 004 (a): a candidate on which a stored grant no longer holds (here its role is gone from the pack's policies)
/// is reported before it goes live, naming the grant; the same pack and a grant that already failed report nothing.
/// The report is per tenant (the gate over every tenant comes with its route). When that tenant's admin does not
/// answer, the operator's way on is to keep the current pack (the upgrade waits) while the pack's authors change the
/// candidate so the grant still holds; no operator edits a tenant's overlay.
#[test]
fn an_upgrade_that_breaks_a_stored_grant_is_reported_naming_it() {
    let current = manifest::tutoring();
    let mut candidate = current.clone();
    candidate.policies = candidate
        .policies
        .replace("Role::\"referent\"", "Role::\"mentor\"");
    let ok = grant("permit", "tutor", "view", "Series", "all");
    let broken = grant("permit", "referent", "view", "Series", "all");
    let t = with_grants(vec![ok.clone(), broken.clone()]);
    assert!(
        dry_run(current, current, &t).unwrap().is_empty(),
        "the same pack"
    );
    let f = dry_run(current, &candidate, &t).unwrap();
    assert_eq!(
        codes_of(&f),
        vec![Kind::AccessRefused.as_str()],
        "THE BROKEN GRANT WAS NOT REPORTED: {f:?}"
    );
    let p = &f[0].reason.params;
    assert_eq!(f[0].reason.code, "upgrade.access_refused");
    assert_eq!(
        (&p["grant"], &p["role"], &p["cause"]),
        (
            &json!("1"),
            &json!("referent"),
            &json!("access.overlay_unknown_name")
        ),
        "THE WRONG GRANT WAS NAMED: {p:?}"
    );
    // A pack that sets no role order: the platform's applies, and without one no grant names a role.
    let mut bare = candidate.clone();
    bare.policies = current.policies.clone();
    let order = bare
        .pack_config
        .remove("access.role_order")
        .expect("the pack sets it");
    let mut t = with_grants(vec![ok]);
    assert_eq!(
        codes_of(&dry_run(current, &bare, &t).unwrap()),
        vec!["access_refused"]
    );
    t.platform_role_order = Some(crate::policy_overlay::roles_of(Some(&order)));
    assert!(
        dry_run(current, &bare, &t).unwrap().is_empty(),
        "THE PLATFORM'S ROLE ORDER WAS NOT READ"
    );
    let before = with_grants(vec![grant("permit", "nobody", "view", "Series", "all")]);
    assert!(
        dry_run(current, &candidate, &before).unwrap().is_empty(),
        "A GRANT THAT ALREADY FAILED WAS REPORTED"
    );
}

/// An overlay permit not limited to a unit charges its role as a pack permit would; the same permit on the role's
/// own units does not.
#[test]
fn an_overlay_permit_on_the_whole_agency_charges_its_role() {
    let m = manifest::tutoring();
    let pack = AccessEngine::from_manifest(m).unwrap();
    let cat = Catalog::from_manifest(m);
    let located: BTreeSet<&str> = cat
        .tables()
        .filter_map(|t| t.access.as_ref())
        .filter(|a| !a.closures.is_empty())
        .map(|a| a.entity_type)
        .collect();
    assert!(located.contains("Series"));
    let people = crate::policy_overlay::roles_of(m.pack_config.get("access.role_order"));
    // As the kernel judges it (`Kernel::unit_unlimited_roles`): the unit attributes of each type, k-programme-window-site.
    let units = cat.unit_attrs_by_type();
    let charged =
        |e: &AccessEngine| unit_unlimited_roles(&e.policies, &located, &units, &people).unwrap();
    let base = charged(&pack);
    let role = people
        .iter()
        .find(|r| !base.contains(*r))
        .expect("a role limited to its units");
    let with = |reach: &str| {
        let g = [grant("permit", role, "view", "Series", reach)];
        pack.with_overlay(&compile(&g, &pack, &cat, &people).unwrap())
            .unwrap()
    };
    assert!(
        charged(&with("all")).contains(role),
        "AN AGENCY-WIDE OVERLAY PERMIT WAS NOT CHARGED"
    );
    assert!(
        !charged(&with("unit")).contains(role),
        "a unit permit is not charged"
    );
}

/// Every action the kernel asks about is either one an overlay may grant or one it binds itself (refused in an
/// overlay): a new kernel-bound action left out of `KERNEL_ACTIONS` would pass as a grant.
#[test]
fn every_action_the_kernel_binds_is_refused_in_an_overlay() {
    let grantable = ["view", "edit", "create", "view_summary"];
    for a in crate::access::ACTIONS {
        let bound = crate::policy_overlay::KERNEL_ACTIONS.contains(&a);
        assert!(
            bound != grantable.contains(&a),
            "ACTION {a} IS NEITHER GRANTABLE NOR KERNEL-BOUND (or both)"
        );
    }
}

/// A unit grant, permit or forbid, validates on every type that sits in an org unit: an optional unit attribute is
/// guarded with `has` as the pack writes it, and one that is never NULL is taken first (an org unit's own `unit`, not
/// its optional `parent`).
#[test]
fn a_unit_grant_validates_on_every_located_type() {
    let m = manifest::tutoring();
    let pack = AccessEngine::from_manifest(m).unwrap();
    let cat = Catalog::from_manifest(m);
    let located: BTreeSet<&str> = cat
        .tables()
        .filter_map(|t| t.access.as_ref())
        .filter(|a| !a.closures.is_empty())
        .map(|a| a.entity_type)
        .collect();
    assert!(located.len() > 10, "{located:?}");
    let people = crate::policy_overlay::roles_of(m.pack_config.get("access.role_order"));
    let role = people.first().expect("a role");
    for e in &located {
        for effect in ["permit", "forbid"] {
            let g = [grant(effect, role, "view", e, "unit")];
            let src = compile(&g, &pack, &cat, &people).unwrap();
            // A restriction stays a restriction, and every grant keeps its agency.
            let said = format!("\n{effect} (principal in Role::\"{role}\"");
            assert!(
                src.contains(&said),
                "A GRANT CHANGED ITS EFFECT on {e} ({effect}): {src}"
            );
            assert!(
                src.contains("when { resource.tenant == principal.tenant"),
                "A GRANT WITHOUT ITS AGENCY: {src}"
            );
            let checked = pack.with_overlay(&src);
            assert!(
                checked.is_ok(),
                "A UNIT GRANT FAILS VALIDATION on {e} ({effect}): {:?}\n{src}",
                checked.err()
            );
        }
    }
    if located.contains("OrgUnitRecord") {
        let g = [grant("permit", role, "view", "OrgUnitRecord", "unit")];
        let src = compile(&g, &pack, &cat, &people).unwrap();
        assert!(
            src.contains("resource.unit in"),
            "AN ORG UNIT IS LIMITED BY ITS PARENT: {src}"
        );
    }
}

/// ADR 004 (b): an `add` row without its grants is an error, never an empty overlay (the pack's set alone would drop
/// what the overlay forbids); a `replace` row is no overlay.
#[test]
fn an_add_row_without_grants_is_refused() {
    use kernel_api::Value;
    let row = |kind: &str, grants: Option<Value>| {
        let mut r = kernel_api::Record::new();
        r.insert("kind".into(), Value::Text(kind.into()));
        r.insert("grants".into(), grants.unwrap_or(Value::Null));
        r
    };
    assert!(
        crate::policy_overlay::stored(&row("add", None)).is_err(),
        "AN ADD ROW WITHOUT GRANTS READ AS NO GRANTS"
    );
    let one = json!([{"effect": "permit", "role": "tutor", "action": "view", "entity": "Series", "reach": "all"}]);
    let got = crate::policy_overlay::stored(&row("add", Some(Value::Json(one)))).unwrap();
    assert_eq!(got.map(|g| g.len()), Some(1));
    assert!(
        crate::policy_overlay::stored(&row("replace", None))
            .unwrap()
            .is_none()
    );
}

/// The dry run reads the tenant's live overlay, and nothing from a whole published set.
#[tokio::test]
async fn the_dry_run_reads_the_live_overlay_only() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let t = seed_tenant(&admin, "public").await;
    add_tenant(&admin, t.id.0, "shared", None, None).await;
    let boss = Uuid::new_v4();
    let scope = json!([t.org.net.to_string()]);
    admin
        .execute(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) VALUES ($1, $2, $3, $4, 'coordinator', $5)",
            &[&t.id.0, &Uuid::new_v4(), &boss, &t.org.net, &scope],
        )
        .await
        .unwrap();
    let k: Kernel = db
        .kernel(Arc::new(StaticDirectory::default()), NOW, 4, &[])
        .roles_from_tenant_data()
        .unwrap();
    let c = ctx(t.id, boss);
    let site = (Uuid::new_v4(), t.org.sites[0][0]);
    admin
        .execute(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) VALUES ($1, $2, $3, $4, 'coordinator', $5)",
            &[&t.id.0, &Uuid::new_v4(), &site.0, &site.1, &json!([site.1.to_string()])],
        )
        .await
        .unwrap();
    let r = k.publish_overlay(&ctx(t.id, site.0), &[]).await;
    assert_eq!(
        r.map_err(|e| e.reason().code),
        Err("access.not_admin".to_string()),
        "A SITE COORDINATOR PUBLISHED THE TENANT'S OVERLAY"
    );
    let read = async || {
        let tx = k.begin(t.id, false).await.unwrap();
        let g = k.stored_changes(&tx, t.id).await.unwrap().access_grants;
        let _ = tx.rollback().await;
        g
    };
    assert_eq!(read().await, None);
    let g = vec![grant("permit", "tutor", "view", "Series", "all")];
    k.publish_overlay(&c, &g)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        read().await,
        Some(g),
        "THE DRY RUN MISSED THE TENANT'S OVERLAY"
    );
    // A binary that predates `kind` reads `source` as the whole set: empty, it refuses everything.
    let row = admin
        .query_one(
            "SELECT source FROM access_policies WHERE tenant_id = $1 AND kind = 'add'",
            &[&t.id.0],
        )
        .await
        .unwrap();
    assert_eq!(
        row.get::<_, String>(0),
        "",
        "AN OVERLAY ROW HOLDS POLICIES AN OLD BINARY WOULD APPLY"
    );
    k.publish_policies(&c, manifest::tutoring().policies.as_str())
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(read().await, None, "a whole set is no overlay");
}
