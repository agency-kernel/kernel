//! What a rule of an agency may name, read and hide (ADR 033 decisions 16 and 17).
use std::collections::BTreeSet;

use serde_json::{Value as J, json};

use super::super::{tutoring_with, tutoring_with_all};
use super::{PUPIL, rule};
use crate::Manifest;
use crate::form_rules_agency::{AgencyField, AgencyFields, Why, check, parse};

const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";

/// The pack with people open to the agency's rules.
pub(super) fn open() -> Manifest {
    let to = "agency_rules: open\ntenant_fields: open\n";
    tutoring_with(PERSON, "tenant_fields: open\n", to).unwrap()
}

pub(super) fn fields() -> AgencyFields {
    let f = |code: &str, ty: &str, options: &[&str], read_by: &[&str]| AgencyField {
        code: code.into(),
        ty: ty.into(),
        options: options.iter().map(|o| o.to_string()).collect(),
        read_by: read_by.iter().map(|o| o.to_string()).collect(),
        by_person: false,
    };
    let own = vec![
        f("funding", "choice", &["town", "state"], &[]),
        f("tongues", "choices", &["ar", "pt"], &["tutor"]),
        f("rank", "int", &[], &["tutor", "manager"]),
        f("empty", "choice", &[], &["tutor", "manager"]),
        f("since", "date", &[], &[]),
        f("until", "date", &[], &[]),
        f("rate", "decimal", &[], &[]),
        f("agreed", "bool", &[], &[]),
    ];
    let report = vec![f("travel", "int", &[], &["manager"])];
    let of = [("individual", own), ("vsc_report", report)];
    of.map(|(e, f)| (e.to_string(), f)).into()
}

/// Why each rule of `set` is refused, by rule and field.
pub(super) fn refused(m: &Manifest, set: J) -> Vec<(Why, String, Option<String>)> {
    let found = match parse(m, &set) {
        Err(found) => found,
        Ok(rules) => check(m, &rules, &fields()),
    };
    let out = found.into_iter().map(|r| (r.why, r.rule, r.field));
    out.collect()
}

#[test]
fn a_set_an_agency_may_write_is_taken() {
    let m = open();
    let set = json!([
        rule("a", "level_id", json!({ "visible": PUPIL, "required": PUPIL, "note": "Asked by the town" })),
        rule("b", "support_kind", json!({ "visible": "false" })),
        rule("c", "support_kind", json!({ "visible": "true", "applies_when": { "audience": ["coordinator"] } })),
        // A field of the agency's own, on the condition of another that no more people read.
        rule("d", "x.funding", json!({ "visible": PUPIL, "read_only": "record.x.tongues != null" })),
        rule("e", "x.tongues", json!({ "required": "'ar' in record.x.tongues || record.x.rank > 2" })),
        // The pack has a rule that hides this one: its word on hidden values stands.
        rule("f", "sector_id", json!({ "visible": "related.situation != null", "when_hidden": "clear" })),
        rule("g", "situation_id", json!({ "read_only": "record.status == 'archived'" })),
        // Its other types, the record's own stamps, and a field read by all who read the one it is on.
        rule("i", "x.since", json!({ "visible": "record.x.rate > 1.5 && record.x.agreed" })),
        rule("j", "x.rate", json!({ "required": "record.x.since == null && record.updated_at < now" })),
        rule("k", "level_id", json!({ "read_only": "related.manager.updated_at < now && record.version > 1" })),
        rule("l", "time_zone", json!({ "required": "record.phone != null" })),
        rule("m", "city", json!({ "required": "record.birth_date != null" })),
        { "id": "h", "entity": "individual", "place": { "page": "page.people", "node": "chart" }, "visible": "false" },
    ]);
    assert_eq!(refused(&m, set), []);
}

#[test]
fn each_rule_an_agency_may_not_write_is_refused_by_name() {
    let m = open();
    let one = |field: &str, more: J| json!([rule("a", field, more)]);
    let hides = |cel: &str| one("level_id", json!({ "visible": cel }));
    let place = |cel: &str| json!([{ "id": "a", "entity": "individual", "place": { "page": "page.people" }, "visible": cel }]);
    let deep = format!("{}true{}", "(".repeat(30), ")".repeat(30));
    let cases: Vec<(&str, J, Why, Option<&str>)> = vec![
        // Its format, once it names something.
        (
            "a rule of the pack",
            json!([rule("sector", "level_id", json!({ "visible": "true" }))]),
            Why::Format,
            None,
        ),
        ("no CEL", hides("record.kind =="), Why::Format, None),
        ("a number for a condition", hides("1"), Why::Reads, None),
        (
            "a text for a condition",
            hides("record.kind"),
            Why::Reads,
            None,
        ),
        // Its limits, before anything parses it.
        (
            "too long",
            hides(&format!("true{}", " ".repeat(500))),
            Why::Limit,
            None,
        ),
        ("too deep", hides(&deep), Why::Limit, None),
        // What is not there.
        (
            "an entity",
            json!([{ "id": "a", "entity": "nobody", "fields": ["x"], "visible": "true" }]),
            Why::Unknown,
            None,
        ),
        (
            "not open",
            json!([{ "id": "a", "entity": "programme", "fields": ["code"], "visible": "true" }]),
            Why::NotOpen,
            None,
        ),
        (
            "a command",
            json!([rule(
                "a",
                "x",
                json!({ "command": "leave", "visible": "true" })
            )]),
            Why::Unknown,
            None,
        ),
        (
            "a field",
            one("shoe_size", json!({ "visible": "true" })),
            Why::Unknown,
            Some("shoe_size"),
        ),
        (
            "an archived field of its own",
            one("x.shoes", json!({ "visible": "true" })),
            Why::Unknown,
            Some("x.shoes"),
        ),
        (
            "a field read",
            hides("record.shoe_size == 1"),
            Why::Unknown,
            None,
        ),
        (
            "a field of its own read",
            hides("record.x.shoes == 1"),
            Why::Unknown,
            None,
        ),
        (
            "a linked field read",
            hides("related.situation.size == 1"),
            Why::Unknown,
            None,
        ),
        (
            "an option",
            hides("record.kind == 'pupil'"),
            Why::Unknown,
            None,
        ),
        (
            "an option of its own",
            one(
                "x.funding",
                json!({ "visible": "record.x.tongues == null || 'fr' in record.x.tongues" }),
            ),
            Why::Unknown,
            None,
        ),
        (
            "a role",
            one(
                "level_id",
                json!({ "visible": "true", "applies_when": { "audience": "gardener" } }),
            ),
            Why::Unknown,
            None,
        ),
        // What a rule neither asks nor reads.
        (
            "the id",
            one("id", json!({ "read_only": "true" })),
            Why::Reads,
            Some("id"),
        ),
        (
            "a file",
            one("training_certificate", json!({ "visible": "true" })),
            Why::Reads,
            Some("training_certificate"),
        ),
        (
            "a setting",
            hides("settings.kinds == null"),
            Why::Reads,
            None,
        ),
        (
            "an app's word",
            one(
                "level_id",
                json!({ "visible": "true", "applies_when": { "mode": "remote" } }),
            ),
            Why::Reads,
            None,
        ),
        (
            "another function",
            hides("record.phone.startsWith('0')"),
            Why::Reads,
            None,
        ),
        (
            "its fields whole",
            hides("record.x == null"),
            Why::Reads,
            None,
        ),
        (
            "an internal field, for all",
            hides("record.city == 'Lyon'"),
            Why::Reads,
            Some("level_id"),
        ),
        (
            "its own field, for all",
            hides("record.x.rank > 2"),
            Why::Reads,
            Some("level_id"),
        ),
        (
            "a field fewer read",
            one("x.rank", json!({ "visible": "record.x.tongues != null" })),
            Why::Reads,
            Some("x.rank"),
        ),
        (
            "an internal field, for a role",
            one("x.rank", json!({ "visible": "record.city != null" })),
            Why::Reads,
            Some("x.rank"),
        ),
        (
            "a field its person does not read",
            one("city", json!({ "visible": "record.notes != null" })),
            Why::Reads,
            Some("city"),
        ),
        (
            "a field their guardian does not read",
            one("city", json!({ "required": "record.time_zone != null" })),
            Why::Reads,
            Some("city"),
        ),
        (
            "a field who may only reach them does not read",
            one("phone", json!({ "required": "record.birth_date != null" })),
            Why::Reads,
            Some("phone"),
        ),
        (
            "a field of its own its person does not read",
            one("city", json!({ "required": "record.x.funding == 'state'" })),
            Why::Reads,
            Some("city"),
        ),
        (
            "an internal field, through its relation",
            hides("related.exit_item != null"),
            Why::Reads,
            Some("level_id"),
        ),
        (
            "a place, by an internal field",
            place("record.notes != null"),
            Why::Reads,
            None,
        ),
        (
            "a place, by a field of its own",
            place("record.x.rank > 2"),
            Why::Reads,
            None,
        ),
        (
            "an option of a choice without any",
            hides("record.x.empty == 'zzz'"),
            Why::Unknown,
            None,
        ),
        // What it would block.
        (
            "a field a create needs",
            one("first_name", json!({ "visible": PUPIL })),
            Why::Blocks,
            Some("first_name"),
        ),
        // What becomes of a value.
        (
            "against the pack's word",
            one(
                "sector_id",
                json!({ "visible": "true", "when_hidden": "refuse" }),
            ),
            Why::Fate,
            Some("sector_id"),
        ),
        (
            "two words",
            json!([
                rule(
                    "a",
                    "level_id",
                    json!({ "visible": "false", "when_hidden": "clear" })
                ),
                rule(
                    "b",
                    "level_id",
                    json!({ "visible": "true", "applies_when": { "audience": "manager" } })
                ),
            ]),
            Why::Fate,
            Some("level_id"),
        ),
        (
            "erased by role",
            one(
                "level_id",
                json!({ "visible": "false", "when_hidden": "clear", "applies_when": { "audience": "tutor" } }),
            ),
            Why::Fate,
            Some("level_id"),
        ),
        // Which one holds?
        (
            "a tie",
            json!([
                rule(
                    "a",
                    "level_id",
                    json!({ "visible": "false", "applies_when": { "audience": "manager" } })
                ),
                rule(
                    "b",
                    "level_id",
                    json!({ "visible": "true", "applies_when": { "audience": "coordinator" } })
                ),
            ]),
            Why::Tie,
            Some("level_id"),
        ),
    ];
    for (name, set, why, field) in cases {
        let found = refused(&m, set);
        let hit = found
            .iter()
            .any(|(w, _, f)| *w == why && f.as_deref() == field);
        // Each rule of a tie is named, any other fault once.
        let named = if why == Why::Tie { 2 } else { 1 };
        assert!(hit && found.len() == named, "AGENCY RULE {name}: {found:?}");
    }
}

/// A field that something else writes, one the pack locks and one it asks by role keep their value when an agency hides
/// them; one that follows another record is neither hidden nor asked.
#[test]
fn a_hidden_value_that_is_not_only_an_answer_is_kept() {
    let hidden = |m: &Manifest, field: &str, fate: &str| {
        let how = json!({ "visible": PUPIL, "when_hidden": fate });
        refused(m, json!([rule("a", field, how)]))
    };
    let fate = |f: &str| vec![(Why::Fate, "a".to_string(), Some(f.to_string()))];
    let m = open();
    assert_eq!(hidden(&m, "support_kind", "clear"), []);
    let with = |from: &str, to: &str| {
        let open = "agency_rules: open\ntenant_fields: open\n";
        let text = crate::tutoring_sources();
        let (_, old) = text.files.iter().find(|(p, _)| *p == PERSON).unwrap();
        let from_whole = old.to_string();
        let to_whole = from_whole
            .replacen("tenant_fields: open\n", open, 1)
            .replacen(from, to, 1);
        assert_ne!(
            from_whole.replacen("tenant_fields: open\n", open, 1),
            to_whole
        );
        tutoring_with(PERSON, &from_whole, &to_whole).unwrap()
    };
    let rules = "\nform_rules:\n";
    for (wall, m) in [
        (
            "PACK READ ONLY",
            with(
                rules,
                "\nform_rules:\n  - { id: p, fields: [support_kind], read_only: \"record.status == 'archived'\" }\n",
            ),
        ),
        (
            "PACK BY ROLE",
            with(
                rules,
                "\nform_rules:\n  - { id: p, fields: [support_kind], applies_when: { audience: tutor }, required: \"true\" }\n",
            ),
        ),
        (
            "PACK LOCK",
            with(
                "  - { fields: [kind], when:",
                "  - { fields: [support_kind], when: \"record.status == 'archived'\" }\n  - { fields: [kind], when:",
            ),
        ),
        (
            "COMMAND SETS",
            with(
                "    fields: [trained_on]\n",
                "    fields: [trained_on]\n    set: { support_kind: \"'collective'\" }\n",
            ),
        ),
    ] {
        assert_eq!(
            hidden(&m, "support_kind", "clear"),
            fate("support_kind"),
            "AGENCY FATE {wall}"
        );
        assert_eq!(hidden(&m, "support_kind", "keep"), [], "{wall}");
    }
}

/// What a cascade of another record writes is no answer either; a field a command requires is never hidden; one that
/// follows another record is neither hidden nor asked.
#[test]
fn a_field_that_others_decide_is_left_to_them() {
    let m = open();
    let on = |m: &Manifest, field: &str, more: J| {
        let found = refused(m, json!([rule("a", field, more)]));
        found.into_iter().map(|(w, _, _)| w).collect::<Vec<_>>()
    };
    let cleared = json!({ "visible": PUPIL, "when_hidden": "clear" });
    assert_eq!(
        on(&m, "managed_by", cleared),
        [Why::Fate],
        "AGENCY FATE CASCADE"
    );
    assert_eq!(on(&m, "managed_by", json!({ "visible": PUPIL })), []);

    let to = "agency_rules: open\nfields:\n";
    let signups = tutoring_with("packs/tutoring/blueprints/signup.yaml", "fields:\n", to).unwrap();
    let mut hides = rule("a", "track", json!({ "visible": "record.name != null" }));
    hides["entity"] = json!("signup");
    let blocks = vec![(Why::Blocks, "a".to_string(), Some("track".to_string()))];
    assert_eq!(
        refused(&signups, json!([hides])),
        blocks,
        "AGENCY BLOCKS A COMMAND"
    );

    let to = "agency_rules: open\ntenant_fields: open\nfollows:\n  - { id: team, from: manager, when: { kind: learner }, source: { kind: staff }, \
              while: \"record.status == 'active'\", fields: { city: city } }\n";
    let index =
        "indexes:\n  - { name: individuals_tenant_manager, columns: [tenant_id, managed_by] }\n";
    let edits = [
        (PERSON, "tenant_fields: open\n", to),
        (PERSON, "indexes:\n", index),
    ];
    let follows = tutoring_with_all(&edits).unwrap();
    for (wall, more) in [
        ("HIDDEN", json!({ "visible": PUPIL })),
        ("ASKED", json!({ "required": PUPIL })),
    ] {
        assert_eq!(on(&m, "city", more.clone()), [], "{wall}");
        let found = on(&follows, "city", more);
        assert_eq!(found, [Why::Reads], "AGENCY FOLLOWS {wall}");
    }
    assert_eq!(on(&follows, "city", json!({ "read_only": PUPIL })), []);
}

/// The questions of a command: cleared or refused when hidden, never kept, and never one the command cannot do without.
#[test]
fn a_rule_may_be_on_the_inputs_of_a_command() {
    let m = opened("occurrence", &[(MODULE, LISTED)]);
    let on = |input: &str, more: J| {
        let mut r = rule("a", input, more);
        r["entity"] = json!("occurrence");
        r["command"] = json!("cancel");
        let found = refused(&m, json!([r]));
        found
            .into_iter()
            .map(|(w, _, f)| (w, f.is_some()))
            .collect::<Vec<_>>()
    };
    let when = |cel: &str| json!({ "visible": cel });
    assert_eq!(
        on(
            "reason_id",
            when("inputs.detail == null && record.kind != 'x'")
        ),
        [(Why::Unknown, false)]
    );
    let by_role = json!({ "visible": "false", "when_hidden": "clear", "applies_when": { "audience": "tutor" } });
    assert_eq!(on("reason_id", by_role), []);
    assert_eq!(
        on(
            "reason_id",
            json!({ "visible": "inputs.detail == null", "required": "true" })
        ),
        []
    );
    let keeps = json!({ "visible": "false", "when_hidden": "keep" });
    assert_eq!(
        on("reason_id", keeps),
        [(Why::Fate, true)],
        "AGENCY INPUT KEPT"
    );
    assert_eq!(
        on("reason_id", json!({ "read_only": "true" })),
        [(Why::Format, false)],
        "AGENCY INPUT READ ONLY"
    );
    assert_eq!(
        on("detail", when("false")),
        [(Why::Blocks, true)],
        "AGENCY INPUT ASKED"
    );
    assert_eq!(
        on("weather", when("false")),
        [(Why::Unknown, true)],
        "AGENCY INPUT UNKNOWN"
    );
    assert_eq!(
        on("reason_id", when("inputs.reason == 'rain'")),
        [(Why::Unknown, false)],
        "AGENCY INPUT OPTION"
    );
    // One that says nothing of a hidden value clears it, like one that says so.
    let of = |id: &str, more: J| {
        let mut r = rule(id, "reason_id", more);
        r["entity"] = json!("occurrence");
        r["command"] = json!("cancel");
        r
    };
    let says = json!({ "visible": "false", "when_hidden": "clear", "applies_when": { "audience": "tutor" } });
    let both = json!([of("a", when("true")), of("b", says)]);
    assert_eq!(refused(&m, both), [], "AGENCY INPUT CLEARS");
    let mut asks = rule("a", "reason", json!({ "visible": "false" }));
    asks["entity"] = json!("vsc_report");
    asks["command"] = json!("send_back");
    let always = vec![(Why::Blocks, "a".to_string(), Some("reason".to_string()))];
    assert_eq!(
        refused(&opened("vsc_report", &[]), json!([asks])),
        always,
        "AGENCY INPUT REQUIRED"
    );
}

/// The pack with `entity` open to an agency's rules, and `more` changed in its blueprint.
pub(super) fn opened(entity: &str, more: &[(&str, &str)]) -> Manifest {
    try_open(entity, more).unwrap()
}

/// What a session and its series give a module to write, and the same with their questions listed.
pub(super) const MODULE: &str = "create: { module_only: true }\nupdate: { module_only: true }\n";
pub(super) const LISTED: &str = "create: { module_only: true, fields: [level_ids] }\nupdate:\n  fields: [classroom_id, theme_id, level_ids]\n";

/// Where a create or an update lists nothing, a field that only the kernel or a module writes would look like a question.
#[test]
fn an_entity_is_open_once_its_writes_are_listed() {
    let create = "create: { module_only: true }\n";
    let listed = "create: { module_only: true, fields: [level_ids] }\n";
    for (entity, more) in [
        ("occurrence", vec![]),
        ("occurrence", vec![(create, listed)]),
        ("event_summary", vec![]),
    ] {
        let r = try_open(entity, &more).map(|_| ());
        let e = r.expect_err("AGENCY OPEN UNLISTED").to_string();
        assert!(e.contains("each list their fields"), "{entity}: {e}");
    }
}

fn try_open(entity: &str, more: &[(&str, &str)]) -> Result<Manifest, crate::ManifestError> {
    let path = format!("packs/tutoring/blueprints/{entity}.yaml");
    let mut edits = vec![(
        path.as_str(),
        "\nfields:\n",
        "\nagency_rules: open\nfields:\n",
    )];
    edits.extend(more.iter().map(|(a, b)| (path.as_str(), *a, *b)));
    tutoring_with_all(&edits)
}

/// Every way something else than a person's answer writes a field: its value is kept.
#[test]
fn whatever_else_writes_a_field_keeps_its_value() {
    let cleared = |m: &Manifest, entity: &str, field: &str| {
        let mut r = rule(
            "a",
            field,
            json!({ "visible": "record.id == null", "when_hidden": "clear" }),
        );
        r["entity"] = json!(entity);
        let found = refused(m, json!([r]));
        found.into_iter().map(|(w, _, _)| w).collect::<Vec<_>>()
    };
    // Not one a form asks today: were it, the choice of a list would still write it.
    let asked = [(
        "fields: [list_id, code, label, labels, sort_order, needs_detail]\nupdate:\n  fields: [label,",
        "fields: [list_id, list_code, code, label, labels, sort_order, needs_detail]\nupdate:\n  fields: [list_code, label,",
    )];
    let free = opened("option_value", &asked);
    assert_eq!(
        cleared(&free, "option_value", "list_code"),
        [Why::Fate],
        "AGENCY FATE FILL"
    );
    let m = open();
    // A module's own command takes it, from a person as from a call from outside.
    let found = cleared(&m, "individual", "trained_on");
    assert_eq!(found, [Why::Fate], "AGENCY FATE MODULE COMMAND");
    // And what a module writes, a person may not have answered.
    let session = opened("occurrence", &[(MODULE, LISTED)]);
    let found = cleared(&session, "occurrence", "level_ids");
    assert_eq!(found, [Why::Fate], "AGENCY FATE MODULE WRITES");
    assert_eq!(
        cleared(&session, "occurrence", "classroom_id"),
        [Why::Fate],
        "AGENCY FATE CASCADE FIELDS"
    );
    assert_eq!(
        cleared(&session, "occurrence", "theme_id"),
        [],
        "nothing else writes it"
    );
    // Another entity's field of the same name, which that cascade does not write.
    let series = opened("series", &[(MODULE, &LISTED.replace("theme_id, ", ""))]);
    assert_eq!(
        cleared(&series, "series", "classroom_id"),
        [],
        "AGENCY FATE CASCADE ENTITY"
    );

    let site = "  - { name: site_id, type: uuid, label: field.common.site }";
    let none = "  - { name: site_id, type: uuid, nullable: true, label: field.common.site }";
    let asked = (
        "\nupdate:\n  fields: [rating_overall,",
        "\nupdate:\n  fields: [site_id, rating_overall,",
    );
    let whole = cleared(
        &opened("session_feedback", &[]),
        "session_feedback",
        "message_to_provider",
    );
    assert_eq!(whole, [Why::Fate], "AGENCY FATE LOCKED WHOLE");
    // Its lock on the whole record would keep every value.
    let lock = (
        "  - { when: \"record.status == 'complete'\", except: [correct] }",
        "  - { fields: [appreciation], when: \"record.status == 'complete'\" }",
    );
    let feedback = opened("session_feedback", &[(site, none), asked, lock]);
    assert_eq!(
        cleared(&feedback, "session_feedback", "site_id"),
        [Why::Fate],
        "AGENCY FATE COPY"
    );

    // Given by the kernel to a create that names none.
    let media = opened("media_item", &[]);
    assert_eq!(
        cleared(&media, "media_item", "sort_order"),
        [Why::Fate],
        "AGENCY FATE GOES LAST"
    );

    // Read from another field, and written by a webhook alone.
    let site = opened("site_profile", &[]);
    assert_eq!(
        cleared(&site, "site_profile", "department"),
        [Why::Fate],
        "AGENCY FATE CODED"
    );
    let made = (
        "create: { module_only: true, beside: { field: occurrence_id, roles: [manager, remote_coordinator] } }\n",
        "create: { module_only: true, fields: [occurrence_id] }\n",
    );
    let presence = opened("participation", &[made]);
    assert_eq!(
        cleared(&presence, "participation", "joined_at"),
        [Why::Reads],
        "AGENCY WRITES PRESENCE"
    );

    let zone = "  - { name: time_zone, type: text, label";
    let name = "  - { name: name, type: text, label";
    let made = [
        (
            zone,
            "  - { name: time_zone, type: text, nullable: true, label",
        ),
        (name, "  - { name: name, type: text, nullable: true, label"),
        (
            "  - { name: kind, type: text, label",
            "  - { name: kind, type: text, nullable: true, label",
        ),
        (
            "\nupdate:\n  fields: [name,",
            "\nupdate:\n  fields: [kind, name,",
        ),
        // The pack locks the zone too: that alone would keep its value.
        (
            "fields: [starts_on, time_zone], when",
            "fields: [starts_on], when",
        ),
    ];
    let period = opened("period", &made);
    assert_eq!(
        cleared(&period, "period", "time_zone"),
        [Why::Fate],
        "AGENCY FATE CASCADE COPIES"
    );
    assert_eq!(
        cleared(&period, "period", "name"),
        [Why::Fate],
        "AGENCY FATE CASCADE NAMES"
    );
    assert_eq!(
        cleared(&period, "period", "kind"),
        [Why::Fate],
        "AGENCY FATE CASCADE SETS"
    );

    let ends = |who: &str| {
        format!(
            "  - {{ relation: {who}, command: end_pair, clear: [managed_by], \
             when: \"record.status != 'archived'\", run_as: pair_end }}\n"
        )
    };
    let (gives, takes) = (ends("provider_person"), ends("beneficiary_person"));
    const PAIR: &str = "packs/tutoring/blueprints/engagement.yaml";
    let assigned = tutoring_with_all(&[
        (
            PERSON,
            "tenant_fields: open\n",
            "agency_rules: open\ntenant_fields: open\n",
        ),
        (PAIR, &gives, ""),
        (PAIR, &takes, ""),
    ]);
    let found = cleared(&assigned.unwrap(), "individual", "managed_by");
    assert_eq!(found, [Why::Fate], "AGENCY FATE CASCADE ASSIGNS");
    let names = |who: &str| {
        format!(
            "  - relation: {who}\n    on_set: [referent_id]\n    assign: {{ field: managed_by, from: referent_person, \
             when: \"record.kind == 'staff' && record.status != 'archived'\" }}\n    \
             when: \"record.status != 'archived'\"\n    run_as: pair_referent\n"
        )
    };
    let (gives, takes) = (names("provider_person"), names("beneficiary_person"));
    let to = "agency_rules: open\ntenant_fields: open\n";
    let ended = tutoring_with_all(&[
        (PERSON, "tenant_fields: open\n", to),
        (PAIR, &gives, ""),
        (PAIR, &takes, ""),
    ]);
    let found = cleared(&ended.unwrap(), "individual", "managed_by");
    assert_eq!(found, [Why::Fate], "AGENCY FATE CASCADE CLEARS");
}

/// A field no form asks, one that is fixed at creation and one a command cannot do without.
#[test]
fn a_rule_is_on_a_question_that_may_go_unasked() {
    let why = |m: &Manifest, entity: &str, field: &str, more: J| {
        let mut r = rule("a", field, more);
        r["entity"] = json!(entity);
        let found = refused(m, json!([r]));
        found.into_iter().map(|(w, _, _)| w).collect::<Vec<_>>()
    };
    let locks = json!({ "read_only": "true" });
    let hides = |fate: &str| json!({ "visible": "record.id == null", "when_hidden": fate });
    let m = open();
    let at = |field: &str, more: J| why(&m, "individual", field, more);
    assert_eq!(
        at("created_at", locks.clone()),
        [Why::Reads],
        "AGENCY WRITES THE CLOCK"
    );
    assert_eq!(
        at("email_proven_at", locks.clone()),
        [Why::Reads],
        "AGENCY WRITES UNLISTED"
    );
    let found = at("training_since", locks.clone());
    assert_eq!(found, [Why::Reads], "AGENCY WRITES FOR THE TIMER");
    assert_eq!(at("trained_on", locks.clone()), []);
    // Not nullable, with a default.
    assert_eq!(at("share_phone", hides("keep")), []);
    // What its own person alone may change is not erased nor asked by someone else's save.
    for fate in ["clear", "refuse"] {
        let found = at("share_phone", hides(fate));
        assert_eq!(found, [Why::Fate], "AGENCY FATE OWN PERSON {fate}");
    }
    let asked = at("share_phone", json!({ "required": PUPIL }));
    assert_eq!(asked, [Why::Blocks], "AGENCY ASKS OWN PERSON");
    assert_eq!(at("share_phone", locks.clone()), []);
    let session = opened("occurrence", &[(MODULE, LISTED)]);
    for f in ["status", "phase", "provider_alert", "has_report"] {
        let found = why(&session, "occurrence", f, json!({ "required": "true" }));
        assert_eq!(found, [Why::Reads], "AGENCY WRITES {f}");
    }
    let report = opened("vsc_report", &[]);
    assert_eq!(
        why(&report, "vsc_report", "hours", hides("keep")),
        [Why::Blocks],
        "AGENCY BLOCKS REQUIRES"
    );
    let subject = [
        ("    requires: [hours, activities]\n", ""),
        (
            "person_id, type: uuid,",
            "person_id, type: uuid, nullable: true,",
        ),
    ];
    let report = opened("vsc_report", &subject);
    assert_eq!(
        why(&report, "vsc_report", "person_id", hides("keep")),
        [Why::Blocks],
        "AGENCY HIDES THE SUBJECT"
    );
    assert_eq!(why(&report, "vsc_report", "hours", hides("clear")), []);
    let fixed = [
        (", fill: [{ to: list_code, pick: code }]", ""),
        (
            "fields: [list_id, code, label,",
            "fields: [list_id, list_code, code, label,",
        ),
    ];
    let values = opened("option_value", &fixed);
    assert_eq!(
        why(&values, "option_value", "list_code", hides("clear")),
        [Why::Fate],
        "AGENCY CLEARS A FIXED FIELD"
    );
    assert_eq!(why(&values, "option_value", "list_code", hides("keep")), []);
}

/// Whoever sees a form is told what its conditions read: an internal field of a linked record decides nothing, and an
/// internal field no question of a command.
#[test]
fn a_condition_tells_no_one_what_they_may_not_read() {
    let m = open();
    let far = rule(
        "a",
        "city",
        json!({ "visible": "related.manager.city != null" }),
    );
    let reads = vec![(Why::Reads, "a".to_string(), Some("city".to_string()))];
    assert_eq!(
        refused(&m, json!([far])),
        reads,
        "AGENCY READS A LINKED RECORD"
    );
    let near = rule(
        "a",
        "city",
        json!({ "visible": "record.postal_code != null" }),
    );
    assert_eq!(refused(&m, json!([near])), []);
    let inputs =
        "    inputs:\n      - { name: why, type: text, label: field.vsc_report.difficulties }\n";
    let submit = format!("    requires: [hours, activities]\n{inputs}");
    let report = opened(
        "vsc_report",
        &[("    requires: [hours, activities]\n", &submit)],
    );
    let mut asks = rule(
        "a",
        "why",
        json!({ "visible": "record.difficulties != null", "command": "hand_in" }),
    );
    asks["entity"] = json!("vsc_report");
    let reads = vec![(Why::Reads, "a".to_string(), None)];
    assert_eq!(
        refused(&report, json!([asks])),
        reads,
        "AGENCY READS FOR AN INPUT"
    );
    // Nor one of the agency's own that not everyone reads.
    let mut asks = rule(
        "a",
        "why",
        json!({ "visible": "record.x.travel > 10", "command": "hand_in" }),
    );
    asks["entity"] = json!("vsc_report");
    let reads = vec![(Why::Reads, "a".to_string(), Some("why".to_string()))];
    assert_eq!(
        refused(&report, json!([asks])),
        reads,
        "AGENCY READS ITS OWN FOR AN INPUT"
    );
}

/// A field the person answers themself is read by them: a rule on it may not read what they do not, and one on a field
/// of the staff may read it.
#[test]
fn a_field_the_person_answers_tells_them_nothing_else() {
    let m = open();
    let mut own = fields();
    let of = own.get_mut("individual").unwrap();
    of.iter_mut().find(|f| f.code == "since").unwrap().by_person = true;
    let on = |on: &str, reads: &str| {
        let set = json!([rule(
            "a",
            on,
            json!({ "visible": format!("record.{reads} != null") })
        )]);
        check(&m, &parse(&m, &set).unwrap(), &own).len()
    };
    assert_eq!(on("x.agreed", "x.rate"), 0, "both are the staff's");
    assert_eq!(
        on("x.since", "x.rate"),
        1,
        "THE PERSON IS TOLD OF A FIELD OF THE STAFF"
    );
    assert_eq!(on("x.agreed", "x.since"), 0, "the staff read it too");
}

/// An input tells its question to whoever runs the command, whatever field of the record has its name.
#[test]
fn an_input_is_no_field_of_the_same_name() {
    let none = "    requires: [hours, activities]\n";
    let input = "    inputs:\n      - { name: difficulties, type: text, label: field.vsc_report.difficulties }\n";
    let report = opened("vsc_report", &[(none, &format!("{none}{input}"))]);
    let mut asks = rule(
        "a",
        "difficulties",
        json!({ "visible": "record.x.travel > 10", "command": "hand_in" }),
    );
    asks["entity"] = json!("vsc_report");
    let reads = vec![(
        Why::Reads,
        "a".to_string(),
        Some("difficulties".to_string()),
    )];
    assert_eq!(
        refused(&report, json!([asks])),
        reads,
        "AGENCY INPUT NAMED AS A FIELD"
    );
}

/// A refusal names the rule at fault, not another one on the same field; and an id is the agency's own on the whole
/// entity, the commands' rules of the pack included.
#[test]
fn a_refusal_names_the_rule_at_fault() {
    let m = open();
    let on = |id: &str, more: J| rule(id, "level_id", more);
    let to = |role: &str| json!({ "audience": role });
    let tie = json!([
        on(
            "a",
            json!({ "visible": "false", "applies_when": to("manager") })
        ),
        on(
            "b",
            json!({ "visible": "true", "applies_when": to("coordinator") })
        ),
        on("c", json!({ "visible": "true" })),
    ]);
    let found = refused(&m, tie).into_iter().map(|(w, r, _)| (w, r));
    let found: Vec<_> = found.collect();
    let both = ["a", "b"].map(|r| (Why::Tie, r.to_string()));
    assert_eq!(found, both, "AGENCY TIE NAMES");
    let clear = |mut r: J| {
        r["when_hidden"] = json!("clear");
        r
    };
    let erases = json!([
        clear(on("a", json!({ "visible": "true" }))),
        clear(on(
            "b",
            json!({ "visible": "false", "applies_when": to("tutor") })
        )),
    ]);
    // Only a rule that hides says what becomes of the value.
    let locks = json!([
        on("a", json!({ "read_only": "record.status == 'archived'" })),
        clear(on("b", json!({ "visible": "true" }))),
    ]);
    assert_eq!(refused(&m, locks), [], "AGENCY FATE OF A LOCK");
    let by_role = vec![(Why::Fate, "b".to_string(), Some("level_id".to_string()))];
    assert_eq!(refused(&m, erases), by_role, "AGENCY ERASES NAMES");

    let none = "    requires: [hours, activities]\n";
    let more = "    inputs:\n      - { name: why, type: text, label: field.vsc_report.difficulties }\n    \
                form_rules:\n      - { id: asks_why, fields: [why], required: \"record.hours == null\" }\n";
    let report = opened("vsc_report", &[(none, &format!("{none}{more}"))]);
    let mut same = rule("asks_why", "hours", json!({ "read_only": "true" }));
    same["entity"] = json!("vsc_report");
    let taken = vec![(Why::Format, "asks_why".to_string(), None)];
    assert_eq!(
        refused(&report, json!([same])),
        taken,
        "AGENCY ID OF A COMMAND"
    );
}

/// A condition on a field of the agency's names that field, not all of them.
#[test]
fn a_condition_reads_one_field_of_the_agency() {
    let read = |src: &str| crate::form_rules::reads(&Default::default(), src);
    let of = |x: &[&str]| x.iter().map(|x| x.to_string()).collect::<BTreeSet<_>>();
    assert_eq!(
        read("record.x.rank > 2 && size(record.modes) > 0"),
        of(&["x.rank", "modes"])
    );
    assert_eq!(read("record.x == null"), of(&["x"]));
}
