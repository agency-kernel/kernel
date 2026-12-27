//! Groups (tier 1, ADR 011 amendment of 26 Dec, row k-config-groups part 1): a tenant's groups and their values go
//! through drafts, publish, history and restore with its other values; every refusal is answered at once and
//! nothing is written; a unit of another tenant is never a group's unit; a key takes only the groups its
//! registry `targets:` allow; the limits hold. Part 2: a read takes the value of the groups that hold in its context,
//! names each target the key lists, and fails closed on two groups that disagree; publish refuses those.
use std::collections::BTreeMap;
use std::sync::Arc;

use kernel_api::targets::{Dimension, Targets};
use kernel_api::{ActorId, ConfigKey, PortError, RequestCtx, Settings, TenantId};
use manifest::Manifest;
use serde_json::{Value as J, json};
use uuid::Uuid;

use super::commands::pack_with;
use crate::config_versions::ConfigDraft;
use crate::testkit::TestDb;
use crate::{FixedClock, Kernel};

const REG: &str = "packs/core/config-registry.yaml";
/// The key the tests' groups set: it takes every dimension a group may name.
const KEY: &str = "booking.default_places";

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
    let m = world_pack();
    // Two sites per group at most, so the cap is reached without a big tree.
    let k = Arc::new(
        db.kernel_on(Arc::new(FixedClock(0)), m)
            .with_platform_setting("config.group_units_max", json!(2))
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

/// The pack of the world: the key takes every dimension a group may name.
fn world_pack() -> &'static Manifest {
    pack_with(&[(
        REG,
        "    label: config.booking.default_places\n",
        "    label: config.booking.default_places\n    targets: [mode, programme, audience, org_unit]\n",
    )])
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
