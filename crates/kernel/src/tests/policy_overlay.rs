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
use crate::pack_upgrade::{FORMAT, Kind, TenantChanges, dry_run, pack_access};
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
    let ok = grant("permit", "tutor", "view", "SchoolClass", "all");
    let broken = grant("permit", "referent", "view", "SchoolClass", "unit");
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
    // A pack that offers less than an agency already gave: the upgrade waits, naming the grant.
    let mut less = current.clone();
    less.offers.retain(|o| o.records != "SchoolClass");
    let f = dry_run(
        current,
        &less,
        &with_grants(vec![grant("permit", "tutor", "view", "SchoolClass", "all")]),
    )
    .unwrap();
    let cause = f.first().map(|x| x.reason.params["cause"].clone());
    assert_eq!(
        cause,
        Some(json!("access.overlay_not_offered")),
        "A NARROWER OFFER WENT LIVE: {f:?}"
    );
    let before = with_grants(vec![grant("permit", "nobody", "view", "Series", "all")]);
    assert!(
        dry_run(current, &candidate, &before).unwrap().is_empty(),
        "A GRANT THAT ALREADY FAILED WAS REPORTED"
    );
}

/// rev8 #731: an overlay's check covers only its own tables and actions, and the loader validates a candidate without
/// translating it, so the candidate's own set is checked once per upgrade, on what it changes, every role. A policy
/// of its own whose residual cannot be translated (it would refuse that table's readers once live) is reported
/// whatever grants a tenant holds; the same pack, and a failure the live pack already has, report nothing.
#[test]
fn a_candidate_whose_own_policy_does_not_translate_is_reported() {
    let current = manifest::tutoring();
    let bad = |w: &str| {
        let mut m = current.clone();
        m.policies.push_str(&format!(
            "\npermit (principal in Role::\"parent\", action == Action::\"view\", resource is Occurrence)\n\
             when {{ resource.tenant == principal.tenant && resource.mode like \"{w}*\" }};\n"
        ));
        m
    };
    let on = |m: &manifest::Manifest, head: &str, w: &str| {
        let mut m = m.clone();
        m.policies.push_str(&format!(
            "\npermit (principal in Role::\"parent\", {head})\n\
             when {{ resource.tenant == principal.tenant && resource.mode like \"{w}*\" }};\n"
        ));
        m
    };
    let candidate = bad("a");
    assert_eq!(pack_access(current, current), None, "the same pack");
    let f = pack_access(current, &candidate).expect("THE CANDIDATE'S OWN POLICY WAS NOT CHECKED");
    assert_eq!(
        (f.kind, f.reason.code.as_str(), &f.reason.params["cause"]),
        (
            Kind::AccessRefused,
            "upgrade.pack_access_refused",
            &json!("access.policy_untranslatable")
        )
    );
    assert_eq!(
        pack_access(&candidate, &bad("b")),
        None,
        "A FAILURE THE LIVE PACK ALREADY HAS WAS REPORTED"
    );
    // A live failure on another table hides nothing: the live pack fails on Occurrence, the candidate repairs that
    // and adds an unreadable permit on Series (rev7 #781).
    let series = on(
        current,
        "action == Action::\"view\", resource is Series",
        "a",
    );
    assert!(
        pack_access(&candidate, &series).is_some(),
        "A LIVE FAILURE ON ANOTHER TABLE HID A NEW ONE"
    );
    // A list of actions, the pack's common shape, is checked on its table.
    let listed = on(
        current,
        "action in [Action::\"view\", Action::\"edit\"], resource is Occurrence",
        "a",
    );
    assert!(
        pack_access(current, &listed).is_some(),
        "A POLICY WITH A LIST OF ACTIONS WAS NOT CHECKED"
    );
    // A tenant whose one grant is elsewhere: its overlay check passes, so only the candidate's own check tells.
    let t = with_grants(vec![grant("permit", "tutor", "view", "Series", "all")]);
    assert!(dry_run(current, &candidate, &t).unwrap().is_empty());
}

/// A candidate policy of another shape (no action named) cannot be narrowed: the whole set is checked, and an
/// unreadable one is reported (rev7 #781). Slow (the full check, tens of seconds in a debug build): a test of its own,
/// so the fast cases beside it do not wait.
#[test]
fn a_candidate_policy_of_another_shape_gets_the_full_check() {
    let current = manifest::tutoring();
    let mut wide = current.clone();
    wide.policies.push_str(
        "\npermit (principal in Role::\"parent\", action, resource is Occurrence)\n\
         when { resource.tenant == principal.tenant && resource.mode like \"a*\" };\n",
    );
    assert!(
        pack_access(current, &wide).is_some(),
        "A POLICY OF ANOTHER SHAPE WAS NOT CHECKED"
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
    // The admin role (`admin.roles`) is the manager: each coordinator here holds it too.
    for role in ["coordinator", "manager"] {
        admin
            .execute(
                "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) VALUES ($1, $2, $3, $4, $5, $6)",
                &[&t.id.0, &Uuid::new_v4(), &boss, &t.org.net, &role, &scope],
            )
            .await
            .unwrap();
    }
    let k: Kernel = db
        .kernel(Arc::new(StaticDirectory::default()), NOW, 4, &[])
        .roles_from_tenant_data()
        .unwrap();
    let c = ctx(t.id, boss);
    let site = (Uuid::new_v4(), t.org.sites[0][0]);
    for role in ["coordinator", "manager"] {
        admin
            .execute(
                "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) VALUES ($1, $2, $3, $4, $5, $6)",
                &[&t.id.0, &Uuid::new_v4(), &site.0, &site.1, &role, &json!([site.1.to_string()])],
            )
            .await
            .unwrap();
    }
    let r = k.publish_overlay(&ctx(t.id, site.0), &[], "test").await;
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
    let g = vec![grant("permit", "tutor", "view", "SchoolClass", "all")];
    k.publish_overlay(&c, &g, "test")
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

/// The publish check of an overlay translates the residuals of the tables and actions its grants name, every role
/// (#722): those are the only ones its policies can change. A grant whose residual cannot be translated is still
/// refused, a permit and a forbid alike; a grant elsewhere is not held to a table it cannot change.
#[test]
fn an_overlay_is_checked_on_the_tables_and_actions_it_names() {
    let m = manifest::tutoring();
    let pack = AccessEngine::from_manifest(m).unwrap();
    let mut cat = Catalog::from_manifest(m);
    // Series' records no longer say their agency to the translator: `resource.tenant` has no column there.
    let series = cat
        .access_of_mut("Series")
        .expect("Series has an access map");
    assert!(
        series.attrs.remove("tenant").is_some(),
        "Series maps its tenant"
    );
    // Offered here, so the translation alone is judged (the pack offers neither).
    for records in ["Series", "Occurrence"] {
        let offer =
            json!({"records": records, "roles": ["tutor"], "actions": ["view"], "reach": "all"});
        cat.offers.push(serde_json::from_value(offer).unwrap());
    }
    let people = crate::policy_overlay::roles_of(m.pack_config.get("access.role_order"));
    let reads = crate::readers::all_read_scopes_of(&m.registry);
    let rights = cat.person_rights();
    let check = |g: Grant| {
        crate::policy_overlay::check(&[g], &pack, &cat, &people, &reads, &rights, 0)
            .map(|_| ())
            .map_err(|r| r.code)
    };
    for effect in ["permit", "forbid"] {
        assert_eq!(
            check(grant(effect, "tutor", "view", "Series", "all")),
            Err("access.policy_untranslatable".to_string()),
            "AN UNTRANSLATABLE {effect} WAS PUBLISHED"
        );
    }
    assert_eq!(
        check(grant("permit", "tutor", "view", "Occurrence", "all")),
        Ok(()),
        "THE CHECK WAS NOT NARROWED: a grant on Occurrence is held to Series"
    );
}

/// The narrowing reads the overlay's compiled policies: only the overlay's own shape narrows; any other shape, a
/// future one included, runs the full check.
#[test]
fn only_the_overlay_shape_narrows_the_check() {
    use crate::policy_overlay::touched;
    let own = "permit (principal in Role::\"tutor\", action == Action::\"view\", resource is Series)\n\
               when { resource.tenant == principal.tenant };\n\
               forbid (principal in Role::\"coordinator\", action == Action::\"edit\", resource is Occurrence)\n\
               when { resource.tenant == principal.tenant };\n";
    let (types, actions) = touched(own).expect("THE OVERLAY'S OWN SHAPE DOES NOT NARROW");
    assert_eq!(
        (
            types.into_iter().collect::<Vec<_>>(),
            actions.into_iter().collect::<Vec<_>>()
        ),
        (
            vec!["Occurrence".to_string(), "Series".to_string()],
            vec!["edit".to_string(), "view".to_string()]
        ),
        "THE WRONG TABLES OR ACTIONS ARE CHECKED"
    );
    // A list of actions narrows to exactly those (the schema declares no action groups): the pack's common shape.
    let listed = "permit (principal in Role::\"tutor\", action in [Action::\"view\", Action::\"edit\"], resource is Series);";
    let (types, actions) = touched(listed).expect("A LIST OF ACTIONS DOES NOT NARROW");
    assert_eq!(
        (
            types.into_iter().collect::<Vec<_>>(),
            actions.into_iter().collect::<Vec<_>>()
        ),
        (
            vec!["Series".to_string()],
            vec!["edit".to_string(), "view".to_string()]
        ),
        "A LIST NARROWS TO OTHER ACTIONS"
    );
    for other in [
        "permit (principal, action, resource);",
        "permit (principal in Role::\"tutor\", action in [Action::\"view\", Other::Action::\"edit\"], resource is Series);",
        "permit (principal in Role::\"tutor\", action == Action::\"view\", resource);",
        "permit (principal == User::\"u\", action == Action::\"view\", resource is Series);",
        "permit (principal in Role::\"tutor\", action == Action::\"view\", resource in Series::\"s\");",
        "permit (principal in Group::\"g\", action == Action::\"view\", resource is Series);",
        "permit (principal in Role::\"tutor\", action == Other::Action::\"view\", resource is Series);",
    ] {
        assert!(
            touched(other).is_none(),
            "ANOTHER SHAPE NARROWS THE CHECK: {other}"
        );
    }
    // What `compile` writes has that shape, so a published overlay is narrowed.
    let m = manifest::tutoring();
    let src = compile(
        &[grant("permit", "tutor", "view", "Series", "unit")],
        &AccessEngine::from_manifest(m).unwrap(),
        &Catalog::from_manifest(m),
        &crate::policy_overlay::roles_of(m.pack_config.get("access.role_order")),
    )
    .unwrap();
    assert!(
        touched(&src).is_some(),
        "A COMPILED OVERLAY IS NOT NARROWED: {src}"
    );
}

/// An overlay's own policies are held to strict validation (#722: the pack's set, validated when the engine was made,
/// is not validated again): a policy reading an attribute the schema does not have is refused.
#[test]
fn an_overlay_policy_is_validated_strictly() {
    let pack = AccessEngine::from_manifest(manifest::tutoring()).unwrap();
    let bad = "permit (principal in Role::\"tutor\", action == Action::\"view\", resource is Series)\n\
               when { resource.no_such_attribute == 1 };\n";
    let e = pack.with_overlay(bad).err().map(|e| e.to_string());
    assert!(
        e.as_deref().is_some_and(|e| e.contains("cedar validation")),
        "AN INVALID OVERLAY POLICY WAS ACCEPTED: {e:?}"
    );
}

/// The first failing grant is found by halving (#722): the least failing prefix, for every length and place.
#[test]
fn the_first_failing_grant_is_the_least_failing_prefix() {
    use crate::policy_overlay::first_failing;
    for n in 1..40 {
        for k in 0..n {
            let calls = std::cell::Cell::new(0);
            let got = first_failing(n, |i| {
                calls.set(calls.get() + 1);
                i >= k
            });
            assert_eq!(got, k, "THE HALVING NAMED ANOTHER GRANT: {k} of {n}");
            assert!(
                calls.get() <= 7,
                "NOT HALVED: {} checks for {n}",
                calls.get()
            );
        }
    }
}
/// A tenant's policy versions are written one at a time: a second writer waits for the first to commit and then takes
/// the next version, where it would otherwise read the same live version and fail on the unique one as a duplicate.
#[tokio::test]
async fn two_policy_writers_take_one_version_each() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let t = seed_tenant(&admin, "public").await;
    add_tenant(&admin, t.id.0, "shared", None, None).await;
    let k: Kernel = db
        .kernel(Arc::new(StaticDirectory::default()), NOW, 4, &[])
        .roles_from_tenant_data()
        .unwrap();
    let row = || {
        kernel_api::Record::from([
            ("source".to_string(), kernel_api::Value::Text(String::new())),
            ("kind".to_string(), kernel_api::Value::Text("add".into())),
            ("grants".to_string(), kernel_api::Value::Json(json!([]))),
        ])
    };
    let first = k.begin(t.id, true).await.unwrap();
    assert_eq!(k.write_version(&first, t.id, row()).await.unwrap(), 1);
    let second = async {
        let tx = k.begin(t.id, true).await.unwrap();
        let v = k.write_version(&tx, t.id, row()).await;
        if v.is_ok() {
            tx.commit().await.unwrap();
        }
        v.map_err(|e| e.to_string())
    };
    let commit_first = async {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        first.commit().await.unwrap();
    };
    let (v, ()) = tokio::join!(second, commit_first);
    assert_eq!(v, Ok(2), "TWO POLICY WRITERS TOOK THE SAME VERSION");
}
