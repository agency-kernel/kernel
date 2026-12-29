//! What the kernel proves of an agency's rules before they are saved (ADR 033 decision 19): a condition that never
//! holds, questions that wait for each other, a field that is asked for and never shown.
use cel_interpreter::{Context, Program, Value as Cel};
use serde_json::{Value as J, json};

use super::super::tutoring_with_all;
use super::check::{LISTED, MODULE, open, opened, refused};
use super::{PUPIL, rule};
use crate::Manifest;
use crate::form_rules_agency::{Why, check, parse};

/// Is `cel` refused because nothing makes it true?
fn never(m: &Manifest, cel: &str) -> bool {
    // On the field that the fewest read, so that it tells nobody of another.
    let found = refused(
        m,
        json!([rule("a", "x.funding", json!({ "read_only": cel }))]),
    );
    assert!(found.iter().all(|f| f.0 == Why::Never), "{cel}: {found:?}");
    !found.is_empty()
}

#[test]
fn a_condition_that_never_holds_is_refused() {
    let m = open();
    // Each beside one that could just hold.
    for (no, yes) in [
        (
            "record.kind == 'learner' && record.kind == 'tutor'",
            "record.kind == 'learner' || record.kind == 'tutor'",
        ),
        (
            "record.kind == 'learner' && !(record.kind in ['learner', 'tutor'])",
            "record.kind == 'learner' && !(record.kind in ['tutor'])",
        ),
        (
            "record.x.rank > 10 && record.x.rank < 5",
            "record.x.rank > 5 && record.x.rank < 10",
        ),
        (
            "record.x.rank > 5 && record.x.rank < 6",
            "record.x.rank > 5 && record.x.rank <= 6",
        ),
        (
            "record.x.rank >= 6 && 6 > record.x.rank",
            "record.x.rank >= 6 && 6 >= record.x.rank",
        ),
        (
            "record.x.rank >= 6 && record.x.rank <= 6 && record.x.rank != 6",
            "record.x.rank >= 6 && record.x.rank <= 7 && record.x.rank != 6",
        ),
        (
            "record.x.rank == null && record.x.rank > 1",
            "record.x.rank == null || record.x.rank > 1",
        ),
        (
            "record.x.funding != 'town' && record.x.funding != 'state' && record.x.funding != null",
            "record.x.funding != 'town' && record.x.funding != 'state'",
        ),
        (
            "'ar' in record.x.tongues && !('ar' in record.x.tongues)",
            "'ar' in record.x.tongues && !('pt' in record.x.tongues)",
        ),
        (
            "'ar' in record.x.tongues && 'pt' in record.x.tongues && size(record.x.tongues) < 2",
            "'ar' in record.x.tongues && 'pt' in record.x.tongues && size(record.x.tongues) < 3",
        ),
        ("size(record.x.tongues) < 0", "size(record.x.tongues) < 1"),
        (
            "record.x.tongues == null && size(record.x.tongues) == 0",
            "record.x.tongues != null && size(record.x.tongues) == 0",
        ),
        (
            "related.situation == null && related.situation.code == 'a'",
            "related.situation == null || related.situation.code == 'a'",
        ),
        (
            "record.situation_id == null && related.situation != null",
            "record.situation_id != null && related.situation == null",
        ),
        (
            "today < '2026-01-01' && today >= '2026-01-01'",
            "today < '2026-01-02' && today >= '2026-01-01'",
        ),
        (
            "!(record.kind == 'learner' || record.kind != 'learner')",
            "!(record.kind == 'learner' && record.kind != 'tutor')",
        ),
        ("true && false", "false || true"),
        // A number with decimals has others between two whole ones.
        (
            "record.x.rate > 2.5 && record.x.rate < 1.5",
            "record.x.rate > 1 && record.x.rate < 2",
        ),
        // Whole numbers past what a decimal one tells apart.
        (
            "record.x.rank > 9007199254740993 && record.x.rank == 9007199254740993",
            "record.x.rank > 9007199254740992 && record.x.rank == 9007199254740993",
        ),
        // Null in a list, and two fields that are both empty.
        (
            "!(record.x.funding in ['town', null]) && record.x.funding == null",
            "record.x.funding in ['town', null] && record.x.funding == null",
        ),
        (
            "record.first_name == null && record.first_name != null",
            "record.first_name == record.last_name && record.first_name == null",
        ),
        (
            "record.x.since == null && record.x.since != null",
            "!(record.x.since < record.x.until) && record.x.since == null",
        ),
        (
            "'ar' in record.x.tongues && size(record.x.tongues) in [0]",
            "'ar' in record.x.tongues && 'ar' in record.x.tongues && size(record.x.tongues) in [1]",
        ),
        // What a yes/no field and a linked record's own list of values leave.
        (
            "record.share_phone != null && record.share_phone != true && record.share_phone != false",
            "record.share_phone != true && record.share_phone != null",
        ),
        (
            "related.manager.kind == 'tutor' && related.manager.kind == 'staff'",
            "related.manager.kind != 'tutor' && related.manager.kind != 'staff'",
        ),
    ] {
        assert!(never(&m, no), "AGENCY NEVER TAKEN {no}");
        assert!(!never(&m, yes), "AGENCY NEVER REFUSED {yes}");
    }
    // Meant: nobody is asked.
    for no in ["false", " (false)", "false // nobody"] {
        assert!(!never(&m, no), "AGENCY LITERAL FALSE {no}");
    }
    // Whatever the condition decides.
    for what in ["visible", "required"] {
        let no = "record.kind == 'learner' && record.kind == 'tutor'";
        let found = refused(&m, json!([rule("a", "x.funding", json!({ what: no }))]));
        let whys: Vec<_> = found.iter().map(|f| f.0).collect();
        assert_eq!(whys, [Why::Never], "AGENCY NEVER {what}");
    }
    // Two fields can always be what the comparison asks.
    assert!(!never(&m, "record.first_name == record.last_name"));
}

/// Every record of three fields an agency has, small enough to try them all.
fn records() -> Vec<J> {
    let funding = [json!(null), json!("town"), json!("state")];
    let tongues = [
        json!(null),
        json!([]),
        json!(["ar"]),
        json!(["pt"]),
        json!(["ar", "pt"]),
    ];
    // Past both ends of what the conditions compare with.
    let ranks = [None, Some(-1), Some(0), Some(1), Some(2), Some(3), Some(4)];
    let mut out = vec![];
    for f in &funding {
        for t in &tongues {
            for r in &ranks {
                out.push(json!({ "x": { "funding": f, "tongues": t, "rank": r } }));
            }
        }
    }
    out
}

/// A condition made of the numbers `next` gives.
fn made(next: &mut impl FnMut(usize) -> usize, deep: usize) -> String {
    if deep > 0 && next(4) > 0 {
        let (a, b) = (made(next, deep - 1), made(next, deep - 1));
        return match next(6) {
            0 => format!("({a} || {b})"),
            1 => format!("!({a} && {b})"),
            _ => format!("({a} && {b})"),
        };
    }
    let n = next(4);
    let op = ["<", "<=", ">", ">=", "==", "!="][next(6)];
    let code = ["town", "state"][next(2)];
    let tongue = ["ar", "pt"][next(2)];
    match next(10) {
        0..=2 => format!("record.x.rank {op} {n}"),
        3 => format!("{n} {op} record.x.rank"),
        4 => format!("size(record.x.tongues) {op} {}", n.min(1)),
        5 => format!("'{tongue}' in record.x.tongues"),
        6 => format!("!('{tongue}' in record.x.tongues)"),
        7 => format!("record.x.funding == '{code}'"),
        8 => format!("record.x.funding != '{code}'"),
        _ => format!(
            "record.x.{} != null",
            ["funding", "tongues", "rank"][n.min(2)]
        ),
    }
}

/// The proof against the engine itself, over every small record.
#[test]
fn the_proof_says_what_the_engine_does() {
    let m = open();
    let all = records();
    let mut seed = 7_u64;
    let mut next = |n: usize| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(seed >> 33).unwrap() % n
    };
    let mut refusals = 0;
    for _ in 0..600 {
        let src = made(&mut next, 3);
        let p = Program::compile(&src).unwrap();
        let said: Vec<_> = all
            .iter()
            .map(|r| {
                let mut c = Context::default();
                c.add_variable("record", r.clone()).unwrap();
                p.execute(&c).ok()
            })
            .collect();
        let no = never(&m, &src);
        // Refused: no record makes it true. Taken: one does, or one makes a part of it fail, which hides the rest from
        // this engine.
        let holds = said.contains(&Some(Cel::Bool(true)));
        assert!(!(no && holds), "AGENCY PROOF TOO MUCH {src}");
        assert!(
            no || holds || said.contains(&None),
            "AGENCY PROOF TOO LITTLE {src}"
        );
        refusals += usize::from(no);
    }
    assert!(
        refusals > 50,
        "{refusals} refused: too few to prove anything"
    );
}

#[test]
fn a_condition_with_too_many_ways_to_hold_is_refused() {
    let m = open();
    let side = |f: &str| format!("({f} == 0 || {f} == 1 || {f} == 2)");
    let of = |fields: &[&str]| {
        let cel = fields.iter().map(|f| side(f)).collect::<Vec<_>>();
        let set = json!([rule(
            "a",
            "x.funding",
            json!({ "read_only": cel.join(" && ") })
        )]);
        refused(&m, set)
    };
    // Twenty-seven ways, then eighty-one, in fewer characters than a condition may hold.
    let four = [
        "record.x.rank",
        "size(record.x.tongues)",
        "record.version",
        "size(record.modes)",
    ];
    assert_eq!(of(&four[..3]), []);
    assert_eq!(
        of(&four),
        [(Why::Limit, "a".into(), None)],
        "AGENCY TOO MANY WAYS"
    );
    // The limit is the setting's, and one of several "or" counts as well.
    let default =
        "  - key: forms.rule_alternatives_max\n    owner: kernel\n    type: int\n    default: ";
    let to = "agency_rules: open\ntenant_fields: open\n";
    let few = tutoring_with_all(&[
        (
            "packs/core/config-registry.yaml",
            &format!("{default}64"),
            &format!("{default}8"),
        ),
        (
            "packs/tutoring/blueprints/individual.yaml",
            "tenant_fields: open\n",
            to,
        ),
    ]);
    let few = few.unwrap();
    let any = |n: usize| {
        let each = (0..n)
            .map(|i| format!("record.x.rank == {i}"))
            .collect::<Vec<_>>();
        let set = json!([rule(
            "a",
            "x.funding",
            json!({ "read_only": each.join(" || ") })
        )]);
        refused(&few, set).len()
    };
    assert_eq!((any(8), any(9)), (0, 1), "AGENCY WAYS SETTING");
}

#[test]
fn questions_that_wait_for_each_other_are_refused() {
    let m = open();
    let shown = |id: &str, f: &str, cel: &str| rule(id, f, json!({ "visible": cel }));
    let at = |id: &str, f: &str| (Why::Loop, id.to_string(), Some(f.to_string()));
    // Two rules of the agency.
    let set = json!([
        shown("a", "level_id", "record.support_kind != null"),
        shown("b", "support_kind", "record.level_id != null"),
    ]);
    assert_eq!(
        refused(&m, set),
        [at("a", "level_id"), at("b", "support_kind")],
        "AGENCY LOOP OF ITS OWN"
    );
    // One of them and one of the pack: `sector` waits for the kinds of help a person gives.
    let set = json!([shown("a", "modes", "record.sector_id != null")]);
    assert_eq!(
        refused(&m, set),
        [at("a", "modes")],
        "AGENCY LOOP WITH THE PACK"
    );
    let set = json!([shown("a", "modes", "record.sector_id != null")]);
    let rules = parse(&m, &set).unwrap();
    let found = check(&m, &rules, &Default::default());
    let says = &found[0].detail;
    assert!(
        says.ends_with("in it: [\"sector\"]"),
        "AGENCY LOOP NAMES {says}"
    );
    // Its own answer.
    let set = json!([shown("a", "x.rank", "record.x.rank == null")]);
    assert_eq!(
        refused(&m, set),
        [at("a", "x.rank")],
        "AGENCY LOOP ON ITSELF"
    );
    // No loop: a chain, and a rule that asks or locks by the field's own value.
    let set = json!([
        shown("a", "x.funding", "record.x.rank == 1"),
        shown("b", "x.rank", PUPIL),
        rule(
            "c",
            "level_id",
            json!({ "read_only": "record.level_id != null" })
        ),
        rule(
            "d",
            "x.tongues",
            json!({ "required": "record.x.tongues == null" })
        ),
    ]);
    assert_eq!(refused(&m, set), []);
    // What the pack asks for stays shown, so a condition waits for that one too: the employer, asked for while no
    // other one is written.
    let set = json!([
        shown("a", "employer_id", PUPIL),
        shown("b", "employer_other", "record.employer_id != null")
    ]);
    assert_eq!(refused(&m, set).len(), 2, "AGENCY LOOP BY WHAT IS ASKED");
}

#[test]
fn the_inputs_of_a_command_are_proven_too() {
    let m = opened("occurrence", &[(MODULE, LISTED)]);
    let of = |visible: &str, required: &str| {
        let mut r = rule(
            "a",
            "reason_id",
            json!({ "visible": visible, "required": required }),
        );
        r["entity"] = json!("occurrence");
        r["command"] = json!("cancel");
        let found = refused(&m, json!([r]));
        found.into_iter().map(|(w, _, _)| w).collect::<Vec<_>>()
    };
    assert_eq!(of("inputs.detail == null", "true"), []);
    assert_eq!(
        of("inputs.detail == 'a' && inputs.detail == 'b'", "true"),
        [Why::Never]
    );
    assert_eq!(
        of("inputs.reason_id == null", "true"),
        [Why::Loop],
        "AGENCY INPUT LOOP"
    );
    assert_eq!(
        of("inputs.detail == 'a'", "inputs.detail == null"),
        [Why::Unseen],
        "AGENCY INPUT UNSEEN"
    );
}

#[test]
fn a_field_asked_for_and_never_shown_is_refused() {
    let m = open();
    let r = |id: &str, more: J| rule(id, "x.funding", more);
    let at = |id: &str| vec![(Why::Unseen, id.to_string(), Some("x.funding".to_string()))];
    let one = json!([r(
        "a",
        json!({ "visible": PUPIL, "required": "record.kind == 'tutor'" })
    )]);
    assert_eq!(refused(&m, one), at("a"), "AGENCY UNSEEN IN ONE RULE");
    // Asked always and shown at times is an ordinary rule.
    let one = json!([r("a", json!({ "visible": PUPIL, "required": "true" }))]);
    assert_eq!(refused(&m, one), []);
    // Two rules, and only for who holds both roles.
    let role = |id: &str, role: &str, what: &str, cel: &str| {
        r(
            id,
            json!({ what: cel, "applies_when": { "audience": [role] } }),
        )
    };
    let two = |cel: &str| {
        json!([
            role("a", "coordinator", "visible", PUPIL),
            role("b", "manager", "required", cel)
        ])
    };
    assert_eq!(
        refused(&m, two("record.kind == 'tutor'")),
        at("b"),
        "AGENCY UNSEEN BY TWO ROLES"
    );
    assert_eq!(refused(&m, two(PUPIL)), []);
    // The rule named binds them: not one for another role.
    let three = json!([
        role("a", "coordinator", "visible", PUPIL),
        role("b", "manager", "required", "record.kind == 'tutor'"),
        role("c", "tutor", "required", "record.kind == 'tutor'"),
    ]);
    let each = [at("b"), at("c")].concat();
    assert_eq!(refused(&m, three), each, "AGENCY UNSEEN NAMES");
    // Hidden from one role by the word itself: whoever holds it is not asked, and nobody is stopped.
    let hides = json!([
        role("a", "tutor", "visible", "false"),
        r("b", json!({ "required": PUPIL })),
    ]);
    assert_eq!(refused(&m, hides), [], "AGENCY HIDDEN IS MEANT");
    // A field that some are never asked for may be hidden when it would be.
    let unasked = json!([r("a", json!({ "visible": PUPIL, "required": "false" }))]);
    assert_eq!(refused(&m, unasked), [], "AGENCY NEVER ASKED");
    // Against the pack's own condition: it hides the sector of a tutor who gives none of the kinds of help.
    let asks = |cel: &str| json!([rule("a", "sector_id", json!({ "required": cel }))]);
    let hidden = "record.kind == 'tutor' && size(record.modes) > 0 && !('remote' in record.modes) && !('in_person' in record.modes)";
    let found = refused(&m, asks(hidden));
    assert_eq!(
        found,
        [(Why::Unseen, "a".into(), Some("sector_id".into()))],
        "AGENCY UNSEEN BY THE PACK"
    );
    assert_eq!(refused(&m, asks(PUPIL)), []);
}

/// Two conditions near the limit on one field take all that the check may try: it says no more of the next field, and
/// refuses nothing it did not prove.
#[test]
fn a_set_within_its_limits_is_soon_checked() {
    let m = open();
    let any = |what: &str, of: &dyn Fn(usize) -> String| {
        let each = (0..7)
            .map(|i| format!("{what}=={}", of(i)))
            .collect::<Vec<_>>();
        format!("({})", each.join("||"))
    };
    let days = any("today", &|i| format!("'{i}'"));
    let both = format!("{days}&&{}", any("record.version", &|i| i.to_string()));
    let heavy = format!("({both})&&({both})");
    let never = rule(
        "z",
        "x.funding",
        json!({ "visible": PUPIL, "required": "record.kind == 'tutor'" }),
    );
    let asks = |more: &str| json!({ "visible": heavy, "required": format!("{heavy}{more}") });
    // One text is read once.
    let set = json!([rule("a", "level_id", asks("")), never]);
    let found = refused(&m, set);
    assert_eq!(found.len(), 1, "AGENCY PROOF READS TWICE {found:?}");
    let set = json!([rule("a", "level_id", asks(" "))]);
    assert_eq!(refused(&m, set), [], "AGENCY UNPROVEN IS TAKEN");
    let set = json!([rule("a", "level_id", asks(" ")), never]);
    assert_eq!(refused(&m, set), [], "AGENCY PROOF WITHOUT END");
}
