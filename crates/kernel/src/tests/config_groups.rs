//! Groups (tier 1, ADR 011 amendment of 26 Dec, row k-config-groups part 1): a tenant's groups and their values go
//! through drafts, publish, history and restore with its other values; every refusal is answered at once and
//! nothing is written; a unit of another tenant is never a group's unit; a key takes only the groups its
//! registry `targets:` allow; the limits hold. Part 2: a read takes the value of the groups that hold in its context,
//! names each target the key lists, and fails closed on two groups that disagree; publish refuses those.
use std::collections::BTreeMap;
use std::sync::Arc;

use kernel_api::targets::{Dimension, Targets};
use kernel_api::{
    ActorId, ConfigKey, PortError, Record, RecordId, Records, RequestCtx, Settings, TenantId, Value,
};
use manifest::Manifest;
use serde_json::{Value as J, json};
use uuid::Uuid;

use super::commands::pack_with;
use crate::config_versions::ConfigDraft;
use crate::settings::SettingSource;
use crate::testkit::TestDb;
use crate::{FixedClock, Kernel};

const REG: &str = "packs/core/config-registry.yaml";
/// The key the tests' groups set: it takes every dimension a group may name.
const KEY: &str = "booking.default_places";
/// A safety key (`lower`) that takes groups too; its platform value is 8.
const LATE: &str = "occurrence.late_alert_minutes";

struct World {
    db: TestDb,
    k: Arc<Kernel>,
    admin: RequestCtx,
    other: RequestCtx,
    /// A tutor at site A.
    tutor: RequestCtx,
    /// Sites A and B under the network N, school C under A; X is the other tenant's.
    n: Uuid,
    a: Uuid,
    b: Uuid,
    c: Uuid,
    x: Uuid,
}

/// The groups' key, and the safety key: fewer late minutes is stricter.
fn world_pack() -> &'static Manifest {
    world_pack_and(&[])
}

/// The world's pack with `more` edits on top.
fn world_pack_and(more: &[(&str, &str, &str)]) -> &'static Manifest {
    let targets = "    targets: [mode, programme, audience, org_unit]\n";
    let late =
        format!("    label: config.occurrence.late_alert_minutes\n{targets}    safety: lower\n");
    let places = format!("    label: config.booking.default_places\n{targets}");
    let mut edits: Vec<(&str, &str, &str)> = vec![
        (REG, "    label: config.booking.default_places\n", &places),
        (
            REG,
            "    label: config.occurrence.late_alert_minutes\n",
            &late,
        ),
        // A key that varies by mode and site only (no programme): a pair, a session and a site read it (rev7 #228).
        (
            REG,
            "    label: config.occurrence.overrun_grace_minutes\n",
            "    label: config.occurrence.overrun_grace_minutes\n    targets: [mode, org_unit]\n",
        ),
        // A unit-level safety key that is no ceiling, read at its highest (rev5 #219).
        (
            REG,
            "    scopes: [platform, pack, tenant]\n    consumers: [mod-occurrences]\n    label: config.occurrence.join_window_minutes\n",
            "    scopes: [platform, pack, tenant, org_unit]\n    consumers: [mod-occurrences]\n    label: config.occurrence.join_window_minutes\n    safety: higher\n",
        ),
        // A unit-level key can be a safety key too.
        (
            REG,
            "    label: config.series.retro_edit_days\n",
            "    label: config.series.retro_edit_days\n    safety: lower\n",
        ),
    ];
    edits.extend_from_slice(more);
    pack_with(&edits)
}

async fn world() -> Option<World> {
    let db = TestDb::new().await?;
    let (tenant, other) = (TenantId(Uuid::new_v4()), TenantId(Uuid::new_v4()));
    db.add_tenant(tenant, true).await;
    db.add_tenant(other, true).await;
    let (n, a, b, c, x) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    db.add_org(
        tenant,
        &[(n, None), (a, Some(n)), (b, Some(n)), (c, Some(a))],
    )
    .await;
    db.add_org(other, &[(x, None)]).await;
    let (admin, admin2) = (ActorId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
    db.bootstrap_member(tenant, admin, n, "coordinator", &[n])
        .await;
    db.bootstrap_member(other, admin2, x, "coordinator", &[x])
        .await;
    let tutor = ActorId(Uuid::new_v4());
    db.bootstrap_member(tenant, tutor, a, "tutor", &[]).await;
    // Two sites per group at most, so the cap is reached without a big tree.
    let k = Arc::new(
        db.kernel_on(Arc::new(FixedClock(0)), world_pack())
            .with_platform_setting("config.group_units_max", json!(2))
            .unwrap()
            .with_platform_setting(LATE, json!(8))
            .unwrap(),
    );
    Some(World {
        db,
        k,
        admin: RequestCtx::user(tenant, admin),
        other: RequestCtx::user(other, admin2),
        tutor: RequestCtx::user(tenant, tutor),
        n,
        a,
        b,
        c,
        x,
    })
}

fn changes(c: &[(&str, Option<J>)]) -> BTreeMap<String, Option<J>> {
    c.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

fn group(label: &str, when: J) -> Option<J> {
    Some(json!({ "label": label, "when": when }))
}

impl World {
    /// Saves `c` as the draft and publishes it; the new version.
    async fn publish(&self, ctx: &RequestCtx, c: &[(&str, Option<J>)]) -> i64 {
        let base_version = self.k.config_draft(ctx).await.unwrap().version;
        self.k
            .save_config_draft(
                ctx,
                ConfigDraft {
                    base_version,
                    changes: changes(c),
                },
            )
            .await
            .unwrap_or_else(|e| panic!("save: {e:?}"));
        self.k
            .publish_config_draft(ctx, "groups for the sites")
            .await
            .unwrap_or_else(|e| panic!("publish: {e:?}"))
    }

    /// The tenant's values and groups at its newest version, under their draft names.
    async fn overlay(&self, ctx: &RequestCtx) -> BTreeMap<String, J> {
        let (h, _) = self.k.config_history(ctx).await.unwrap();
        h.into_iter().next().map(|v| v.overlay).unwrap_or_default()
    }

    /// The key read by `ctx` in `mode` at `unit`, the programme absent; the refusal's code when refused.
    async fn read(&self, ctx: &RequestCtx, mode: &str, unit: Uuid) -> Result<J, String> {
        let t = Targets {
            mode: Some(mode.into()),
            org_unit: Some(unit.to_string()),
            absent: [Dimension::Programme].into(),
            ..Default::default()
        };
        self.read_at(ctx, &t).await
    }

    async fn read_at(&self, ctx: &RequestCtx, t: &Targets) -> Result<J, String> {
        self.k
            .setting_for(ctx, ConfigKey(KEY), t)
            .await
            .map_err(|e| match e {
                PortError::Invalid(r) | PortError::Refused(r) => r.code.to_string(),
                other => panic!("a typed refusal, got {other:?}"),
            })
    }

    async fn refused(&self, ctx: &RequestCtx, c: &[(&str, Option<J>)]) -> Vec<String> {
        self.try_refused(ctx, c).await.expect("refused")
    }

    /// The refusal codes of saving `c`; `None` when the save is taken.
    async fn try_refused(&self, ctx: &RequestCtx, c: &[(&str, Option<J>)]) -> Option<Vec<String>> {
        let base_version = self.k.config_draft(ctx).await.unwrap().version;
        let r = self
            .k
            .save_config_draft(
                ctx,
                ConfigDraft {
                    base_version,
                    changes: changes(c),
                },
            )
            .await;
        match r {
            Ok(_) => None,
            Err(PortError::Invalid(r) | PortError::Refused(r)) => {
                Some(r.each().into_iter().map(|r| r.code.to_string()).collect())
            }
            Err(other) => panic!("a typed refusal, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_group_is_published_kept_in_history_removed_with_its_values_and_restored() {
    let Some(w) = world().await else { return };
    let north = group(
        "North, remote",
        json!({ "mode": ["remote"], "org_unit": [w.a.to_string(), w.b.to_string()] }),
    );
    let v1 = w
        .publish(
            &w.admin,
            &[
                ("group:north", north.clone()),
                (&format!("group:north:{KEY}"), Some(json!(4))),
            ],
        )
        .await;
    let o = w.overlay(&w.admin).await;
    assert_eq!(
        o.get("group:north"),
        north.as_ref(),
        "THE GROUP IS NOT IN THE VERSION"
    );
    assert_eq!(o.get(&format!("group:north:{KEY}")), Some(&json!(4)));

    // Removing the group takes its value in the same version.
    w.publish(&w.admin, &[("group:north", None)]).await;
    let o = w.overlay(&w.admin).await;
    assert!(
        !o.keys().any(|k| k.starts_with("group:")),
        "A REMOVED GROUP LEFT A VALUE: {o:?}"
    );

    // A restore brings the group and its value back.
    w.k.restore_config_version(&w.admin, v1, "back to the sites")
        .await
        .unwrap();
    let o = w.overlay(&w.admin).await;
    assert_eq!(
        o.get("group:north"),
        north.as_ref(),
        "THE RESTORE LOST THE GROUP"
    );
    assert_eq!(o.get(&format!("group:north:{KEY}")), Some(&json!(4)));

    // The other tenant sees none of it.
    let o = w.overlay(&w.other).await;
    assert!(o.is_empty(), "ANOTHER TENANT'S GROUPS SHOWN: {o:?}");
    w.db.drop_db().await;
}

#[tokio::test]
async fn every_group_refusal_is_answered_at_once_and_nothing_is_written() {
    let Some(w) = world().await else { return };
    let before = w.k.config_draft(&w.admin).await.unwrap().version;
    let got = w
        .refused(
            &w.admin,
            &[
                // Not a short lowercase name.
                ("group:North", group("n", json!({ "mode": ["remote"] }))),
                // A label longer than config.group_name_max_length (80).
                (
                    "group:wordy",
                    group(&"w".repeat(81), json!({ "mode": ["remote"] })),
                ),
                // A control character in the label.
                ("group:nul", group("a\u{0}b", json!({ "mode": ["remote"] }))),
                // The same site in lower and upper case.
                (
                    "group:same_site",
                    group(
                        "s",
                        json!({ "org_unit": [w.a.to_string(), w.a.to_string().to_uppercase()] }),
                    ),
                ),
                // A value twice, and more sites than config.group_units_max (2).
                (
                    "group:twice",
                    group("t", json!({ "mode": ["remote", "remote"] })),
                ),
                (
                    "group:many",
                    group(
                        "m",
                        json!({ "org_unit": [w.a.to_string(), w.b.to_string(), w.x.to_string()] }),
                    ),
                ),
                // A name that spells a target value.
                (
                    "group:remote_sites",
                    group("r", json!({ "mode": ["remote"] })),
                ),
                // No condition.
                ("group:empty", group("e", json!({}))),
                // A dimension groups do not take.
                ("group:later", group("l", json!({ "period": ["2027"] }))),
                ("group:far", group("f", json!({ "mode": ["teleport"] }))),
                // The other tenant's unit, and one that is not a unit at all.
                (
                    "group:theirs",
                    group("t", json!({ "org_unit": [w.x.to_string()] })),
                ),
                (
                    "group:nowhere",
                    group("w", json!({ "org_unit": ["not-a-unit"] })),
                ),
                // A value for no group, and one for a key that does not differ by site.
                ("group:ghost:booking.default_places", Some(json!(3))),
                (
                    "group:south",
                    group("s", json!({ "org_unit": [w.b.to_string()] })),
                ),
                ("group:south:booking.slots_max", Some(json!(3))),
                // A key only the settings document confirms, and a key whose value must be one of a list.
                ("group:south:crm.sensitive_fields", Some(json!([]))),
                ("group:south:tenant.default_language", Some(json!("en"))),
            ],
        )
        .await;
    for code in [
        "config.bad_group",
        "config.unknown_target",
        "config.unknown_org_unit",
        "config.unknown_group",
        "config.target_in_name",
        "config.group_not_allowed",
    ] {
        assert!(got.iter().any(|c| c == code), "{code} MISSING: {got:?}");
    }
    assert_eq!(
        got.iter()
            .filter(|c| *c == "config.unknown_org_unit")
            .count(),
        2,
        "ANOTHER TENANT'S UNIT WAS TAKEN: {got:?}"
    );
    assert_eq!(
        got.iter().filter(|c| *c == "config.bad_group").count(),
        8,
        "{got:?}"
    );
    assert_eq!(
        got.iter()
            .filter(|c| *c == "config.group_value_not_allowed")
            .count(),
        2,
        "A GROUP SET A KEY OF A LIST OR ONE ONLY THE SETTINGS CONFIRM: {got:?}"
    );
    let after = w.k.config_draft(&w.admin).await.unwrap();
    assert_eq!(
        (after.version, after.draft),
        (before, None),
        "A REFUSED DRAFT WAS WRITTEN"
    );
    w.db.drop_db().await;
}

#[tokio::test]
async fn a_group_value_is_held_to_its_keys_bounds_and_the_tenant_to_its_limits() {
    let Some(w) = world().await else { return };
    let site = |u: Uuid| group("site", json!({ "org_unit": [u.to_string()] }));
    // Out of the key's bounds.
    let got = w
        .refused(
            &w.admin,
            &[
                ("group:a", site(w.a)),
                (&format!("group:a:{KEY}"), Some(json!(-1))),
            ],
        )
        .await;
    assert_eq!(
        got,
        vec!["config.out_of_range"],
        "A GROUP VALUE OUT OF RANGE WAS TAKEN"
    );

    // An agency lowers its limit to one group: a second is refused.
    w.k.set_tenant_setting(&w.admin, "config.groups_max", json!(1))
        .await
        .unwrap();
    w.publish(&w.admin, &[("group:a", site(w.a))]).await;
    let got = w.try_refused(&w.admin, &[("group:b", site(w.b))]).await;
    assert_eq!(
        got,
        Some(vec!["config.too_many_groups".to_string()]),
        "THE GROUP LIMIT DID NOT HOLD"
    );
    // Replacing the one it has is not a second group.
    w.publish(&w.admin, &[("group:a", None), ("group:b", site(w.b))])
        .await;
    // And one value per group: a second key is refused.
    w.k.set_tenant_setting(&w.admin, "config.group_values_max", json!(1))
        .await
        .unwrap();
    let got = w
        .refused(
            &w.admin,
            &[
                (&format!("group:b:{KEY}"), Some(json!(4))),
                ("group:b:booking.slots_max", Some(json!(2))),
            ],
        )
        .await;
    assert!(
        got.iter().any(|c| c == "config.too_many_group_values"),
        "THE GROUP VALUES LIMIT DID NOT HOLD: {got:?}"
    );

    w.db.drop_db().await;
}

/// The checks run again at publish and at restore: a unit can leave the tree after the save, or since the version.
#[tokio::test]
async fn publish_and_restore_check_the_groups_against_todays_tree() {
    let Some(w) = world().await else { return };
    let site_b = group("B", json!({ "org_unit": [w.b.to_string()] }));
    let v1 = w
        .publish(&w.admin, &[("group:south", site_b.clone())])
        .await;
    w.publish(&w.admin, &[("group:south", None)]).await;
    // Saved while B is in the tree, then B leaves it.
    let base_version = w.k.config_draft(&w.admin).await.unwrap().version;
    w.k.save_config_draft(
        &w.admin,
        ConfigDraft {
            base_version,
            changes: changes(&[("group:south", site_b)]),
        },
    )
    .await
    .unwrap();
    w.db.exec(&format!(
        "DELETE FROM org_closure WHERE ancestor = '{0}' OR descendant = '{0}'",
        w.b
    ))
    .await;
    let code = |e: PortError| match e {
        PortError::Invalid(r) | PortError::Refused(r) => r
            .each()
            .into_iter()
            .map(|r| r.code.to_string())
            .collect::<Vec<_>>(),
        other => panic!("a typed refusal, got {other:?}"),
    };
    let e =
        w.k.publish_config_draft(&w.admin, "south again")
            .await
            .expect_err("PUBLISH TOOK A UNIT THAT LEFT THE TREE");
    assert_eq!(code(e), vec!["config.unknown_org_unit"]);
    let e =
        w.k.restore_config_version(&w.admin, v1, "back to the south")
            .await
            .expect_err("RESTORE TOOK A UNIT THAT LEFT THE TREE");
    assert_eq!(code(e), vec!["config.unknown_org_unit"]);
    w.db.drop_db().await;
}

/// Each change of a group has its audit row, label included; a group or a value left as it is has none.
#[tokio::test]
async fn the_audit_shows_a_groups_label_and_conditions_and_skips_what_did_not_change() {
    let Some(w) = world().await else { return };
    let rows = |action: &str, label: &str| {
        let (db, action, label) = (&w.db, action.to_string(), label.to_string());
        async move {
            db.scalar(&format!(
                "SELECT count(*) FROM audit_log WHERE action = '{action}' \
                 AND to_value->>'label' = '{label}' AND to_value->'when' ? 'mode'"
            ))
            .await
        }
    };
    let when = json!({ "mode": ["remote"] });
    let v1 = w
        .publish(
            &w.admin,
            &[
                ("group:north", group("One", when.clone())),
                (&format!("group:north:{KEY}"), Some(json!(4))),
            ],
        )
        .await;
    w.publish(&w.admin, &[("group:north", group("Two", when.clone()))])
        .await;
    assert_eq!(
        rows("settings.set_group", "Two").await,
        1,
        "THE AUDIT DOES NOT SHOW THE NEW LABEL"
    );
    assert_eq!(
        rows("settings.set_group", "One").await,
        1,
        "NO AUDIT ROW OF THE GROUP"
    );
    const ALL: &str = "SELECT count(*) FROM audit_log WHERE action LIKE 'settings.%group%'";
    let before = w.db.scalar(ALL).await;
    // Restoring v1 changes the label back; the value is the same and writes no row.
    w.k.restore_config_version(&w.admin, v1, "back to one")
        .await
        .unwrap();
    assert_eq!(
        w.db.scalar(ALL).await - before,
        1,
        "AN UNCHANGED GROUP OR VALUE WAS AUDITED"
    );
    w.db.drop_db().await;
}

/// The group level answers before the agency's value, where its conditions hold: a site holds for its schools, never
/// for a sibling or the network above it; a role group for whoever holds the role, never for what a caller says.
#[tokio::test]
async fn a_read_takes_the_group_that_holds_in_its_context() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.a.to_string(), w.b.to_string());
    w.publish(
        &w.admin,
        &[
            (KEY, Some(json!(4))),
            (
                "group:north",
                group("A, remote", json!({ "mode": ["remote"], "org_unit": [a] })),
            ),
            (&format!("group:north:{KEY}"), Some(json!(6))),
            (
                "group:tutors_b",
                group(
                    "Tutors at B",
                    json!({ "audience": ["tutor"], "org_unit": [b] }),
                ),
            ),
            (&format!("group:tutors_b:{KEY}"), Some(json!(2))),
        ],
    )
    .await;
    let at = |mode: &'static str, unit: Uuid| w.read(&w.admin, mode, unit);
    assert_eq!(at("remote", w.a).await, Ok(json!(6)));
    assert_eq!(
        at("remote", w.c).await,
        Ok(json!(6)),
        "A SITE'S GROUP DID NOT HOLD FOR ITS SCHOOL"
    );
    assert_eq!(at("in_person", w.a).await, Ok(json!(4)));
    assert_eq!(
        at("remote", w.b).await,
        Ok(json!(4)),
        "a sibling is not inside the site"
    );
    assert_eq!(
        at("remote", w.n).await,
        Ok(json!(4)),
        "a site's group holds below it, not above"
    );
    // The audience is the principal's: the tutor at B gets 2, the coordinator 4.
    assert_eq!(w.read(&w.tutor, "in_person", w.b).await, Ok(json!(2)));
    assert_eq!(w.read(&w.admin, "in_person", w.b).await, Ok(json!(4)));
    // A unit of another tenant, or no unit at all, is refused, never read as the agency's value.
    assert_eq!(
        at("remote", w.x).await,
        Err("config.unknown_org_unit".into()),
        "ANOTHER TENANT'S UNIT WAS READ"
    );
    w.db.drop_db().await;
}

/// A read names each dimension the key lists, or says it has none: leaving one out cannot skip a group.
#[tokio::test]
async fn a_read_without_a_target_the_key_lists_is_refused() {
    let Some(w) = world().await else { return };
    let mut t = Targets {
        mode: Some("remote".into()),
        org_unit: Some(w.a.to_string()),
        ..Default::default()
    };
    assert_eq!(
        w.read_at(&w.admin, &t).await,
        Err("config.target_missing".into()),
        "A READ WITHOUT ITS PROGRAMME WAS ANSWERED"
    );
    t.absent.insert(Dimension::Programme);
    assert!(w.read_at(&w.admin, &t).await.is_ok());
    t.org_unit = None;
    assert_eq!(
        w.read_at(&w.admin, &t).await,
        Err("config.target_missing".into())
    );
    t.absent.insert(Dimension::OrgUnit);
    assert!(w.read_at(&w.admin, &t).await.is_ok());
    w.db.drop_db().await;
}

/// Two groups that can both apply and give a key different values are refused, whichever is more specific: a value
/// in both lists, one unit inside the other, any two role groups (one person can hold both), or a dimension only one
/// of them conditions on. Disjoint lists, sibling sites, or the same value pass.
#[tokio::test]
async fn two_groups_that_can_both_apply_and_disagree_are_refused() {
    let Some(w) = world().await else { return };
    let (a, b, c) = (w.a.to_string(), w.b.to_string(), w.c.to_string());
    let v = format!("group:two:{KEY}");
    let w_ = &w;
    let pair = |one: J, two: J, same: bool| {
        let v = v.clone();
        async move {
            w_.try_refused(
                &w_.admin,
                &[
                    ("group:one", group("One", one)),
                    (&format!("group:one:{KEY}"), Some(json!(6))),
                    ("group:two", group("Two", two)),
                    (&v, Some(json!(if same { 6 } else { 7 }))),
                ],
            )
            .await
        }
    };
    let ambiguous = Some(vec!["config.ambiguous_group".to_string()]);
    let cases = [
        (
            json!({ "mode": ["remote"] }),
            json!({ "mode": ["remote", "in_person"] }),
            "A MODE IN BOTH LISTS",
        ),
        (
            json!({ "org_unit": [a] }),
            json!({ "org_unit": [c] }),
            "A SCHOOL INSIDE THE SITE",
        ),
        (
            json!({ "audience": ["tutor"] }),
            json!({ "audience": ["coordinator"] }),
            "TWO ROLE GROUPS",
        ),
        (
            json!({ "mode": ["remote"] }),
            json!({ "org_unit": [b] }),
            "A DIMENSION ONLY ONE CONDITIONS ON",
        ),
    ];
    for (one, two, what) in cases {
        assert_eq!(pair(one, two, false).await, ambiguous, "TAKEN: {what}");
    }
    let apart = [
        (
            json!({ "mode": ["remote"] }),
            json!({ "mode": ["in_person"] }),
        ),
        (json!({ "org_unit": [a] }), json!({ "org_unit": [b] })),
    ];
    for (one, two) in apart {
        assert_eq!(
            pair(one, two, false).await,
            None,
            "groups that cannot both apply"
        );
    }
    assert_eq!(
        pair(
            json!({ "mode": ["remote"] }),
            json!({ "org_unit": [b] }),
            true
        )
        .await,
        None
    );
    w.db.drop_db().await;
}

/// Sibling sites' groups pass; once one site moves under the other, a read there fails closed and the next publish,
/// of anything, is refused: neither order nor specificity decides.
#[tokio::test]
async fn groups_a_unit_move_makes_overlap_fail_closed_at_read_and_publish() {
    let Some(w) = world().await else { return };
    w.publish(
        &w.admin,
        &[
            (
                "group:site_a",
                group("A", json!({ "org_unit": [w.a.to_string()] })),
            ),
            (&format!("group:site_a:{KEY}"), Some(json!(6))),
            (
                "group:site_b",
                group("B", json!({ "org_unit": [w.b.to_string()] })),
            ),
            (&format!("group:site_b:{KEY}"), Some(json!(7))),
        ],
    )
    .await;
    assert_eq!(w.read(&w.admin, "remote", w.b).await, Ok(json!(7)));
    w.db.exec(&format!(
        "INSERT INTO org_closure (tenant_id, ancestor, descendant) VALUES ('{}', '{}', '{}')",
        w.admin.tenant.0, w.a, w.b
    ))
    .await;
    assert_eq!(
        w.read(&w.admin, "remote", w.b).await,
        Err("config.ambiguous_group".into()),
        "A READ CHOSE BETWEEN TWO GROUPS THAT DISAGREE"
    );
    assert_eq!(w.read(&w.admin, "remote", w.a).await, Ok(json!(6)));
    assert_eq!(
        w.try_refused(&w.admin, &[(KEY, Some(json!(4)))]).await,
        Some(vec!["config.ambiguous_group".to_string()]),
        "A PUBLISH KEPT TWO GROUPS THAT NOW OVERLAP"
    );
    w.db.drop_db().await;
}

/// A safety key reads the strictest of every value that applies, whatever the precedence: groups that hold (even two
/// that disagree), the agency's, the pack's (5 here) and the platform's. No agency, group or unit value may be weaker than the
/// platform's, and a platform made stricter later holds the stored values to it.
#[tokio::test]
async fn a_safety_key_reads_the_strictest_value_and_none_is_weaker_than_the_platform() {
    let Some(w) = world().await else { return };
    let weaker = |_: i64| Some(vec!["config.weaker_than_platform".to_string()]);
    let late_value = format!("group:any:{LATE}");
    let any = group("Remote", json!({ "mode": ["remote"] }));
    assert_eq!(
        w.try_refused(&w.admin, &[(LATE, Some(json!(10)))]).await,
        weaker(8),
        "AN AGENCY VALUE WEAKER THAN THE PLATFORM WAS TAKEN"
    );
    assert_eq!(
        w.try_refused(
            &w.admin,
            &[("group:any", any.clone()), (&late_value, Some(json!(9)))]
        )
        .await,
        weaker(8),
        "A GROUP VALUE WEAKER THAN THE PLATFORM WAS TAKEN"
    );
    // The unit-level key's platform value is its default, 7.
    let retro = "series.retro_edit_days";
    match w
        .k
        .set_org_unit_setting(&w.admin, retro, w.a, json!(12))
        .await
    {
        Err(PortError::Invalid(r)) => {
            assert_eq!(r.code, "config.weaker_than_platform");
            assert_eq!(r.params.get("limit"), Some(&json!(7)));
        }
        other => panic!("A UNIT VALUE WEAKER THAN THE PLATFORM WAS TAKEN: {other:?}"),
    }
    // Two groups that both hold and disagree: no ambiguity for a safety key, the strictest is read.
    let both = &[
        (LATE, Some(json!(4))),
        ("group:any", any),
        (&late_value, Some(json!(3))),
        (
            "group:leads",
            group("Coordinators", json!({ "audience": ["coordinator"] })),
        ),
        (&format!("group:leads:{LATE}"), Some(json!(2))),
    ];
    assert_eq!(
        w.try_refused(&w.admin, both).await,
        None,
        "TWO SAFETY GROUPS THAT DISAGREE WERE REFUSED"
    );
    w.publish(&w.admin, both).await;
    let late = |ctx: RequestCtx, mode: &'static str| {
        let k = w.k.clone();
        let unit = w.a.to_string();
        async move {
            let t = Targets {
                mode: Some(mode.into()),
                org_unit: Some(unit),
                absent: [Dimension::Programme].into(),
                ..Default::default()
            };
            k.setting_for(&ctx, ConfigKey(LATE), &t)
                .await
                .unwrap_or_else(|e| panic!("A SAFETY READ FAILED: {e:?}"))
        }
    };
    assert_eq!(
        late(w.admin, "remote").await,
        json!(2),
        "THE STRICTEST VALUE WAS NOT READ"
    );
    assert_eq!(late(w.tutor, "remote").await, json!(3));
    assert_eq!(
        late(w.tutor, "in_person").await,
        json!(4),
        "the agency's 4 is stricter than the pack's 5 and the platform's 8"
    );
    // The host makes the platform stricter: every stored value is held to it at read.
    let stricter = Arc::new(
        w.db.kernel_on(Arc::new(FixedClock(0)), world_pack())
            .with_platform_setting(LATE, json!(3))
            .unwrap(),
    );
    let t = Targets {
        mode: Some("in_person".into()),
        org_unit: Some(w.a.to_string()),
        absent: [Dimension::Programme].into(),
        ..Default::default()
    };
    assert_eq!(
        stricter
            .setting_for(&w.tutor, ConfigKey(LATE), &t)
            .await
            .unwrap(),
        json!(3),
        "A STORED VALUE WEAKER THAN THE PLATFORM WAS READ"
    );
    w.db.drop_db().await;
}

/// rev6 #208: a role group holds only for whoever holds every role it lists, a programme group only for its
/// programme; two groups that hold and agree are read; a group's value is held to a platform ceiling lowered later.
#[tokio::test]
async fn a_group_holds_by_every_role_and_its_programme_and_stays_under_the_ceiling() {
    let Some(w) = world().await else { return };
    let a = w.a.to_string();
    w.publish(
        &w.admin,
        &[
            (KEY, Some(json!(4))),
            (
                "group:pairs",
                group(
                    "Tutors who are referents",
                    json!({ "audience": ["tutor", "referent"], "programme": ["homework_help"] }),
                ),
            ),
            (&format!("group:pairs:{KEY}"), Some(json!(9))),
            (
                "group:mentors",
                group("Mentoring", json!({ "programme": ["mentoring"] })),
            ),
            (&format!("group:mentors:{KEY}"), Some(json!(8))),
            (
                "group:mentors_a",
                group(
                    "Mentoring at A",
                    json!({ "programme": ["mentoring"], "org_unit": [a] }),
                ),
            ),
            (&format!("group:mentors_a:{KEY}"), Some(json!(8))),
        ],
    )
    .await;
    let t = |programme: &str, unit: Uuid| Targets {
        mode: Some("in_person".into()),
        programme: Some(programme.into()),
        org_unit: Some(unit.to_string()),
        ..Default::default()
    };
    assert_eq!(
        w.read_at(&w.admin, &t("homework_help", w.b)).await,
        Ok(json!(4)),
        "A PROGRAMME GROUP HELD FOR ANOTHER PROGRAMME"
    );
    assert_eq!(
        w.read_at(&w.tutor, &t("homework_help", w.a)).await,
        Ok(json!(4)),
        "A GROUP HELD FOR ONE OF ITS TWO ROLES"
    );
    assert_eq!(
        w.read_at(&w.admin, &t("mentoring", w.b)).await,
        Ok(json!(8)),
        "A PROGRAMME GROUP DID NOT HOLD FOR ITS PROGRAMME"
    );
    assert_eq!(
        w.read_at(&w.admin, &t("mentoring", w.a)).await,
        Ok(json!(8)),
        "TWO GROUPS THAT AGREE WERE REFUSED"
    );
    // The host lowers the ceiling after the publish: the group's 8 is read as the platform's 5.
    let lower =
        w.db.kernel_on(Arc::new(FixedClock(0)), world_pack())
            .with_platform_setting(KEY, json!(5))
            .unwrap();
    assert_eq!(
        lower
            .setting_for(&w.admin, ConfigKey(KEY), &t("mentoring", w.b))
            .await
            .unwrap(),
        json!(5),
        "A GROUP WENT ABOVE THE PLATFORM CEILING"
    );
    w.db.drop_db().await;
}

/// Lesson cg-3: a read for a record takes its targets from the record (its mode, its site) and the principal, never
/// from the caller, so a caller cannot name the mode or the site of a laxer group. Another tenant's record is not
/// found.
#[tokio::test]
async fn a_read_for_a_record_takes_the_records_mode_and_site() {
    let Some(w) = world().await else { return };
    w.publish(
        &w.admin,
        &[
            (KEY, Some(json!(4))),
            (
                "group:north",
                group(
                    "A, remote",
                    json!({ "mode": ["remote"], "org_unit": [w.a.to_string()] }),
                ),
            ),
            (&format!("group:north:{KEY}"), Some(json!(6))),
            (
                "group:site_b",
                group("B", json!({ "org_unit": [w.b.to_string()] })),
            ),
            (&format!("group:site_b:{KEY}"), Some(json!(7))),
        ],
    )
    .await;
    let db = &w.db;
    let learner = |tenant: TenantId, site: Uuid, mode: &str| {
        let id = Uuid::new_v4();
        let sql = format!(
            "INSERT INTO learners (tenant_id, id, site_id, first_name, last_name, level, status, mode) \
             VALUES ('{}', '{id}', '{site}', 'Ada', 'Brook', 'high', 'active', '{mode}')",
            tenant.0
        );
        async move {
            db.exec(&sql).await;
            RecordId(id)
        }
    };
    let remote_c = learner(w.admin.tenant, w.c, "remote").await;
    let present_c = learner(w.admin.tenant, w.c, "in_person").await;
    let remote_b = learner(w.admin.tenant, w.b, "remote").await;
    let elsewhere = learner(w.other.tenant, w.x, "remote").await;
    let read = |id: RecordId| {
        w.k.setting_for_record(&w.admin, ConfigKey(KEY), "learners", id)
    };
    assert_eq!(
        read(remote_b).await.unwrap(),
        json!(7),
        "A RECORD WAS READ WITHOUT ITS SITE"
    );
    assert_eq!(
        read(remote_c).await.unwrap(),
        json!(6),
        "A RECORD WAS READ WITHOUT ITS MODE"
    );
    assert_eq!(
        read(present_c).await.unwrap(),
        json!(4),
        "A RECORD WAS READ WITH ANOTHER MODE THAN ITS OWN"
    );
    // A key that does not vary by site or mode reads as it would for anyone, not refused for the record's site.
    let plain =
        w.k.setting_for_record(
            &w.admin,
            ConfigKey("tenant.week_starts_on"),
            "learners",
            remote_c,
        )
        .await;
    assert_eq!(
        plain,
        w.k.setting(&w.admin, ConfigKey("tenant.week_starts_on"))
            .await,
        "A RECORD READ OF A KEY WITHOUT ITS TARGETS WAS REFUSED"
    );
    assert!(plain.is_ok(), "{plain:?}");
    // The caller's word would have read the laxer group for the record at C; the record's own mode decides.
    assert_eq!(w.read(&w.admin, "remote", w.c).await, Ok(json!(6)));
    assert!(
        matches!(read(elsewhere).await, Err(PortError::NotFound)),
        "ANOTHER TENANT'S RECORD WAS READ"
    );
    // A record of the tenant outside the caller's reach reads as not found too (rev7 #252): the tutor of A does
    // not get the learner at B, nor learn through the value that it exists or where it sits.
    assert!(
        matches!(
            w.k.get(&w.tutor, "learners", remote_b).await,
            Err(PortError::NotFound)
        ),
        "the tutor of A reads the learner at B"
    );
    assert!(
        matches!(
            w.k.setting_for_record(&w.tutor, ConfigKey(KEY), "learners", remote_b)
                .await,
            Err(PortError::NotFound)
        ),
        "A RECORD OUTSIDE THE CALLER'S REACH WAS READ"
    );
    w.db.drop_db().await;
}

/// ADR 011, "What a read shows": the explain answer lists each group's value of a key, flags the pair a unit move
/// made ambiguous and the groups whose unit is gone, and gives a safety key its strictest level and where it is set.
#[tokio::test]
async fn explain_shows_the_groups_the_ambiguous_pair_the_gone_units_and_the_strictest_level() {
    let Some(w) = world().await else { return };
    w.publish(
        &w.admin,
        &[
            (
                "group:site_a",
                group("A", json!({ "org_unit": [w.a.to_string()] })),
            ),
            (&format!("group:site_a:{KEY}"), Some(json!(6))),
            (
                "group:site_b",
                group("B", json!({ "org_unit": [w.b.to_string()] })),
            ),
            (&format!("group:site_b:{KEY}"), Some(json!(7))),
            // Inside A, with A's value: no overlap refused.
            (
                "group:school_c",
                group("C", json!({ "org_unit": [w.c.to_string()] })),
            ),
            (&format!("group:school_c:{KEY}"), Some(json!(6))),
            (LATE, Some(json!(6))),
        ],
    )
    .await;
    let explain = || async {
        let d = w.k.settings_explain(&w.admin).await.unwrap();
        let of = |k: &str| d.items.iter().find(|x| x.key == k).cloned().unwrap();
        (of(KEY), of(LATE))
    };
    let (key, late) = explain().await;
    let names: Vec<&str> = key
        .groups
        .iter()
        .filter_map(|g| g["group"].as_str())
        .collect();
    assert_eq!(
        names,
        ["school_c", "site_a", "site_b"],
        "THE KEY'S GROUPS WERE NOT SHOWN"
    );
    assert_eq!(key.groups[2]["value"], json!(7));
    assert_eq!(
        key.groups[2]["when"],
        json!({ "org_unit": [w.b.to_string()] })
    );
    assert!(
        key.ambiguous.is_empty() && key.units_gone.is_empty(),
        "A KEY WAS FLAGGED BEFORE ANY UNIT MOVED: {key:?}"
    );
    // The pack's 5 is stricter than the agency's 6 and the platform's 8: by precedence the agency's would win.
    assert_eq!(late.safety, Some("lower"));
    assert_eq!(
        (late.value, late.source),
        (json!(5), SettingSource::Pack),
        "A SAFETY KEY'S STRICTEST LEVEL WAS NOT SHOWN"
    );
    // B moves under A; C leaves the tree.
    w.db.exec(&format!(
        "INSERT INTO org_closure (tenant_id, ancestor, descendant) VALUES ('{t}', '{a}', '{b}'); \
         DELETE FROM org_closure WHERE tenant_id = '{t}' AND (descendant = '{c}' OR ancestor = '{c}')",
        t = w.admin.tenant.0,
        a = w.a,
        b = w.b,
        c = w.c
    ))
    .await;
    let (key, _) = explain().await;
    assert_eq!(
        key.ambiguous,
        ["site_a", "site_b"],
        "A PAIR A UNIT MOVE MADE AMBIGUOUS WAS NOT FLAGGED"
    );
    assert_eq!(
        key.units_gone,
        ["school_c"],
        "A GROUP OF A GONE UNIT WAS NOT FLAGGED"
    );
    // The settings read flags the same groups (3c pre-review).
    let doc = w.k.settings(&w.admin).await.unwrap();
    let item = doc.items.iter().find(|x| x.key == KEY).unwrap();
    assert_eq!(
        (&item.ambiguous, &item.units_gone),
        (
            &vec!["site_a".to_string(), "site_b".to_string()],
            &vec!["school_c".to_string()]
        ),
        "THE SETTINGS READ DID NOT FLAG A GROUP OF A GONE UNIT"
    );
    // Another tenant sees none of these groups.
    let d = w.k.settings_explain(&w.other).await.unwrap();
    let theirs = d.items.iter().find(|x| x.key == KEY).unwrap();
    assert!(
        theirs.groups.is_empty(),
        "ANOTHER TENANT'S GROUPS WERE SHOWN"
    );
    w.db.drop_db().await;
}

/// rev7 #223 and #228: a pair and a session hold their mode in their own access attribute (`mode: { field:
/// delivery_mode }`), and a site sits in itself; each reads its own group. A record holding a value the kernel
/// cannot map (a session's programme id) fails closed for a key that lists that dimension, never read as absent.
#[tokio::test]
async fn a_pair_a_session_and_a_site_read_their_own_mode_and_unit() {
    let Some(w) = world().await else { return };
    const GRACE: &str = "occurrence.overrun_grace_minutes";
    w.publish(
        &w.admin,
        &[
            (GRACE, Some(json!(20))),
            (KEY, Some(json!(4))),
            (
                "group:north",
                group(
                    "A, remote",
                    json!({ "mode": ["remote"], "org_unit": [w.a.to_string()] }),
                ),
            ),
            (&format!("group:north:{GRACE}"), Some(json!(7))),
            (&format!("group:north:{KEY}"), Some(json!(6))),
            (
                "group:site_b",
                group("B", json!({ "org_unit": [w.b.to_string()] })),
            ),
            (&format!("group:site_b:{GRACE}"), Some(json!(9))),
        ],
    )
    .await;
    let t = w.admin.tenant.0;
    let pair = |mode: &'static str| {
        let id = Uuid::new_v4();
        let sql = format!(
            "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, delivery_mode, provider_id, \
             beneficiary_id, starts_on, status) VALUES ('{t}', '{id}', '{}', 'Pair', '{}', '{mode}', '{}', '{}', \
             '2026-09-01', 'active')",
            w.c,
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4()
        );
        let db = &w.db;
        async move {
            db.exec(&sql).await;
            RecordId(id)
        }
    };
    let session = |programme: Option<Uuid>| {
        let id = Uuid::new_v4();
        let programme = programme.map_or("NULL".to_string(), |p| format!("'{p}'"));
        let sql = format!(
            "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title, starts_at, \
             ends_at, delivery_mode, programme_id) VALUES ('{t}', '{id}', '{}', '{}', '{}', 'planned', 'S', \
             '2026-09-01T10:00:00Z', '2026-09-01T11:00:00Z', 'remote', {programme})",
            w.c,
            Uuid::new_v4(),
            Uuid::new_v4()
        );
        let db = &w.db;
        async move {
            db.exec(&sql).await;
            RecordId(id)
        }
    };
    let read = |key: &'static str, entity: &'static str, id: RecordId| {
        w.k.setting_for_record(&w.admin, ConfigKey(key), entity, id)
    };
    let remote_pair = pair("remote").await;
    let present_pair = pair("in_person").await;
    assert_eq!(
        read(GRACE, "engagements", remote_pair).await,
        Ok(json!(7)),
        "A PAIR'S MODE WAS NOT READ"
    );
    assert_eq!(
        read(GRACE, "engagements", present_pair).await,
        Ok(json!(20))
    );
    let plain = session(None).await;
    assert_eq!(
        read(GRACE, "occurrences", plain).await,
        Ok(json!(7)),
        "A SESSION'S MODE WAS NOT READ"
    );
    let with_programme = session(Some(Uuid::new_v4())).await;
    match read(KEY, "occurrences", with_programme).await {
        Err(PortError::Invalid(r)) => assert_eq!(
            (r.code.as_str(), &r.params["dimension"]),
            ("config.target_missing", &json!("programme")),
            "{r:?}"
        ),
        other => panic!("A RECORD'S PROGRAMME ID WAS READ AS ABSENT: {other:?}"),
    }
    // A key that does not list the programme is read as before.
    assert_eq!(
        read(GRACE, "occurrences", with_programme).await,
        Ok(json!(7))
    );
    // A site sits in itself: unit B reads B's group, and a key without targets its plain value.
    assert_eq!(
        read(GRACE, "org_units", RecordId(w.b)).await,
        Ok(json!(9)),
        "A SITE WAS NOT READ AT ITSELF"
    );
    assert_eq!(
        read("tenant.week_starts_on", "org_units", RecordId(w.b)).await,
        w.k.setting(&w.admin, ConfigKey("tenant.week_starts_on"))
            .await
    );
    w.db.drop_db().await;
}

/// rev5 #219: every kernel reader of a safety key takes the strictest rule. The late alert's timer reads the key
/// without a record's targets, so every value that could apply counts (fail closed): a group stricter than the
/// agency wins, one weaker than it never does, and a platform made stricter later holds both.
#[tokio::test]
async fn the_late_alert_timer_reads_a_safety_key_at_its_strictest() {
    let Some(w) = world().await else { return };
    w.publish(
        &w.admin,
        &[
            (LATE, Some(json!(4))),
            (
                "group:distance",
                group("Distance", json!({ "mode": ["remote"] })),
            ),
            (&format!("group:distance:{LATE}"), Some(json!(2))),
        ],
    )
    .await;
    let late_at = |k: Arc<Kernel>| {
        let (w, start) = (
            &w,
            chrono::DateTime::parse_from_rfc3339("2026-12-01T13:00:00Z")
                .unwrap()
                .to_utc(),
        );
        async move {
            let fields = Record::from([
                ("site_id".to_string(), Value::Uuid(w.a)),
                ("provider_id".to_string(), Value::Uuid(Uuid::new_v4())),
                ("beneficiary_id".to_string(), Value::Uuid(Uuid::new_v4())),
                ("title".to_string(), Value::Text("Maths".into())),
                ("starts_at".to_string(), Value::Time(start)),
                (
                    "ends_at".to_string(),
                    Value::Time(start + chrono::TimeDelta::hours(1)),
                ),
            ]);
            let rec = k.create(&w.admin, "occurrences", fields).await.unwrap();
            let Value::Uuid(id) = rec["id"] else {
                panic!("{rec:?}")
            };
            let job =
                w.db.jobs(w.admin.tenant)
                    .await
                    .into_iter()
                    .find(|j| j.record == Some(id) && j.flow == "occurrence.timer.provider_late")
                    .expect("the late alert is planned");
            (job.next_at - start).num_minutes()
        }
    };
    // A platform made stricter than every stored value: the timer is held to it.
    let stricter = Arc::new(
        w.db.kernel_on(Arc::new(FixedClock(0)), world_pack())
            .with_platform_setting(LATE, json!(1))
            .unwrap(),
    );
    assert_eq!(
        late_at(stricter).await,
        1,
        "THE LATE ALERT TIMER SKIPPED THE SAFETY RULE"
    );
    // The group stricter than the agency, whichever record the alert is for.
    assert_eq!(
        late_at(w.k.clone()).await,
        2,
        "THE LATE ALERT TIMER SKIPPED A GROUP"
    );
    w.db.drop_db().await;
}

/// rev5 #219: a safety read where a group holds keeps the agency value when it is the stricter: a group weaker than
/// the agency (6 over 4, `lower`) is never the answer.
#[tokio::test]
async fn a_group_weaker_than_the_agency_is_not_read_for_a_safety_key() {
    let Some(w) = world().await else { return };
    w.publish(
        &w.admin,
        &[
            (LATE, Some(json!(4))),
            (
                "group:distance",
                group("Distance", json!({ "mode": ["remote"] })),
            ),
            (&format!("group:distance:{LATE}"), Some(json!(6))),
        ],
    )
    .await;
    let t = Targets {
        mode: Some("remote".into()),
        org_unit: Some(w.a.to_string()),
        absent: [Dimension::Programme].into(),
        ..Targets::default()
    };
    assert_eq!(
        w.k.setting_for(&w.admin, ConfigKey(LATE), &t).await,
        Ok(json!(4)),
        "A SAFETY READ DROPPED THE AGENCY VALUE FOR A WEAKER GROUP"
    );
    w.db.drop_db().await;
}

/// rev5 #219: a unit-level safety key is read at the strictest of the unit's value, the agency's and the platform's,
/// not at the nearest unit's; a platform made stricter later holds the unit value too. `higher` here, no ceiling.
#[tokio::test]
async fn a_unit_level_safety_key_reads_the_strictest_not_the_nearest() {
    let Some(w) = world().await else { return };
    const JOIN: &str = "occurrence.join_window_minutes";
    w.k.set_org_unit_setting(&w.admin, JOIN, w.a, json!(10))
        .await
        .unwrap();
    w.k.set_tenant_setting(&w.admin, JOIN, json!(20))
        .await
        .unwrap();
    assert_eq!(
        w.k.setting_at(&w.admin, ConfigKey(JOIN), w.a).await,
        Ok(json!(20)),
        "A UNIT-LEVEL SAFETY READ TOOK THE NEAREST VALUE"
    );
    let stricter = Arc::new(
        w.db.kernel_on(Arc::new(FixedClock(0)), world_pack())
            .with_platform_setting(JOIN, json!(30))
            .unwrap(),
    );
    assert_eq!(
        stricter.setting_at(&w.admin, ConfigKey(JOIN), w.a).await,
        Ok(json!(30)),
        "A UNIT-LEVEL SAFETY READ SKIPPED THE PLATFORM"
    );
    w.db.drop_db().await;
}

/// rev5 #219: the settings document and the explain answer show what a read returns, and offer no bound a save would
/// refuse. A platform made stricter than the stored agency value: both show the platform's, from the platform.
#[tokio::test]
async fn the_settings_document_shows_a_safety_keys_read_and_its_platform_bound() {
    let Some(w) = world().await else { return };
    w.publish(&w.admin, &[(LATE, Some(json!(4)))]).await;
    let stricter = Arc::new(
        w.db.kernel_on(Arc::new(FixedClock(0)), world_pack())
            .with_platform_setting(LATE, json!(3))
            .unwrap(),
    );
    let doc = stricter.settings(&w.admin).await.unwrap();
    let item = doc.items.iter().find(|x| x.key == LATE).unwrap();
    assert_eq!(
        (&item.value, item.source),
        (&json!(3), crate::settings::SettingSource::Platform),
        "THE SETTINGS DOCUMENT SHOWS A SAFETY KEY'S STORED VALUE, NOT ITS READ"
    );
    assert_eq!(
        item.max,
        Some(3),
        "THE SETTINGS DOCUMENT OFFERS A BOUND WEAKER THAN THE PLATFORM"
    );
    let explain = stricter.settings_explain(&w.admin).await.unwrap();
    let x = explain.items.iter().find(|x| x.key == LATE).unwrap();
    assert_eq!(
        x.value,
        json!(3),
        "THE EXPLAIN ANSWER SHOWS A SAFETY KEY'S STORED VALUE, NOT ITS READ"
    );
    w.db.drop_db().await;
}

/// 3c pre-review: a safety read's trace lists each level once, in order (ADR 011, "Safety keys"): the agency's, the
/// pack's, then the platform's or, when the platform sets none, the default (rev1 #262); never the platform twice.
#[tokio::test]
async fn a_safety_trace_lists_each_level_once_the_default_included() {
    let Some(w) = world().await else { return };
    w.publish(&w.admin, &[(LATE, Some(json!(4)))]).await;
    let t = Targets {
        mode: Some("in_person".into()),
        org_unit: Some(w.a.to_string()),
        absent: [Dimension::Programme].into(),
        ..Targets::default()
    };
    let levels = |tr: crate::targets::Trace| tr.applied.iter().map(|a| a.level).collect::<Vec<_>>();
    let late =
        w.k.k_setting_traced(&w.admin, LATE, &t, None)
            .await
            .unwrap();
    assert_eq!(
        levels(late),
        ["tenant", "pack", "platform"],
        "A SAFETY TRACE TAKES THE DEFAULT UNDER A PLATFORM VALUE"
    );
    // A key with no pack and no platform value: the agency's and the default, the platform not listed again.
    const JOIN: &str = "occurrence.join_window_minutes";
    w.k.set_tenant_setting(&w.admin, JOIN, json!(20))
        .await
        .unwrap();
    let join =
        w.k.k_setting_traced(&w.admin, JOIN, &Targets::default(), None)
            .await
            .unwrap();
    let join = levels(join);
    assert!(
        !join.contains(&"platform"),
        "A SAFETY TRACE LISTS A LEVEL TWICE"
    );
    assert_eq!(
        join,
        ["tenant", "default"],
        "A SAFETY TRACE MISSES THE DEFAULT"
    );
    w.db.drop_db().await;
}

/// rev1 #262: the read for a record and the read without one (a timer, a derived instant) take the same values: a
/// platform value weaker than the default is the read, never the default. `higher` here: the join window's default
/// is 10, the platform's 5.
#[tokio::test]
async fn a_record_read_and_a_timer_read_agree_on_a_platform_weaker_than_the_default() {
    let Some(w) = world().await else { return };
    const JOIN: &str = "occurrence.join_window_minutes";
    let k = Arc::new(
        w.db.kernel_on(Arc::new(FixedClock(0)), world_pack())
            .with_platform_setting(JOIN, json!(5))
            .unwrap(),
    );
    let tx = k.begin(w.admin.tenant, false).await.unwrap();
    let timer = k.setting_in_str(&tx, w.admin.tenant, JOIN).await.unwrap();
    let _ = tx.commit().await;
    assert_eq!(timer, json!(5), "{timer}");
    let traced = k
        .k_setting_traced(&w.admin, JOIN, &Targets::default(), None)
        .await
        .unwrap();
    assert_eq!(
        (traced.value, traced.level),
        (json!(5), "platform"),
        "A RECORD READ AND A TIMER READ DISAGREE"
    );
    assert_eq!(
        k.setting_for(&w.admin, ConfigKey(JOIN), &Targets::default())
            .await,
        Ok(json!(5)),
        "A RECORD READ AND A TIMER READ DISAGREE"
    );
    w.db.drop_db().await;
}

/// rev1 #238: the read without a record counts the agency's own value and the pack's targeted values too, not only
/// the groups': an agency stricter than every group and the platform plans the late alert at its own value, and so
/// does a targeted pack value stricter than the rest.
#[tokio::test]
async fn the_late_alert_timer_counts_the_agency_and_a_targeted_pack_value() {
    let Some(w) = world().await else { return };
    let late_at = |k: Arc<Kernel>| {
        let (w, start) = (
            &w,
            chrono::DateTime::parse_from_rfc3339("2026-12-01T13:00:00Z")
                .unwrap()
                .to_utc(),
        );
        async move {
            let fields = Record::from([
                ("site_id".to_string(), Value::Uuid(w.a)),
                ("provider_id".to_string(), Value::Uuid(Uuid::new_v4())),
                ("beneficiary_id".to_string(), Value::Uuid(Uuid::new_v4())),
                ("title".to_string(), Value::Text("Maths".into())),
                ("starts_at".to_string(), Value::Time(start)),
                (
                    "ends_at".to_string(),
                    Value::Time(start + chrono::TimeDelta::hours(1)),
                ),
            ]);
            let rec = k.create(&w.admin, "occurrences", fields).await.unwrap();
            let Value::Uuid(id) = rec["id"] else {
                panic!("{rec:?}")
            };
            let job =
                w.db.jobs(w.admin.tenant)
                    .await
                    .into_iter()
                    .find(|j| j.record == Some(id) && j.flow == "occurrence.timer.provider_late")
                    .expect("the late alert is planned");
            (job.next_at - start).num_minutes()
        }
    };
    w.publish(
        &w.admin,
        &[
            (LATE, Some(json!(1))),
            (
                "group:distance",
                group("Distance", json!({ "mode": ["remote"] })),
            ),
            (&format!("group:distance:{LATE}"), Some(json!(2))),
        ],
    )
    .await;
    assert_eq!(
        late_at(w.k.clone()).await,
        1,
        "THE LATE ALERT TIMER SKIPPED THE AGENCY VALUE"
    );
    // A targeted pack value (remote sessions) stricter than the agency's 3 and the group's 2.
    w.publish(&w.admin, &[(LATE, Some(json!(3)))]).await;
    let targeted = Arc::new(
        w.db.kernel_on(
            Arc::new(FixedClock(0)),
            world_pack_and(&[(
                "packs/tutoring/config.yaml",
                "  test_api.roles: [test_admin]\n",
                "  test_api.roles: [test_admin]\ntargeted:\n  - { key: occurrence.late_alert_minutes, applies_when: { mode: remote }, value: 1 }\n",
            )]),
        )
        .with_platform_setting(LATE, json!(8))
        .unwrap(),
    );
    assert_eq!(
        late_at(targeted).await,
        1,
        "THE LATE ALERT TIMER SKIPPED A TARGETED PACK VALUE"
    );
    w.db.drop_db().await;
}

/// rev7 #243: the targets come from the record as stored, not from the caller's masked row. A parent reads their
/// child as a summary (programme_id reads null for them); the read for that child still sees the programme and fails
/// closed like the staff's read, instead of reading the programme as absent.
#[tokio::test]
async fn a_parent_reads_a_childs_setting_from_the_stored_record() {
    let Some(w) = world().await else { return };
    w.publish(
        &w.admin,
        &[
            (KEY, Some(json!(4))),
            (
                "group:studies",
                group("Studies", json!({ "programme": ["mentoring"] })),
            ),
            (&format!("group:studies:{KEY}"), Some(json!(9))),
        ],
    )
    .await;
    let t = w.admin.tenant.0;
    let (child, parent, id) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, actor_id, programme_id) \
         VALUES ('{t}', '{id}', '{}', 'Ada', 'L', 'learner', 'active', '{child}', '{}')",
        w.a,
        Uuid::new_v4()
    ))
    .await;
    w.db.exec(&format!(
        "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope, children) \
         VALUES ('{t}', '{}', '{parent}', '{}', 'parent', '[]', '[\"{child}\"]')",
        Uuid::new_v4(),
        w.a
    ))
    .await;
    let parent = RequestCtx::user(w.admin.tenant, ActorId(parent));
    // The parent reads the child, and reads its programme as null.
    let seen = w.k.get(&parent, "individuals", RecordId(id)).await.unwrap();
    assert_eq!(seen["programme_id"], Value::Null, "{seen:?}");
    for who in [&w.admin, &parent] {
        match w
            .k
            .setting_for_record(who, ConfigKey(KEY), "individuals", RecordId(id))
            .await
        {
            Err(PortError::Invalid(r)) => assert_eq!(
                (r.code.as_str(), &r.params["dimension"]),
                ("config.target_missing", &json!("programme")),
                "{r:?}"
            ),
            other => panic!("A MASKED FIELD WAS READ AS ABSENT: {other:?}"),
        }
    }
    w.db.drop_db().await;
}

/// The platform value is one of the values a safety read takes, not only where the pack level starts: a pack value
/// weaker than a platform made stricter later is held to the platform. On a read without a record (a timer), the
/// strictest rule alone holds it: no ceiling caps the late alert key, and no trace lists the platform there.
#[tokio::test]
async fn a_pack_value_weaker_than_the_platform_is_held_to_it() {
    let Some(w) = world().await else { return };
    // The pack's 5 minutes; the platform made stricter, 2.
    let k = Arc::new(
        w.db.kernel_on(Arc::new(FixedClock(0)), world_pack())
            .with_platform_setting(LATE, json!(2))
            .unwrap(),
    );
    let start = chrono::DateTime::parse_from_rfc3339("2026-12-01T13:00:00Z")
        .unwrap()
        .to_utc();
    let fields = Record::from([
        ("site_id".to_string(), Value::Uuid(w.a)),
        ("provider_id".to_string(), Value::Uuid(Uuid::new_v4())),
        ("beneficiary_id".to_string(), Value::Uuid(Uuid::new_v4())),
        ("title".to_string(), Value::Text("Maths".into())),
        ("starts_at".to_string(), Value::Time(start)),
        (
            "ends_at".to_string(),
            Value::Time(start + chrono::TimeDelta::hours(1)),
        ),
    ]);
    let rec = k.create(&w.admin, "occurrences", fields).await.unwrap();
    let Value::Uuid(id) = rec["id"] else {
        panic!("{rec:?}")
    };
    let job =
        w.db.jobs(w.admin.tenant)
            .await
            .into_iter()
            .find(|j| j.record == Some(id) && j.flow == "occurrence.timer.provider_late")
            .expect("the late alert is planned");
    assert_eq!(
        (job.next_at - start).num_minutes(),
        2,
        "A PACK VALUE WEAKER THAN THE PLATFORM WAS READ"
    );
    w.db.drop_db().await;
}
