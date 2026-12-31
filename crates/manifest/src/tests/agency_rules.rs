//! The rules an agency writes (ADR 033 decisions 14, 15 and 22): the format of a set, its limits, and how its rules
//! join the pack's.
use serde_json::{Value as J, json};

use super::tutoring_with;
use crate::Manifest;
use crate::form_rules::{FieldForm, WhenHidden};
use crate::form_rules_agency::{Why, join, parse};

mod check;
mod live;
mod prove;
mod tree;

const PUPIL: &str = "record.kind == 'learner'";

/// `more` over a rule on `field` of a person.
fn rule(id: &str, field: &str, more: J) -> J {
    let mut r = json!({ "id": id, "entity": "individual", "fields": [field] });
    for (k, v) in more.as_object().unwrap() {
        r[k] = v.clone();
    }
    r
}

/// Why each rule of `set` is no rule, by rule.
fn refused(m: &Manifest, set: J) -> Vec<(Why, String)> {
    let found = parse(m, &set).err().unwrap_or_default();
    found.into_iter().map(|r| (r.why, r.rule)).collect()
}

fn pack() -> Manifest {
    tutoring_with("packs/tutoring/blueprints/individual.yaml", "", "").unwrap()
}

#[test]
fn a_set_is_read_or_refused_by_name() {
    let m = pack();
    let one = |field: &str, more: J| json!([rule("a", field, more)]);
    let set = json!([
        rule("a", "level_id", json!({ "visible": PUPIL, "when_hidden": "clear", "note": "Asked by the town" })),
        rule("b", "reason", json!({ "command": "cancel", "required": "true", "applies_when": { "audience": ["tutor"] } })),
        rule("c", "level_id", json!({ "command": null, "read_only": "true", "place": { "page": "p", "node": "n" } })),
        { "id": "d", "entity": "individual", "place": { "page": "p" }, "visible": "false" },
    ]);
    let read = parse(&m, &set).unwrap();
    assert_eq!(read[0].when_hidden, Some(WhenHidden::Clear));
    // Written back, it reads the same.
    let again = serde_json::to_value(&read).unwrap();
    assert_eq!(parse(&m, &again).unwrap(), read);
    for (name, set) in [
        ("no list", json!({})),
        (
            "no rule",
            json!([["a", "individual", null, ["level_id"], {}, "true"]]),
        ),
        (
            "a place by a member unknown",
            json!([{ "id": "a", "entity": "individual", "place": { "page": "p", "tab": "t" }, "visible": "true" }]),
        ),
        (
            "a place that locks",
            json!([{ "id": "a", "entity": "individual", "place": { "page": "p" }, "visible": "true", "read_only": "true" }]),
        ),
        (
            "a place with a fate",
            json!([{ "id": "a", "entity": "individual", "place": { "page": "p" }, "visible": "true", "when_hidden": "keep" }]),
        ),
        (
            "a member unknown",
            one("level_id", json!({ "visible": "true", "settings": {} })),
        ),
        (
            "an id",
            json!([rule("A b", "level_id", json!({ "visible": "true" }))]),
        ),
        ("no condition", one("level_id", json!({}))),
        (
            "no field, no place",
            json!([{ "id": "a", "entity": "individual", "visible": "true" }]),
        ),
        (
            "a place asks for nothing",
            json!([{ "id": "a", "entity": "individual", "place": { "page": "p" }, "required": "true" }]),
        ),
        (
            "a fate without visible",
            one(
                "level_id",
                json!({ "required": "true", "when_hidden": "keep" }),
            ),
        ),
        (
            "a field twice",
            json!([{ "id": "a", "entity": "individual", "fields": ["level_id", "level_id"], "visible": "true" }]),
        ),
        (
            "a place of a command",
            json!([{ "id": "a", "entity": "individual", "command": "training_done", "place": { "page": "p" }, "visible": "true" }]),
        ),
        (
            "an input read-only",
            one(
                "reason",
                json!({ "command": "cancel", "read_only": "true" }),
            ),
        ),
    ] {
        let found = refused(&m, set);
        assert!(
            found.len() == 1 && found[0].0 == Why::Format,
            "AGENCY SET {name}: {found:?}"
        );
        // It names its rule, when there is one to name.
        let named = ["no list", "no rule", "an id"].contains(&name) || found[0].1 == "a";
        assert!(named, "AGENCY SET NAMES {name}: {found:?}");
    }
    // All that is wrong is said at once, by rule and field.
    let bad = json!({ "fields": ["level_id", "level_id"], "visible": "true", "command": "cancel", "read_only": "(" });
    let unread = rule(
        "b",
        "level_id",
        json!({ "visible": "true", "colour": "red" }),
    );
    let set = json!([
        rule("a", "level_id", bad),
        unread,
        rule("b", "level_id", json!({ "visible": "true" }))
    ]);
    let found = parse(&m, &set).unwrap_err();
    let found: Vec<_> = found
        .iter()
        .map(|r| (r.rule.as_str(), r.field.as_deref()))
        .collect();
    let all = [
        ("a", Some("level_id")),
        ("a", None),
        ("a", None),
        ("b", None),
        ("b", None),
    ];
    assert_eq!(found, all, "AGENCY SET ALL AT ONCE");
}

#[test]
fn a_set_past_its_limits_is_refused() {
    let m = pack();
    let many = |n: usize| {
        let rules =
            (0..n).map(|i| rule(&format!("r{i}"), "level_id", json!({ "required": PUPIL })));
        J::Array(rules.collect())
    };
    assert_eq!(refused(&m, many(50)), []);
    // It counts by entity.
    let mut two = many(51);
    two[50]["entity"] = json!("programme");
    assert_eq!(refused(&m, two), [], "AGENCY RULES BY ENTITY");
    let over = vec![(Why::Limit, "r50".to_string())];
    assert_eq!(refused(&m, many(51)), over, "AGENCY RULES MAX");
    let long = |n: usize| {
        let of = |n: usize| {
            json!([rule(
                "a",
                "level_id",
                json!({ "visible": PUPIL, "note": "x".repeat(n) })
            )])
        };
        of(n - of(0).to_string().len())
    };
    assert_eq!(refused(&m, long(65536)), []);
    let over = vec![(Why::Limit, String::new())];
    assert_eq!(refused(&m, long(65537)), over, "AGENCY RULES BYTES");
    // Before anything parses it.
    for src in [
        format!("true{}", " ".repeat(500)),
        format!("{}true{}", "(".repeat(30), ")".repeat(30)),
    ] {
        let set = json!([rule("a", "level_id", json!({ "visible": src }))]);
        assert_eq!(
            refused(&m, set),
            [(Why::Limit, "a".to_string())],
            "AGENCY CONDITION LIMIT"
        );
    }
    let twice = json!([
        rule("a", "level_id", json!({ "required": PUPIL })),
        rule("a", "support_kind", json!({ "required": PUPIL })),
    ]);
    assert_eq!(
        refused(&m, twice),
        [(Why::Format, "a".to_string())],
        "AGENCY RULES IDS"
    );
}

#[test]
fn the_agencys_part_only_narrows() {
    let s = |x: &str| Some(x.to_string());
    let pack = FieldForm {
        visible: s("pv"),
        required: s("pr"),
        read_only: s("pl"),
        when_hidden: WhenHidden::Clear,
        ..Default::default()
    };
    let own = FieldForm {
        visible: s("av"),
        required: s("ar"),
        read_only: s("al"),
        when_hidden: WhenHidden::Keep,
        ..Default::default()
    };
    // The pack asks for it and never hides it: an agency does not either.
    let asks = FieldForm {
        required: s("pr"),
        ..Default::default()
    };
    let shown = join(Some(&asks), &own, false).unwrap().visible;
    assert_eq!(shown, s("(av) || (pr)"), "JOIN ASKED AND HIDDEN");
    let both = join(Some(&pack), &own, false).unwrap();
    assert_eq!(both.visible, s("(pv) && ((av) || (pr))"), "JOIN VISIBLE");
    assert_eq!(both.required, s("(pr) || (ar)"), "JOIN REQUIRED");
    assert_eq!(both.when_hidden, WhenHidden::Clear, "JOIN FATE");
    // A field that is asked for, here or elsewhere, is locked only once it is filled.
    let part = |required: Option<&str>, read_only: &str| FieldForm {
        required: required.and_then(s),
        read_only: s(read_only),
        ..Default::default()
    };
    for (who, pack, own, asked) in [
        (
            "BY THE PACK",
            part(Some("pr"), "pl"),
            part(None, "al"),
            false,
        ),
        (
            "BY THE AGENCY",
            part(None, "pl"),
            part(Some("ar"), "al"),
            false,
        ),
        ("ELSEWHERE", part(None, "pl"), part(None, "al"), true),
    ] {
        let both = join(Some(&pack), &own, asked).unwrap();
        let locks = (
            both.read_only.as_deref(),
            both.read_only_once_filled.as_deref(),
        );
        assert_eq!(locks, (Some("pl"), Some("al")), "JOIN ASKED {who}");
        // Whoever reads the form's conditions reads that one too.
        assert!(both.exprs().any(|e| e == "al"), "JOIN CONDITIONS");
    }
    let both = join(Some(&part(None, "pl")), &part(None, "al"), false).unwrap();
    assert_eq!(both, part(None, "(pl) || (al)"), "JOIN READ ONLY");
    // Each side alone says what it says.
    let alone = part(None, "al");
    assert_eq!(join(None, &alone, false).unwrap(), alone, "JOIN OWN ALONE");
    let none = FieldForm::default();
    assert_eq!(
        join(Some(&pack), &none, true).unwrap(),
        pack,
        "JOIN PACK ALONE"
    );
    let hides = FieldForm {
        visible: s("av"),
        when_hidden: WhenHidden::Refuse,
        ..none
    };
    assert_eq!(join(None, &hides, false).unwrap(), hides, "JOIN OWN FATE");
    // No rule of the agency hides it: what the pack asks does not show it.
    let hides_nothing = FieldForm {
        visible: None,
        ..own
    };
    let both = join(Some(&pack), &hides_nothing, false).unwrap();
    assert_eq!(both.visible, s("pv"));
}

/// No text of an agency leaves its brackets, and a comment at the end of either part takes nothing in.
#[test]
fn a_condition_stays_in_its_brackets() {
    let shown = |src: &str| FieldForm {
        visible: Some(src.into()),
        ..Default::default()
    };
    let hides = shown("false");
    let m = pack();
    for src in ["true) || (true", "true)) || ((true", ""] {
        assert!(
            join(Some(&hides), &shown(src), false).is_err(),
            "JOIN LEAVES ITS BRACKETS {src}"
        );
        let set = json!([rule("a", "level_id", json!({ "visible": src }))]);
        let found = refused(&m, set);
        assert_eq!(
            found,
            [(Why::Format, "a".to_string())],
            "AGENCY CONDITION WHOLE {src}"
        );
    }
    let env = crate::cel::Env::new();
    for (pack, own) in [
        ("false", "true // why"),
        ("false // why", "true"),
        ("'//' == ''", "true"),
    ] {
        let both = join(Some(&shown(pack)), &shown(own), false).unwrap();
        let src = both.visible.unwrap();
        assert_eq!(
            crate::cel::check_bool(&src, &env),
            Ok(()),
            "JOIN COMMENT {src}"
        );
    }
}
