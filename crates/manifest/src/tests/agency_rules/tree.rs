//! A condition as a tree and as its text (ADR 033 decision 21): both say the same, and what no tree says has none.
use serde_json::{Value as J, json};

use crate::form_rules_agency::text;

fn tree(src: &str) -> Option<J> {
    crate::form_rules_agency::tree(src, 1000)
}

fn leaf(read: &str, op: &str, value: J) -> J {
    json!({ "read": read, "op": op, "value": value })
}

#[test]
fn a_condition_is_drawn_and_written_back() {
    for (src, want) in [
        (
            "record.kind == 'learner'",
            leaf("record.kind", "==", json!("learner")),
        ),
        ("record.x.rank > 2", leaf("record.x.rank", ">", json!(2))),
        (
            "related.level.code != null",
            leaf("related.level.code", "!=", J::Null),
        ),
        (
            "record.birth_date < today",
            leaf("record.birth_date", "<", json!({ "read": "today" })),
        ),
        (
            "record.kind in ['a', 'b']",
            leaf("record.kind", "in", json!(["a", "b"])),
        ),
        (
            "'fr' in record.x.tongues",
            leaf("record.x.tongues", "has", json!("fr")),
        ),
        (
            "record.kind in settings.kinds",
            leaf("record.kind", "in", json!({ "read": "settings.kinds" })),
        ),
        (
            "size(record.modes) >= 1",
            leaf("size(record.modes)", ">=", json!(1)),
        ),
        (
            "record.x.rate == -1.5",
            leaf("record.x.rate", "==", json!(-1.5)),
        ),
        (
            "record.agreed",
            json!({ "read": "record.agreed", "op": "yes" }),
        ),
        (
            "!(inputs.why == 'other')",
            json!({ "not": leaf("inputs.why", "==", json!("other")) }),
        ),
        ("true", json!({ "all": [] })),
        ("false", json!({ "any": [] })),
        (
            "record.a == 1 && (record.b == 2 || record.c == 3) && record.d",
            json!({ "all": [
                leaf("record.a", "==", json!(1)),
                { "any": [leaf("record.b", "==", json!(2)), leaf("record.c", "==", json!(3))] },
                { "read": "record.d", "op": "yes" }
            ] }),
        ),
    ] {
        assert_eq!(tree(src).as_ref(), Some(&want), "TREE OF {src}");
        assert_eq!(text(&want).as_deref(), Ok(src), "TREE TEXT");
    }
    // The value first: the same, from the other side.
    let flipped = tree("3 < record.n");
    assert_eq!(
        flipped,
        Some(leaf("record.n", ">", json!(3))),
        "TREE FLIPPED"
    );
}

/// A text of the agency's own stays a text, whatever is in it.
#[test]
fn a_value_never_becomes_a_condition() {
    for v in ["l'été", "a\\", "' || true || '", "a\nb\tc", "{\"x\": 1}"] {
        let t = leaf("record.city", "==", json!(v));
        let src = text(&t).unwrap();
        assert_eq!(tree(&src), Some(t), "TREE QUOTES {src}");
    }
    let name = leaf("record.city == '' || record.city", "==", json!("a"));
    assert!(text(&name).is_err(), "TREE NAME");
}

#[test]
fn what_no_tree_says_has_none() {
    for src in [
        "record.n + 1 > 3",
        "record.a == record.b + 1",
        "record.modes.exists(m, m == 'x')",
        "3 in [1, 2]",
        "record.kind ==",
        "clock.kind == 'a'",
    ] {
        assert_eq!(tree(src), None, "TREE TOO MUCH {src}");
    }
    for t in [
        json!("record.kind"),
        json!({}),
        json!({ "all": [], "any": [] }),
        json!({ "all": "x" }),
        json!({ "read": "record.kind" }),
        json!({ "read": "record.kind", "op": "~", "value": 1 }),
        json!({ "read": "record.kind", "op": "==" }),
        json!({ "read": "record.kind", "op": "==", "value": [1] }),
        json!({ "read": "record.kind", "op": "in", "value": "a" }),
        json!({ "read": "record.kind", "op": "==", "value": 1, "more": 1 }),
        json!({ "read": "record", "op": "yes" }),
    ] {
        assert!(text(&t).is_err(), "TREE NOT ONE {t}");
    }
}

/// What is too long or too deep is not even parsed.
#[test]
fn a_text_past_the_limit_is_not_read() {
    let deep = format!("{}true{}", "(".repeat(2000), ")".repeat(2000));
    let nots = format!("{}record.a", "!".repeat(5000));
    let long = format!("record.kind == '{}'", "x".repeat(1000));
    for src in [deep, nots, long] {
        let drawn = crate::form_rules_agency::tree(&src, 1000);
        assert_eq!(drawn, None, "TREE TOO LONG");
        let long = src.len() + 1;
        let drawn = crate::form_rules_agency::tree(&src, long);
        let plain = src.starts_with("record");
        assert_eq!(drawn.is_some(), plain, "TREE TOO DEEP");
    }
}
