//! The dry run against the shipped tutoring pack and candidates made by editing its files.
use manifest::{Manifest, Sources, tutoring, tutoring_sources};
use serde_json::{Value as Json, json};

use crate::pack_upgrade::{FORMAT, Finding, Kind, TenantChanges, dry_run};

/// The shipped pack with each `(file suffix, from, to)` edit applied once (the text must be there).
fn candidate(edits: &[(&str, &str, &str)]) -> Manifest {
    let owned: Vec<(String, String)> = tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| {
            let mut t = t.to_string();
            for (file, from, to) in edits {
                if p.ends_with(file) {
                    assert!(t.contains(from), "fixture text moved in {file}: {from}");
                    t = t.replacen(from, to, 1);
                }
            }
            (p.to_string(), t)
        })
        .collect();
    let src = Sources {
        files: owned
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    };
    Manifest::from_sources(&src).unwrap_or_else(|e| panic!("candidate does not load: {e}"))
}

fn changes(v: Json) -> TenantChanges {
    let mut v = v;
    v["format"] = json!(FORMAT);
    serde_json::from_value(v).expect("an export")
}

fn codes(f: &[Finding]) -> Vec<(&'static str, &str)> {
    f.iter()
        .map(|x| (x.kind.as_str(), x.reason.code.as_str()))
        .collect()
}

const REGISTRY: &str = "packs/core/config-registry.yaml";
const CONFIG: &str = "packs/tutoring/config.yaml";

/// The shipped registry's block of `key`, from its `- key:` line to the next one.
fn block(key: &str) -> String {
    let text = tutoring_sources()
        .files
        .iter()
        .find(|(p, _)| p.ends_with(REGISTRY))
        .map(|(_, t)| t.to_string())
        .expect("registry");
    let i = text.find(&format!("  - key: {key}\n")).expect("key");
    let j = text[i + 3..]
        .find("\n  - key: ")
        .map_or(text.len(), |j| i + 3 + j);
    text[i..j].to_string()
}

/// A tenant with a value at each level and a published overlay, all accepted by the shipped pack.
fn tenant() -> TenantChanges {
    changes(json!({
        "values": {
            "occurrence.late_alert_minutes": 30,
            "tenant.week_starts_on": "sunday",
            "automations.paused": ["session_reminder"],
        },
        "unit_values": { "unit-1": { "series.retro_edit_days": 20 } },
        "draft": { "occurrence.join_window_minutes": 40, "series.max_occurrences": null },
        "overlay": {
            "format": "screen-overlays/1",
            "nodes": [{ "page": "page.reports", "node": "write_form", "hide_fields": ["cross_curricular"] }],
        },
    }))
}

#[test]
fn the_same_pack_changes_nothing() {
    let m = tutoring();
    let f = dry_run(m, m, &tenant()).expect("an export");
    assert_eq!(codes(&f), vec![], "SAME PACK REPORTED CHANGES: {f:?}");
}

#[test]
fn a_value_the_candidate_refuses_is_reported_at_its_level() {
    let cur = tutoring();
    // late_alert_minutes: max 120 -> 20 (the tenant's 30 is out of range); join window loses tenant scope (the
    // draft's value); retro_edit_days loses org-unit scope (the unit's value).
    let late = block("occurrence.late_alert_minutes");
    let join = block("occurrence.join_window_minutes");
    let retro = block("series.retro_edit_days");
    let cand = candidate(&[
        (REGISTRY, &late, &late.replacen("max: 120", "max: 20", 1)),
        (
            REGISTRY,
            &join,
            &join.replacen("[platform, pack, tenant]", "[platform, pack]", 1),
        ),
        (
            REGISTRY,
            &retro,
            &retro.replacen(
                "[platform, pack, tenant, org_unit]",
                "[platform, pack, tenant]",
                1,
            ),
        ),
    ]);
    let f = dry_run(cur, &cand, &tenant()).expect("an export");
    let refused: Vec<(&str, &Json, &Json)> = f
        .iter()
        .filter(|x| x.kind == Kind::Refused)
        .map(|x| {
            (
                x.reason.code.as_str(),
                &x.reason.params["key"],
                &x.reason.params["level"],
            )
        })
        .collect();
    assert_eq!(
        refused,
        vec![
            (
                "upgrade.out_of_range",
                &json!("occurrence.late_alert_minutes"),
                &json!("tenant")
            ),
            (
                "upgrade.not_settable",
                &json!("series.retro_edit_days"),
                &json!("unit")
            ),
            (
                "upgrade.not_settable",
                &json!("occurrence.join_window_minutes"),
                &json!("unpublished")
            ),
        ],
        "REFUSED VALUE NOT REPORTED: {f:?}"
    );
    let late = f
        .iter()
        .find(|x| x.reason.code == "upgrade.out_of_range")
        .unwrap();
    assert_eq!(
        (&late.reason.params["min"], &late.reason.params["max"]),
        (&json!(0), &json!(20))
    );
    assert_eq!(
        f.iter()
            .find(|x| x.reason.params["level"] == "unit")
            .unwrap()
            .reason
            .params["unit"],
        "unit-1"
    );
}

#[test]
fn a_removed_or_now_secret_key_and_an_unknown_flow_are_refused() {
    let cur = tutoring();
    let cand = candidate(&[(
        REGISTRY,
        "    label: config.tenant.week_starts_on\n",
        "    label: config.tenant.week_starts_on\n    secret: true\n",
    )]);
    let t = changes(json!({
        "values": {
            "tenant.week_starts_on": "sunday",
            "no.such_key_anymore": 1,
            "automations.paused": ["no_such_flow"],
        },
    }));
    let f = dry_run(cur, &cand, &t).expect("an export");
    // Keys and flows already refused by the current pack are not the upgrade's doing: only the secret is new.
    assert!(
        f.iter()
            .all(|x| x.reason.params["key"] == "tenant.week_starts_on"),
        "AN OLD REFUSAL REPORTED AS THE UPGRADE'S: {f:?}"
    );
    assert_eq!(
        codes(&f),
        vec![("refused", "upgrade.now_secret")],
        "A KEY THAT BECAME SECRET WAS NOT REPORTED: {f:?}"
    );
}

/// A flow the tenant pauses and the candidate declares `always_runs` is reported before the upgrade.
#[test]
fn a_paused_flow_that_now_always_runs_is_reported() {
    let cur = tutoring();
    let id = "  - id: requested_cancellation\n";
    let cand = candidate(&[(
        "packs/tutoring/automations.yaml",
        id,
        &format!("{id}    always_runs: true\n"),
    )]);
    let t = changes(json!({ "values": { "automations.paused": ["requested_cancellation"] } }));
    let f = dry_run(cur, &cand, &t).expect("an export");
    assert!(
        f.iter()
            .any(|x| x.reason.params.get("cause") == Some(&json!("config.flow_always_runs"))),
        "A FLOW THAT NOW ALWAYS RUNS WAS NOT REPORTED: {f:?}"
    );
}

#[test]
fn a_refused_key_flow_or_module_set_the_current_pack_accepts_is_reported() {
    let cur = tutoring();
    let shadow = block("automations.shadow");
    let cand = candidate(&[
        // The key is gone from the registry and its screen.
        (REGISTRY, &shadow, ""),
        (
            "packs/core/config-registry.ui.yaml",
            "  automations.shadow: { group: automations, order: 20, risk: medium, help: registry.help.automations.shadow, level: advanced }\n",
            "",
        ),
        // The flow the tenant pauses is renamed.
        (
            "packs/tutoring/automations.yaml",
            "  - id: staff_report_digest\n",
            "  - id: staff_report_digest_2\n",
        ),
        (
            "packs/tutoring/automations.lock",
            "staff_report_digest 1 ",
            "staff_report_digest_2 1 ",
        ),
        // Matching now also needs roster, which the tenant's module set leaves out.
        (
            "packs/tutoring/modules/matching.yaml",
            "  modules:\n    scheduling: \"^1.0\"\n",
            "  modules:\n    scheduling: \"^1.0\"\n    roster: \"^1.0\"\n",
        ),
    ]);
    let t = changes(json!({
        "values": {
            "automations.shadow": [],
            "automations.paused": ["staff_report_digest"],
            "modules.enabled": ["scheduling", "matching"],
        },
    }));
    assert_eq!(
        dry_run(cur, cur, &t).map(|f| f.len()),
        Ok(0),
        "the current pack accepts all three"
    );
    let f = dry_run(cur, &cand, &t).expect("an export");
    let refused: Vec<(&str, &Json, &Json)> = f
        .iter()
        .filter(|x| x.kind == Kind::Refused)
        .map(|x| {
            (
                x.reason.code.as_str(),
                &x.reason.params["key"],
                x.reason.params.get("cause").unwrap_or(&Json::Null),
            )
        })
        .collect();
    for (want, wall) in [
        (
            (
                "upgrade.key_removed",
                json!("automations.shadow"),
                Json::Null,
            ),
            "A REMOVED KEY WAS NOT REPORTED",
        ),
        (
            (
                "upgrade.value_refused",
                json!("automations.paused"),
                json!("config.unknown_flow"),
            ),
            "A FLOW THE CANDIDATE LACKS WAS NOT REPORTED",
        ),
        (
            (
                "upgrade.value_refused",
                json!("modules.enabled"),
                json!("module.missing_dependency"),
            ),
            "A MODULE SET THE CANDIDATE REFUSES WAS NOT REPORTED",
        ),
    ] {
        assert!(
            refused
                .iter()
                .any(|(c, k, x)| (*c, (*k).clone(), (*x).clone()) == want),
            "{wall}: {f:?}"
        );
    }
    assert_eq!(refused.len(), 3, "{f:?}");
}

#[test]
fn a_change_of_what_a_silent_tenant_gets_is_reported() {
    let cur = tutoring();
    let late = block("occurrence.late_alert_minutes");
    let d_late = late
        .lines()
        .find(|x| x.trim_start().starts_with("default:"))
        .unwrap()
        .to_string();
    let changes_of = |cand: &Manifest, t: &TenantChanges| -> Vec<(String, Json, Json)> {
        dry_run(cur, cand, t)
            .expect("an export")
            .into_iter()
            .filter(|x| x.kind == Kind::DefaultChanged)
            .map(|x| {
                (
                    x.reason.code.clone(),
                    x.reason.params["key"].clone(),
                    x.reason.params.get("to").cloned().unwrap_or(Json::Null),
                )
            })
            .collect()
    };
    let silent = changes(json!({}));
    // The pack's own value changes (5 -> 45), and the pack switches matching off: both reach every tenant.
    // The module line is read from the shipped pack, so a module added there does not move this fixture.
    let shipped: Vec<String> =
        serde_json::from_value(tutoring().pack_config["modules.enabled"].clone())
            .expect("the pack sets modules.enabled");
    assert!(
        shipped.iter().any(|m| m == "matching"),
        "the pack no longer enables matching: {shipped:?}"
    );
    let without: Vec<String> = shipped
        .iter()
        .filter(|m| *m != "matching")
        .cloned()
        .collect();
    let line = |ms: &[String]| format!("  modules.enabled: [{}]\n", ms.join(", "));
    let cand = candidate(&[
        (
            CONFIG,
            "  occurrence.late_alert_minutes: 5\n",
            "  occurrence.late_alert_minutes: 45\n",
        ),
        (CONFIG, &line(&shipped), &line(&without)),
    ]);
    assert_eq!(
        changes_of(&cand, &silent),
        vec![
            // Registry order: the occurrence keys come before the module set.
            (
                "upgrade.default_changed".into(),
                json!("occurrence.late_alert_minutes"),
                json!(45)
            ),
            (
                "upgrade.default_changed".into(),
                json!("modules.enabled"),
                json!(without)
            ),
        ],
        "A CHANGE OF THE PACK'S OWN VALUE WAS NOT REPORTED"
    );
    // A tenant that sets the key keeps its own value: nothing to report for it.
    let sets = changes(json!({ "values": { "occurrence.late_alert_minutes": 30 } }));
    assert!(
        changes_of(&cand, &sets)
            .iter()
            .all(|(_, k, _)| k != "occurrence.late_alert_minutes"),
        "DEFAULT CHANGE REPORTED FOR A KEY THE TENANT SETS"
    );
    // The core default changes but the pack sets 5 in both versions: nothing changes for the tenant.
    let cand = candidate(&[(
        REGISTRY,
        &late,
        &late.replacen(&d_late, "    default: 7", 1),
    )]);
    assert_eq!(
        changes_of(&cand, &silent),
        vec![],
        "A CORE DEFAULT THE PACK OVERRIDES WAS REPORTED"
    );
    // A targeted value (applies_when) added by the candidate.
    let cand = candidate(&[
        (
            REGISTRY,
            "    label: config.occurrence.late_alert_minutes\n",
            "    label: config.occurrence.late_alert_minutes\n    targets: [mode]\n",
        ),
        (
            CONFIG,
            "  test_api.roles: [test_admin]\n",
            "  test_api.roles: [test_admin]\ntargeted:\n  - { key: occurrence.late_alert_minutes, applies_when: { mode: remote }, value: 3 }\n",
        ),
    ]);
    assert_eq!(
        changes_of(&cand, &silent),
        vec![(
            "upgrade.targeted_changed".into(),
            json!("occurrence.late_alert_minutes"),
            Json::Null
        )],
        "A TARGETED VALUE CHANGE WAS NOT REPORTED"
    );
}

#[test]
fn overlay_entries_the_candidate_drops_or_refuses_are_reported() {
    let cur = tutoring();
    let cand = candidate(&[
        (
            "packs/tutoring/blueprints/report_section.yaml",
            "{ name: cross_curricular, type: text, nullable: true,",
            "{ name: cross_curricular, type: text, nullable: false,",
        ),
        (
            "packs/tutoring/ui/pages/reports.yaml",
            "    - { id: reopen_form, block: form, fields: [] }\n",
            "",
        ),
        (
            "packs/tutoring/ui/overlays.yaml",
            "  - { page: page.reports, node: reopen_form, applies_when: { audience: parent }, set: { hidden: true } }\n",
            "",
        ),
    ]);
    let t = changes(json!({
        "overlay": {
            "format": "screen-overlays/1",
            "nodes": [
                { "page": "page.reports", "node": "write_form", "hide_fields": ["cross_curricular"] },
                { "page": "page.reports", "node": "reopen_form", "hidden": true },
            ],
        },
    }));
    let f = dry_run(cur, &cand, &t).expect("an export");
    assert_eq!(
        codes(&f),
        vec![
            ("overlay_refused", "upgrade.overlay_refused"),
            ("stale", "upgrade.overlay_stale")
        ],
        "OVERLAY CHANGE NOT REPORTED: {f:?}"
    );
    assert_eq!(f[0].reason.params["cause"], "ui.overlay.required_hidden");
    assert_eq!(f[1].reason.params["path"], "nodes.1.node");
}

#[test]
fn an_input_that_is_not_an_export_is_refused() {
    let m = tutoring();
    let mut t = tenant();
    t.format = "something/1".into();
    assert_eq!(dry_run(m, m, &t).unwrap_err().code, "upgrade.not_an_export");
    let t = changes(json!({ "overlay": { "format": "screen-overlays/0" } }));
    assert_eq!(dry_run(m, m, &t).unwrap_err().code, "upgrade.not_an_export");
    let bad = json!({ "format": FORMAT, "overlay": { "format": "screen-overlays/1", "nope": 1 } });
    assert!(
        serde_json::from_value::<TenantChanges>(bad).is_err(),
        "an overlay of the wrong shape was read"
    );
}

/// Groups (ADR 011) count as values: a group's value out of the candidate's range is refused at its group, and a
/// group whose key no longer takes it is reported, for a stored group and for one in the draft alike.
#[test]
fn a_groups_values_and_conditions_are_checked_against_the_candidate() {
    let label = "    label: config.booking.default_places\n";
    let targets = format!("{label}    targets: [mode, org_unit]\n");
    let blk = block("booking.default_places");
    let with = blk.replacen(label, &targets, 1);
    let cur = candidate(&[(REGISTRY, &blk, &with)]);
    let t = changes(json!({
        "groups": { "south": {
            "label": "South",
            "when": { "mode": ["in_person"] },
            "values": { "booking.default_places": 4 },
        } },
        "draft": {
            "group:north": { "label": "North", "when": { "mode": ["remote"] } },
            "group:north:booking.default_places": 30,
        },
    }));
    let f = dry_run(&cur, &cur, &t).expect("an export");
    assert_eq!(codes(&f), vec![], "SAME PACK REPORTED CHANGES: {f:?}");

    // The shipped pack's key takes no groups: both groups lose it.
    let f = dry_run(&cur, tutoring(), &t).expect("an export");
    let lost: Vec<_> = f
        .iter()
        .filter(|x| x.reason.code == "config.group_not_allowed")
        .filter_map(|x| x.reason.params.get("group"))
        .collect();
    assert_eq!(
        lost,
        vec![&json!("north"), &json!("south")],
        "A GROUP THE CANDIDATE REFUSES WAS NOT REPORTED: {f:?}"
    );

    // A lower max (25, above the default 20) refuses the draft group's 30, at its group; the stored 4 still fits.
    let lower = candidate(&[(REGISTRY, &blk, &with.replacen("max: 100", "max: 25", 1))]);
    let f = dry_run(&cur, &lower, &t).expect("an export");
    let at: Vec<_> = f
        .iter()
        .map(|x| (x.reason.params.get("level"), x.reason.params.get("group")))
        .collect();
    assert_eq!(
        at,
        vec![(Some(&json!("group")), Some(&json!("north")))],
        "A GROUP'S VALUE THE CANDIDATE REFUSES WAS NOT REPORTED: {f:?}"
    );

    // A higher min (5) refuses the stored group's 4, at its group; the draft's 30 still fits.
    let higher = candidate(&[(REGISTRY, &blk, &with.replacen("min: 1", "min: 5", 1))]);
    let f = dry_run(&cur, &higher, &t).expect("an export");
    let at: Vec<_> = f
        .iter()
        .map(|x| (x.reason.params.get("level"), x.reason.params.get("group")))
        .collect();
    assert_eq!(
        at,
        vec![(Some(&json!("group")), Some(&json!("south")))],
        "A STORED GROUP'S VALUE THE CANDIDATE REFUSES WAS NOT REPORTED: {f:?}"
    );
}

/// ADR 008 amendment of 22 Dec: a candidate whose live version narrows what a tenant may change reports the stored
/// values it no longer allows, before the upgrade: a flow it no longer lets a tenant turn off, a timing outside its
/// new range. The current pack accepts both.
#[test]
fn a_narrower_tenant_block_reports_the_stored_off_and_timing() {
    const AUTOS: &str = "packs/tutoring/automations.yaml";
    const REL: &str = "  - id: session_reminder\n    version: 2\n";
    let with = |block: &str| format!("{REL}    tenant: {block}\n");
    let cur = candidate(&[(
        AUTOS,
        REL,
        &with("{ can_turn_off: true, offset: { days: { min: -3, max: -1 } } }"),
    )]);
    let cand = candidate(&[(
        AUTOS,
        REL,
        &with("{ offset: { days: { min: -1, max: -1 } } }"),
    )]);
    let t = changes(json!({
        "values": {
            "automations.off": ["session_reminder"],
            "automations.timing": { "session_reminder": { "offset": { "days": -2 } } },
        },
    }));
    assert_eq!(
        dry_run(&cur, &cur, &t).map(|f| f.len()),
        Ok(0),
        "the current pack accepts both"
    );
    let f = dry_run(&cur, &cand, &t).expect("an export");
    let refused: Vec<(&Json, &Json)> = f
        .iter()
        .filter(|x| x.kind == Kind::Refused)
        .map(|x| {
            (
                &x.reason.params["key"],
                x.reason.params.get("cause").unwrap_or(&Json::Null),
            )
        })
        .collect();
    assert!(
        refused.contains(&(
            &json!("automations.off"),
            &json!("automations.not_optional")
        )),
        "A FLOW THE CANDIDATE NO LONGER LETS A TENANT TURN OFF WAS NOT REPORTED: {refused:?}"
    );
    assert!(
        f.iter()
            .any(|x| x.reason.params.get("key") == Some(&json!("automations.timing"))),
        "A STORED TIMING OUTSIDE THE CANDIDATE'S RANGE WAS NOT REPORTED: {f:?}"
    );
    // A timing outside the candidate's range is its own finding, with the field and the new range.
    let timing: Vec<_> = f
        .iter()
        .filter(|x| x.reason.code == "upgrade.timing_out_of_range")
        .map(|x| {
            (
                &x.reason.params["key"],
                &x.reason.params["field"],
                &x.reason.params["range"],
            )
        })
        .collect();
    assert_eq!(
        timing.len(),
        1,
        "A TIMING FINDING DOES NOT NAME ITS FIELD AND RANGE: {f:?}"
    );
    assert_eq!(
        timing[0],
        (
            &json!("automations.timing"),
            &json!("offset.days"),
            &json!("-1..-1")
        ),
        "{timing:?}"
    );
}

#[test]
fn colours_too_faint_over_the_candidates_look_are_reported() {
    let cand = candidate(&[(
        "packs/tutoring/ui/theme.yaml",
        "  ref.color.neutral.50: \"#fdf2e4\"\n",
        "  ref.color.neutral.50: \"#f6e6d0\"\n",
    )]);
    let run = |m: &Manifest, hex: &str| {
        let own = json!({ "brand.palette": { "set": { "ref.color.neutral.600": hex } } });
        dry_run(tutoring(), m, &changes(json!({ "values": own }))).expect("a run")
    };
    assert_eq!(codes(&run(tutoring(), "#6e6e6e")), vec![], "readable today");
    let refused = run(&cand, "#6e6e6e");
    assert_eq!(
        codes(&refused),
        vec![("refused", "upgrade.value_refused")],
        "AN UPGRADE HIDES colours that turn unreadable"
    );
    assert_eq!(refused[0].reason.params["cause"], "theme.contrast_low");
}
