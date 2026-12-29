//! An agency's rules as a write uses them (ADR 033 decision 20): joined to the pack's, a broken one left out whole.
use std::collections::BTreeSet;

use serde_json::{Value as J, json};

use super::super::{tutoring_with, tutoring_with_all};
use super::check::{LISTED, MODULE, fields, open, opened};
use super::{PUPIL, rule};
use crate::Manifest;
use crate::form_rules::{FieldForm, FormRules, WhenHidden};
use crate::form_rules_agency::{AgencyFields, Joined, Why, live, parse, read};

fn joined(m: &Manifest, set: J, fields: &AgencyFields) -> Joined {
    let b = m.blueprint("individual").unwrap();
    let set = parse(m, &set).unwrap();
    live(
        m,
        b,
        &FormRules::of(b),
        &set,
        fields,
        BTreeSet::from(["x.rank".to_string()]),
    )
}

fn form(j: &Joined, field: &str, roles: &[&str]) -> FieldForm {
    let roles = roles.iter().map(|r| r.to_string()).collect();
    let mut all = j.fields.resolve(&roles).unwrap();
    all.remove(field).unwrap_or_default()
}

fn out(j: &Joined) -> Vec<(Why, String)> {
    let each = j.left_out.iter().map(|r| (r.why, r.rule.clone()));
    each.collect()
}

#[test]
fn the_packs_rules_and_the_agencys_make_one_form() {
    let m = open();
    let set = json!([
        rule(
            "a",
            "level_id",
            json!({ "visible": PUPIL, "applies_when": { "audience": ["tutor"] } })
        ),
        rule("b", "situation_id", json!({ "visible": PUPIL })),
        rule("c", "x.rank", json!({ "read_only": "true" })),
    ]);
    let j = joined(&m, set, &fields());
    assert_eq!(out(&j), []);
    // For the role it names alone.
    assert_eq!(
        form(&j, "level_id", &["tutor"]).visible.as_deref(),
        Some(PUPIL)
    );
    assert_eq!(
        form(&j, "level_id", &["manager"]),
        FieldForm::default(),
        "AGENCY LIVE ROLE"
    );
    // What the pack asks for stays shown, so the question waits for the kind and for what the pack's condition reads.
    let shown = form(&j, "situation_id", &[]).visible.unwrap();
    assert!(
        shown.contains("settings.kinds"),
        "AGENCY LIVE JOINED {shown}"
    );
    // A field its definition asks for is locked once it holds a value.
    let rank = form(&j, "x.rank", &[]);
    assert_eq!(
        rank.read_only_once_filled.as_deref(),
        Some("true"),
        "AGENCY LIVE ASKED"
    );
    // A write of the kind decides the questions of both.
    let touched = j.fields.touched(&BTreeSet::from(["kind"]));
    for f in ["level_id", "situation_id", "employer_id"] {
        assert!(touched.contains(f), "AGENCY LIVE TOUCHED {f}: {touched:?}");
    }
}

#[test]
fn a_hidden_value_goes_as_the_pack_says_where_it_hides_too() {
    let m = open();
    let may = |f: &str, fate: &str| {
        let mut r = json!({ "visible": "record.first_name != null" });
        if !fate.is_empty() {
            r["when_hidden"] = json!(fate);
        }
        let j = joined(&m, json!([rule("a", f, r)]), &fields());
        assert_eq!(out(&j), [], "{f} {fate}");
        let named = BTreeSet::from(["first_name"]);
        j.fields.may_write(&named).contains(f)
    };
    // The agency's own word where the pack hides nothing, the pack's where it does.
    assert!(may("support_kind", "clear"), "AGENCY LIVE CLEARS");
    assert!(!may("support_kind", "keep"), "AGENCY LIVE KEEPS");
    assert!(!may("support_kind", ""), "AGENCY LIVE UNSAID KEEPS");
    assert!(may("sector_id", ""), "AGENCY LIVE THE PACK CLEARS");
    // A field that nobody hides is not one a write may clear.
    let asks = json!([rule(
        "a",
        "support_kind",
        json!({ "required": "record.first_name != null" })
    )]);
    let j = joined(&m, asks, &fields());
    let may = j.fields.may_write(&BTreeSet::from(["first_name"]));
    assert!(
        !may.contains("support_kind"),
        "AGENCY LIVE ASKED IS NOT CLEARED"
    );
}

/// The pack with people open to an agency's rules, and one more rule of its own.
fn with(more: &str) -> Manifest {
    with_on("support_kind", more)
}

fn with_on(field: &str, more: &str) -> Manifest {
    let person = "packs/tutoring/blueprints/individual.yaml";
    let to = "agency_rules: open\ntenant_fields: open\n";
    let first = "  - { id: situation, fields: [situation_id],";
    let rules = format!("  - {{ id: more, fields: [{field}], {more} }}\n{first}");
    let edits = [
        (person, "tenant_fields: open\n", to),
        (person, first, &rules),
    ];
    let m = tutoring_with_all(&edits).unwrap();
    let person = m.blueprint("individual").unwrap();
    assert!(person.form_rules.iter().any(|r| r.id == "more"));
    m
}

/// The pack hides a field from one role: its word on the value holds for everyone else too, whom only the agency hides
/// it from.
#[test]
fn a_value_the_pack_keeps_for_one_role_is_kept_for_all() {
    let m = with(
        "applies_when: { audience: tutor }, visible: \"record.kind == 'learner'\", when_hidden: keep",
    );
    for said in [None, Some("keep")] {
        let mut r = json!({ "visible": "record.first_name != null" });
        r["when_hidden"] = json!(said);
        let j = joined(&m, json!([rule("a", "support_kind", r)]), &fields());
        assert_eq!(out(&j), []);
        for who in [&["tutor"][..], &["manager"], &[]] {
            let fate = form(&j, "support_kind", who).when_hidden;
            assert_eq!(fate, WhenHidden::Keep, "AGENCY LIVE FATE BY ROLE {who:?}");
        }
    }
}

/// A lock on a field that a create needs, or that some role is asked for, waits until it is filled.
#[test]
fn a_lock_leaves_a_way_to_fill_the_field() {
    let locks = |id: &str, f: &str| rule(id, f, json!({ "read_only": "true" }));
    let m = open();
    let j = joined(
        &m,
        json!([locks("a", "first_name"), locks("b", "level_id")]),
        &fields(),
    );
    let name = form(&j, "first_name", &[]);
    assert_eq!(name.read_only, None, "AGENCY LIVE KEPT FIELD LOCKED");
    assert!(name.read_only_once_filled.is_some());
    assert!(form(&j, "level_id", &[]).read_only.is_some());

    let asked = json!({ "required": "true", "applies_when": { "audience": "tutor" } });
    let own = json!([locks("a", "support_kind"), rule("b", "support_kind", asked)]);
    let packs = with("applies_when: { audience: tutor }, required: \"true\"");
    for (m, set) in [(&m, own), (&packs, json!([locks("a", "support_kind")]))] {
        let j = joined(m, set, &fields());
        assert_eq!(out(&j), []);
        for who in ["tutor", "manager"] {
            let one = form(&j, "support_kind", &[who]);
            assert_eq!(one.read_only, None, "AGENCY LIVE LOCKED FOR {who}");
            assert!(one.read_only_once_filled.is_some());
        }
    }
}

/// A rule binds who can answer: for anyone else the pack's rules are all there is.
#[test]
fn a_rule_binds_the_fields_it_is_told_to() {
    let m = open();
    let set = json!([
        rule("a", "level_id", json!({ "visible": PUPIL })),
        rule(
            "b",
            "support_kind",
            json!({ "visible": "record.level_id != null" })
        ),
    ]);
    let j = joined(&m, set, &fields());
    assert_eq!(
        j.fields.agencys(),
        BTreeSet::from(["level_id", "support_kind"])
    );
    let some = j.fields.binding(|f| f == "level_id");
    let all = some.resolve(&BTreeSet::new()).unwrap();
    assert!(all.contains_key("level_id"));
    assert!(!all.contains_key("support_kind"), "AGENCY LIVE BINDS");
    assert!(all.contains_key("sector_id"));
    // Decided after what its condition reads.
    let at = |f: &str| j.fields.order.iter().position(|x| x == f);
    assert!(
        at("level_id") < at("support_kind"),
        "AGENCY LIVE ORDER {:?}",
        j.fields.order
    );
    // A write of the first field reads what the second one's condition does.
    let reads = json!([rule(
        "a",
        "level_id",
        json!({ "read_only": "record.modes != null" })
    )]);
    let j = joined(&m, reads, &fields());
    let touched = j.fields.touched(&BTreeSet::from(["level_id"]));
    assert!(
        touched.contains("modes"),
        "AGENCY LIVE TOUCHED READS {touched:?}"
    );
    assert!(
        !FormRules::default()
            .binding(|_| true)
            .agencys()
            .contains("level_id")
    );
    let bare = FormRules::default();
    assert!(bare.is_empty());
    let b = m.blueprint("individual").unwrap();
    let one = parse(
        &m,
        &json!([rule("a", "level_id", json!({ "visible": PUPIL }))]),
    )
    .unwrap();
    let j = live(&m, b, &bare, &one, &fields(), BTreeSet::new());
    assert!(!j.fields.is_empty(), "AGENCY LIVE NOT EMPTY");
}

/// What the pack asks for stays shown: a question of the agency waits for that condition's fields as well.
#[test]
fn a_question_waits_for_what_keeps_it_shown() {
    let m = with_on("hours_target", "required: \"record.level_id != null\"");
    let set = json!([
        rule(
            "a",
            "hours_target",
            json!({ "visible": "record.first_name != null" })
        ),
        rule("b", "level_id", json!({ "visible": PUPIL })),
    ]);
    let j = joined(&m, set, &fields());
    assert_eq!(out(&j), []);
    // Not by their names, which sort the other way.
    let at = |f: &str| j.fields.order.iter().position(|x| x == f);
    assert!(
        at("level_id") < at("hours_target"),
        "AGENCY LIVE WAITS {:?}",
        j.fields.order
    );
}

/// A question of a command: the agency's rule is beside the pack's, and a hidden input is cleared unless it says more.
#[test]
fn a_command_asks_with_the_agencys_rules() {
    let m = opened("occurrence", &[(MODULE, LISTED)]);
    let mut r = rule(
        "a",
        "reason_id",
        json!({ "visible": "inputs.detail == null" }),
    );
    r["entity"] = json!("occurrence");
    r["command"] = json!("cancel");
    let b = m.blueprint("occurrence").unwrap();
    let set = parse(&m, &json!([r])).unwrap();
    let j = live(&m, b, &FormRules::of(b), &set, &fields(), BTreeSet::new());
    let asks = j.commands.get("cancel").cloned().unwrap_or_default();
    assert_eq!(asks.len(), 1, "AGENCY LIVE COMMAND");
    assert_eq!(
        asks[0].when_hidden,
        Some(WhenHidden::Clear),
        "AGENCY LIVE INPUT CLEARS"
    );
    assert!(j.fields.agencys().is_empty());
}

/// A stored set, read whatever became of it: each rule at fault is named, the others stay.
#[test]
fn a_stored_set_is_read_rule_by_rule() {
    let m = open();
    let one = |id: &str| rule(id, "level_id", json!({ "read_only": "true" }));
    let mut odd = one("odd");
    odd["shape"] = json!("round");
    let mut gone = one("gone");
    gone["entity"] = json!("nobody");
    let read_as = |m: &Manifest, set: J| {
        let (kept, left) = read(m, &set);
        let kept: Vec<String> = kept.into_iter().map(|r| r.id).collect();
        let left: Vec<_> = left.into_iter().map(|r| (r.why, r.rule)).collect();
        (kept, left)
    };
    let alone = (
        vec!["a".to_string()],
        vec![(Why::Unknown, "gone".to_string())],
    );
    let set = json!([gone, one("a")]);
    assert_eq!(read_as(&m, set), alone, "AGENCY READ GONE ALONE");
    let set = json!([one("a"), odd, gone, one("b")]);
    let left = vec![(Why::Format, "odd".into()), (Why::Unknown, "gone".into())];
    let kept = vec!["a".to_string(), "b".into()];
    assert_eq!(read_as(&m, set), (kept, left), "AGENCY READ ONE BY ONE");
    let whole = (vec![], vec![(Why::Format, String::new())]);
    assert_eq!(read_as(&m, json!({ "a": 1 })), whole, "AGENCY READ NO LIST");

    // Past a limit that was lowered since: the rules that no longer fit, by name.
    let at = "packs/core/config-registry.yaml";
    let limit =
        "  - key: forms.agency_rules_max_bytes\n    owner: kernel\n    type: int\n    default: ";
    let less = tutoring_with(at, &format!("{limit}65536"), &format!("{limit}4096")).unwrap();
    let long = |id: &str| {
        let mut r = one(id);
        r["note"] = json!("n".repeat(1500));
        r
    };
    let set = json!([long("a"), long("b"), long("c"), one("d")]);
    let kept = vec!["a".to_string(), "b".into(), "d".into()];
    let left = vec![(Why::Limit, "c".to_string())];
    assert_eq!(
        read_as(&less, set),
        (kept, left),
        "AGENCY READ PAST A LIMIT"
    );
}

/// A rule that leans on one that is left out goes in the next pass.
#[test]
fn what_is_left_is_judged_again() {
    let m = open();
    // `both` says which of two rules holds for who is both. It goes with a loop, and then nothing does.
    let to = |r: J| json!({ "audience": r });
    let set = json!([
        rule(
            "both",
            "level_id",
            json!({ "visible": "record.support_kind != null", "applies_when": to(json!(["tutor", "manager"])) })
        ),
        rule(
            "loop",
            "support_kind",
            json!({ "visible": "record.level_id != null" })
        ),
        rule(
            "one",
            "level_id",
            json!({ "visible": "true", "applies_when": to(json!("tutor")) })
        ),
        rule(
            "two",
            "level_id",
            json!({ "visible": PUPIL, "applies_when": to(json!("manager")) })
        ),
    ]);
    let j = joined(&m, set, &fields());
    let mut whys = out(&j);
    whys.sort_by(|a, b| a.1.cmp(&b.1));
    let left = [
        (Why::Loop, "both"),
        (Why::Loop, "loop"),
        (Why::Tie, "one"),
        (Why::Tie, "two"),
    ];
    let left = left.map(|(w, r)| (w, r.to_string()));
    let loops = whys.iter().filter(|w| w.0 == Why::Loop).count();
    assert_eq!(loops, 2, "AGENCY LIVE PART OF A LOOP {whys:?}");
    assert_eq!(whys, left, "AGENCY LIVE JUDGED AGAIN");
    assert!(j.fields.agencys().is_empty());
    // Two that tie hold nobody else up.
    let set = json!([
        rule(
            "a",
            "level_id",
            json!({ "visible": "record.support_kind != null" })
        ),
        rule("b", "level_id", json!({ "visible": "true" })),
        rule(
            "c",
            "support_kind",
            json!({ "visible": "record.level_id != null" })
        ),
    ]);
    let j = joined(&m, set, &fields());
    let ties = [(Why::Tie, "a".to_string()), (Why::Tie, "b".into())];
    assert_eq!(out(&j), ties, "AGENCY LIVE COLLATERAL");
}

#[test]
fn a_rule_that_no_longer_passes_is_left_out_whole() {
    let m = open();
    let set = json!([
        rule(
            "gone",
            "x.funding",
            json!({ "visible": "record.x.old == null", "required": PUPIL })
        ),
        rule("sound", "x.funding", json!({ "read_only": PUPIL })),
        rule(
            "ring1",
            "level_id",
            json!({ "visible": "record.support_kind != null" })
        ),
        rule(
            "ring2",
            "support_kind",
            json!({ "visible": "record.level_id != null" })
        ),
        rule("tie1", "x.tongues", json!({ "required": "true" })),
        rule("tie2", "x.tongues", json!({ "required": PUPIL })),
    ]);
    let j = joined(&m, set.clone(), &fields());
    assert_eq!(
        out(&j),
        [
            (Why::Unknown, "gone".to_string()),
            (Why::Tie, "tie1".into()),
            (Why::Tie, "tie2".into()),
            (Why::Loop, "ring1".into()),
            (Why::Loop, "ring2".into()),
        ],
        "AGENCY LIVE LEFT OUT"
    );
    let funding = form(&j, "x.funding", &[]);
    assert_eq!(funding.required, None);
    assert_eq!(
        funding.read_only.as_deref(),
        Some(PUPIL),
        "AGENCY LIVE SOUND RULE KEPT"
    );
    // The pack's own are as before.
    let bare = joined(&m, json!([]), &fields());
    assert_eq!(form(&j, "sector_id", &[]), form(&bare, "sector_id", &[]));
    assert_ne!(form(&j, "sector_id", &[]), FieldForm::default());
    // No field of the agency is left: every rule on one goes, and no other.
    let set = json!([
        rule("own", "x.funding", json!({ "visible": PUPIL })),
        rule("packs", "level_id", json!({ "visible": PUPIL }))
    ]);
    let j = joined(&m, set, &AgencyFields::new());
    assert_eq!(out(&j), [(Why::Unknown, "own".to_string())]);
    assert_eq!(form(&j, "level_id", &[]).visible.as_deref(), Some(PUPIL));
}
