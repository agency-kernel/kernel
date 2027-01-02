mod agency_rules;
mod entries;
mod pack_folders;
mod silent_texts;

use super::*;
use std::collections::{BTreeMap, BTreeSet};

use crate::targets::{AppliesWhen, Dimension, Entry, Targets, resolve};

fn tutoring_with(path: &str, from: &str, to: &str) -> Result<Manifest, ManifestError> {
    let src = tutoring_sources();
    let mut owned: Vec<(String, String)> = src
        .files
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    let f = owned
        .iter_mut()
        .find(|(p, _)| p == path)
        .unwrap_or_else(|| panic!("no file {path}"));
    assert!(f.1.contains(from), "{path} does not contain {from:?}");
    if to.starts_with("form_rules:\n") {
        f.1 = crate::form_rules::without_rules(&f.1);
    }
    f.1 = f.1.replacen(from, to, 1);
    for (_, t) in owned.iter_mut().filter(|(p, _)| p.contains("/blueprints/")) {
        *t = crate::erase::decided(t);
    }
    Manifest::from_sources(&Sources {
        files: owned
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
}

fn refused(path: &str, from: &str, to: &str, needle: &str) {
    let e = tutoring_with(path, from, to).expect_err(&format!("no refusal: {needle}"));
    assert!(
        e.to_string().contains(needle),
        "{e} does not mention {needle}"
    );
}

const OCC: &str = "packs/tutoring/blueprints/occurrence.yaml";

#[test]
fn tutoring_pack_loads() {
    let m = tutoring();
    assert_eq!(m.pack, "tutoring");
    let occ = m.blueprint("occurrence").expect("occurrence");
    assert_eq!(occ.table, "occurrences");
    // The default kind and mode (tutorial, remote) choose the variant a record created without them runs.
    let t = occ.variant_targets(|f| match f {
        "kind" => Some("tutorial"),
        "delivery_mode" => Some("remote"),
        _ => None,
    });
    let lc = occ
        .variant_for(&t)
        .expect("one variant")
        .expect("lifecycle")
        .lifecycle;
    assert!(lc.allows("planned", "in_progress", CauseName::Timer));
    assert!(!lc.allows("planned", "done", CauseName::User));
    assert!(m.key("occurrence.late_alert_minutes").is_some());
    assert_eq!(
        m.reason("series.after_period_end").map(|r| r.status),
        Some(422)
    );
    assert!(m.blueprint_for_table("reports").is_some());
}

#[test]
fn every_label_is_translated_and_used_labels_exist() {
    let m = tutoring();
    for b in &m.blueprints {
        assert!(m.labels.contains_key(&b.label), "{}", b.label);
        for f in &b.fields {
            assert!(m.labels.contains_key(&f.label), "{}", f.label);
        }
    }
    for r in &m.reasons {
        assert!(m.labels.contains_key(&r.label()), "{}", r.code);
    }
}

#[test]
fn screen_share_names_participant_roles_only() {
    let occ = tutoring()
        .blueprint("occurrence")
        .expect("occurrence")
        .clone();
    assert_eq!(
        occ.video.map(|v| v.screen_share),
        Some(vec!["provider".to_string()]),
        "the tutoring pack lets its animator share a screen"
    );
    refused(
        OCC,
        "video:\n  screen_share: [provider]\n",
        "video:\n  screen_share: [tutor]\n",
        "video.screen_share: tutor is not a participant role",
    );
}

/// ADR 035: a `source` names real fields, states and values, reads nothing internal and forms no loop.
#[test]
fn a_field_source_is_checked_at_load() {
    let path = "packs/tutoring/blueprints/learner.yaml";
    let src = tutoring_sources();
    let text = src.files.iter().find(|(p, _)| *p == path).unwrap().1;
    let plain = "  - { name: notes, type: text, nullable: true, label: field.learner.notes, rules: { max_len: 2000 } }";
    assert!(text.contains(plain), "the notes field moved");
    let copies = |fields: &[String]| {
        if !fields.iter().any(|f| f.contains("code: pick_")) {
            return String::new();
        }
        let copy = |name: &str, of: &str| {
            format!(
                "    - {{ name: {name}, of: pick_id, field: {of}, type: text, label: field.learner.notes }}\n"
            )
        };
        copy("pick_code", "code") + &copy("pick_name", "label")
    };
    let load = |fields: &[String]| {
        let t = text.replacen(plain, &fields.join("\n"), 1);
        // Two labels of `pick_id`, for `code`: a field nothing writes after the create, and one an update writes.
        let labels = "read_model:\n  labels:\n";
        assert!(t.contains(labels), "the labels moved");
        let t = t.replacen(labels, &format!("{labels}{}", copies(fields)), 1);
        let t = crate::erase::decided(&t);
        let named = |x: &str| {
            let of = |o: &str| format!("option.learner.pick_from.{o}: \"{o}\"\n");
            format!("{x}\n{}{}", of("in_person"), of("remote"))
        };
        let files = src.files.iter().map(|(p, x)| match *p {
            p if p == path => (p, t.clone()),
            p if p.starts_with("packs/tutoring/i18n/") => (p, named(x)),
            p => (p, x.to_string()),
        });
        let files: Vec<_> = files.collect();
        Manifest::from_sources(&Sources {
            files: files.iter().map(|(p, x)| (*p, x.as_str())).collect(),
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
    };
    let field = |name: &str, target: &str, source: &str| {
        format!(
            "  - {{ name: {name}, type: uuid, nullable: true, label: field.learner.notes, ref: {target}, source: {{ {source} }} }}"
        )
    };
    let with = |s: &str| load(&[plain.to_string(), field("pick_id", "ref_item", s)]);
    with("live: [active], depends: [{ on: first_name, match: cycle, or_empty: true, when_empty: any }], search: { fields: [label], min_length: 2, page_size: 20, sort: label, label: \"{label} ({code})\", labels: labels }, auto_select: true")
        .expect("a full source");
    with("depends: [{ on: $roles, match: modes, map: { manager: [remote] } }]").expect("by role");
    with("code: pick_code").expect("a code nothing writes");
    // A list as the parent: a multi-select or a list of references, compared with a field of the same sort.
    let after = |parent: &str, match_field: &str| {
        let list = format!(
            "  - {{ name: pick_from, type: json, nullable: true, label: field.learner.notes{parent} }}"
        );
        let s = format!("depends: [{{ on: pick_from, match: {match_field} }}]");
        load(&[plain.to_string(), list, field("pick_id", "ref_item", &s)])
    };
    let options = ", rules: { multiple: true, options: [in_person, remote] }";
    let ids = ", ref: ref_item, rules: { multiple: true }";
    after(options, "modes").expect("a multi-select");
    after(ids, "link_id").expect("a list of references");
    for (parent, match_field, why) in [
        (
            ", schema: text_list",
            "modes",
            "is not a text, uuid or multiple field",
        ),
        (ids, "cycle", "cycle is of another type"),
        (options, "link_id", "link_id is of another type"),
    ] {
        let e = after(parent, match_field).expect_err(why);
        assert!(e.contains(why), "LIST PARENT{parent} on {match_field}: {e}");
    }
    for (source, why) in [
        ("live: [gone]", "gone is not a state of ref_item"),
        (
            "depends: [{ on: nope, match: cycle }]",
            "is not another field",
        ),
        (
            "depends: [{ on: pick_id, match: link_id }]",
            "is not another field",
        ),
        (
            "depends: [{ on: first_name, match: nope }]",
            "nope is not a field of ref_item",
        ),
        (
            "depends: [{ on: first_name, match: main }]",
            "main is not a text, uuid",
        ),
        (
            "depends: [{ on: first_name, match: link_id }]",
            "link_id is of another type",
        ),
        (
            "depends: [{ on: site_id, match: link_id }]",
            "link_id names a ref_item",
        ),
        (
            "depends: [{ on: first_name, match: kind, or_empty: true }]",
            "kind is never empty",
        ),
        (
            "depends: [{ on: first_name, match: kind, map: { a: [colour] } }]",
            "colour is not an option of kind",
        ),
        ("depends: [{ on: $roles, match: cycle }]", "needs a map"),
        (
            "depends: [{ on: $mode, match: cycle }]",
            "is not another field",
        ),
        ("code: nope", "nope is not a label"),
        (
            "code: pick_name",
            "ref_item.label must be a text field no update or command writes",
        ),
        (
            "depends: [{ on: first_name, match: description }]",
            "description is not in the list.filter of ref_item",
        ),
        (
            "depends: [{ on: first_name, match: link_id, map: { a: [b] } }]",
            "map gives values, not ids",
        ),
        (
            "depends: [{ on: mode, match: cycle, map: { bus: [a] } }]",
            "map: bus is not an option of it",
        ),
        (
            "depends: [{ on: $roles, match: cycle, map: { manager: [a] }, when_empty: any }]",
            "when_empty is for a field",
        ),
        (
            "depends: [{ on: created_at, match: cycle }]",
            "is not a text, uuid or multiple field",
        ),
        (
            "search: { fields: [cycle] }",
            "cycle is not in the list.search",
        ),
        ("search: { sort: cycle }", "sort is not in the list.sort"),
        ("search: { page_size: 0 }", "page_size is at least 1"),
        (
            "search: { label: \"{nope}\" }",
            "label nope is not a visible field",
        ),
        (
            "search: { labels: label }",
            "labels label is not a visible field",
        ),
        (
            "live: [active], generated_by: first_name",
            "is not a nullable uuid field",
        ),
        ("generated_by: group_id", "nothing to lift without live"),
        (
            "live: [active], generated_by: group_id",
            "generated_by: needs `create: { module_only: true }`",
        ),
        ("filter: x", "unknown field"),
        ("other: nope", "nope is not a nullable free text"),
        ("other: site_id", "site_id is not a nullable free text"),
        ("other: notes", "notes is not a nullable free text"),
    ] {
        let e = with(source).expect_err(source);
        assert!(e.contains(why), "{source}: {e}");
    }
    // A list that is never null can still be empty.
    let item = "packs/tutoring/blueprints/ref_item.yaml";
    let or_empty =
        "depends: [{ on: $roles, match: modes, or_empty: true, map: { manager: [remote] } }]";
    let learner = text.replacen(
        plain,
        &[plain, &field("pick_id", "ref_item", or_empty)].join("\n"),
        1,
    );
    let files = src.files.iter().map(|(p, x)| match *p {
        p if p == path => (p, crate::erase::decided(&learner)),
        p if p == item => (
            p,
            x.replace("modes, type: json, nullable: true,", "modes, type: json,"),
        ),
        p => (p, x.to_string()),
    });
    let files: Vec<_> = files.collect();
    assert!(
        files
            .iter()
            .any(|(_, x)| x.contains("modes, type: json, label"))
    );
    Manifest::from_sources(&Sources {
        files: files.iter().map(|(p, x)| (*p, x.as_str())).collect(),
    })
    .expect("or_empty on a list that is never null");
    // Of a target whose state is not a filter, and of an internal field.
    for (target, source, why) in [
        (
            "invitation",
            "live: [draft]",
            "status is not in the list.filter of invitation",
        ),
        (
            "individual",
            "search: { label: \"{city}\" }",
            "label city is not a visible field of individual",
        ),
    ] {
        let e = load(&[plain.to_string(), field("pick_id", target, source)]).expect_err(source);
        assert!(e.contains(why), "{source}: {e}");
    }
    // Internal on the record itself, and on the target.
    let e = with("depends: [{ on: notes, match: cycle }]").expect_err("an internal parent");
    assert!(e.contains("depends on notes: is internal"), "{e}");
    let e = load(&[
        plain.to_string(),
        field(
            "pick_id",
            "individual",
            "depends: [{ on: first_name, match: city }]",
        ),
    ])
    .expect_err("an internal match");
    assert!(e.contains("city is internal"), "an internal match: {e}");
    let e = load(&[
        plain.to_string(),
        field(
            "pick_a_id",
            "ref_item",
            "depends: [{ on: pick_b_id, match: link_id }]",
        ),
        field(
            "pick_b_id",
            "ref_item",
            "depends: [{ on: pick_a_id, match: link_id }]",
        ),
    ])
    .expect_err("a loop");
    assert!(e.contains("depends on itself in a loop"), "{e}");
    let e =
        load(&[plain.replace("rules:", "source: { live: [active] }, rules:")]).expect_err("no ref");
    assert!(e.contains("source needs a reference"), "{e}");
}

/// ADR 035 decision 9: a connector suggests texts for a text field, and fills only fields a person may write.
#[test]
fn a_connector_is_checked_at_load() {
    let path = "packs/tutoring/blueprints/learner.yaml";
    let src = tutoring_sources();
    let text = src.files.iter().find(|(p, _)| *p == path).unwrap().1;
    let plain = "  - { name: notes,";
    let load = |field: &str, source: &str| {
        let label = "nullable: true, label: field.learner.notes";
        let t = text
            .replacen(
                plain,
                &format!(
                    "  - {{ name: line, {field}, {label}, source: {{ {source} }} }}\n  - {{ name: town, type: text, {label} }}\n  - {{ name: seen, type: text, {label} }}\n{plain}"
                ),
                1,
            )
            .replacen("update:\n  fields: [", "update:\n  fields: [line, town, ", 1);
        let t = crate::erase::decided(&t);
        Manifest::from_sources(&Sources {
            files: src
                .files
                .iter()
                .map(|(p, x)| (*p, if *p == path { t.as_str() } else { *x }))
                .collect(),
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
    };
    let one = "type: text";
    load(one, "connector: address").expect("alone");
    load(
        one,
        "connector: address, fill: [{ pick: town, to: town }, { pick: street, to: line }]",
    )
    .expect("with a fill, its own field among them");
    for (field, source, why) in [
        (one, "connector: elsewhere", "unknown variant"),
        (
            one,
            "connector: address, live: [active]",
            "only fill goes with it",
        ),
        ("type: int", "connector: address", "needs a free text field"),
        (
            "type: uuid, ref: ref_item",
            "connector: address",
            "needs a free text field",
        ),
        (
            one,
            "connector: address, fill: [{ pick: country, to: town }]",
            "country is not part of a suggestion",
        ),
        (
            one,
            "connector: address, fill: [{ pick: town, to: seen }]",
            "seen is locked",
        ),
        (
            one,
            "connector: address, fill: [{ pick: town, to: town }, { pick: street, to: town }]",
            "town is written twice",
        ),
    ] {
        let e = load(field, source).expect_err(source);
        assert!(e.contains(why), "{source}: {e}");
    }
}

/// `fill` (ADR 035 decision 5): each entry reads plain visible fields of the target and writes a plain nullable field of
/// the record that decides nothing, once, of the same type.
#[test]
fn a_fill_is_checked_at_load() {
    let path = "packs/tutoring/blueprints/learner.yaml";
    let src = tutoring_sources();
    let text = src.files.iter().find(|(p, _)| *p == path).unwrap().1;
    let plain = "  - { name: notes,";
    let options = "option.learner.t1.a: A\noption.learner.t1.b: B\n";
    let i18n = src
        .files
        .iter()
        .filter(|(p, _)| p.starts_with("packs/tutoring/i18n/"));
    let texts: Vec<(&str, String)> = i18n.map(|(p, x)| (*p, format!("{x}\n{options}"))).collect();
    let load = |ty: &str, fill: &str| {
        let added = format!(
            "  - {{ name: t1, type: text, nullable: true, label: field.learner.notes, rules: {{ options: [a, b] }} }}
  - {{ name: t2, type: text, nullable: true, label: field.learner.notes }}
  - {{ name: n1, type: int, nullable: true, label: field.learner.notes }}
  - {{ name: must, type: text, label: field.learner.notes }}
  - {{ name: pick_id, {ty}, nullable: true, label: field.learner.notes, ref: ref_item, source: {{ fill: [{fill}] }} }}
{plain}"
        );
        let t = crate::erase::decided(&text.replacen(plain, &added, 1));
        Manifest::from_sources(&Sources {
            files: src
                .files
                .iter()
                .map(|(p, x)| (*p, if *p == path { t.as_str() } else { *x }))
                .map(|(p, x)| match texts.iter().find(|(q, _)| *q == p) {
                    Some((_, y)) => (p, y.as_str()),
                    None => (p, x),
                })
                .collect(),
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
    };
    let one = "type: uuid";
    load(one, "{ pick: $label, to: t2 }, { pick: min_age, to: n1 }, { pick: code, map: { x: a }, else: b, to: t1 }").expect("picks");
    load(one, "{ join: [code, min_age], with: ' ', to: t2 }").expect("a join");
    load(one, "{ split: label, on: ' ', to: [t1, t2] }").expect("a split");
    for (fill, why) in [
        (
            "{ pick: nope, to: t2 }",
            "nope is not a plain field of ref_item",
        ),
        (
            "{ pick: parent_id, to: t2 }",
            "parent_id is not a plain field",
        ),
        ("{ pick: modes, to: t2 }", "modes is not a plain field"),
        (
            "{ pick: code, to: nope }",
            "nope is not a plain field of the record",
        ),
        (
            "{ pick: code, to: pick_id }",
            "pick_id is not a plain field",
        ),
        ("{ pick: code, to: must }", "must is not nullable"),
        ("{ pick: code, to: notes }", "or is internal"),
        ("{ pick: code, to: status }", "status"),
        ("{ pick: code, to: n1 }", "n1 is of another type"),
        ("{ pick: min_age, to: t2 }", "t2 is of another type"),
        (
            "{ pick: min_age, map: { '1': a }, to: t2 }",
            "min_age is not a text",
        ),
        (
            "{ pick: code, map: { x: z }, to: t1 }",
            "z is not an option of t1",
        ),
        (
            "{ pick: kind, map: { z: a }, to: t1 }",
            "z is not an option of kind",
        ),
        ("{ pick: code, else: a, to: t1 }", "else is for a map"),
        ("{ join: [code], with: ' ', to: t2 }", "join needs two"),
        (
            "{ join: [code, main], with: ' ', to: t2 }",
            "main is not a text",
        ),
        ("{ split: label, on: '', to: [t1, t2] }", "split needs"),
        ("{ split: label, on: ' ', to: [t2] }", "split needs"),
        (
            "{ pick: code, to: t2 }, { pick: label, to: t2 }",
            "t2 is written twice",
        ),
    ] {
        let e = load(one, fill).expect_err(fill);
        assert!(e.contains(why), "{fill}: {e}");
    }
    let many = "type: json, rules: { multiple: true }";
    let e = load(many, "{ pick: code, to: t2 }").expect_err("a list");
    assert!(e.contains("needs a single reference"), "{e}");
}

/// k-value-usage: a use is found on the record, across a relation, in a matcher and in another field's source; asked
/// for one value, only what holds that value.
#[test]
fn the_uses_of_a_field_and_of_a_value_are_found() {
    use crate::usage::{UsedBy, uses};
    let m = Manifest::from_sources(&crate::tutoring_sources()).unwrap();
    let of = |entity: &str, field: &str, value: Option<&str>, by: UsedBy| -> Vec<String> {
        let all = uses(&m, entity, field, value).into_iter();
        all.filter(|u| u.by == by).map(|u| u.name).collect()
    };
    let rule = "engagement: rule engagement.site_required".to_string();
    let mode = |v| of("engagement", "delivery_mode", v, UsedBy::Condition);
    assert!(mode(None).contains(&rule), "a rule: {:?}", mode(None));
    assert!(mode(Some("remote")).contains(&rule), "the value it holds");
    assert!(!mode(Some("in_person")).contains(&rule), "another value");

    let noted = "participation: rule participation.absence_note_required".to_string();
    let why = |v| of("participation", "absence_reason", v, UsedBy::Condition);
    assert!(why(Some("other")).contains(&noted), "USES: a rule's when");
    assert!(!why(Some("illness")).contains(&noted));

    let manager = "individual: rule individual.manager_not_staff".to_string();
    let kind = |v| of("individual", "kind", v, UsedBy::Condition);
    assert!(kind(Some("staff")).contains(&manager), "over a relation");
    assert!(!kind(Some("tutor")).contains(&manager));

    let matched = |v| of("availability", "kind", v, UsedBy::Matching);
    assert_eq!(matched(Some("available")).len(), 1, "a matcher");
    assert!(matched(Some("unavailable")).is_empty());

    let gender = |v| of("individual", "gender", v, UsedBy::Matching);
    assert_eq!(gender(Some("male")).len(), 1, "a compatibility rule");
    assert!(gender(Some("female")).is_empty());

    // A cascade: what it asks of the related records, the fields it copies, and the records it makes.
    let by = |entity: &str, field: &str, value: Option<&str>, name: &str| {
        of(entity, field, value, UsedBy::Automation).contains(&name.to_string())
    };
    let ended = "engagement: cascade sessions";
    assert!(by("occurrence", "kind", Some("joint"), ended), "its when");
    assert!(
        !by("engagement", "kind", None, ended),
        "of the other record"
    );
    let kept = "occurrence: cascade children";
    assert!(by("occurrence", "classroom_id", None, kept), "a field kept");
    let told = |v| {
        by(
            "individual",
            "volunteer_roles",
            v,
            "session_cancelled_volunteers",
        )
    };
    assert!(
        told(None) && told(Some("civic_service")),
        "asked of a person"
    );
    assert!(!told(Some("teacher")), "another value");
    let marked = "participation: cascade occurrence";
    assert!(by("participation", "attendance", None, marked), "on_set");
    assert!(!by("occurrence", "attendance", None, marked));
    let terms = "period: cascade terms";
    for kind in ["school_year", "term"] {
        assert!(by("period", "kind", Some(kind), terms), "{kind}");
    }
    assert!(!by("period", "kind", Some("other"), terms));
    assert!(by("period", "time_zone", None, terms), "a copied field");

    let sourced = of("ref_item", "kind", Some("level"), UsedBy::Source);
    assert!(
        sourced.contains(&"individual: level_id".into()),
        "{sourced:?}"
    );
    assert_eq!(
        of("learner", "first_name", None, UsedBy::Screen),
        ["page.learners"]
    );
    assert!(uses(&m, "ref_item", "nope", None).is_empty());

    // A form rule uses the fields it covers, and the fields and values its conditions read.
    let rule = "form_rules:\n  - { id: a, fields: [support_kind], visible: \"record.kind == 'learner'\" }\nrelations:\n";
    let path = "packs/tutoring/blueprints/individual.yaml";
    let ruled = tutoring_with(path, "relations:\n", rule).unwrap();
    let by_rule = |field: &str, value: Option<&str>| {
        let all = uses(&ruled, "individual", field, value);
        all.iter().any(|u| u.name == "individual: form rule a")
    };
    assert!(by_rule("support_kind", None), "a field a form rule covers");
    assert!(
        by_rule("kind", None) && by_rule("kind", Some("learner")),
        "a field it reads"
    );
    assert!(!by_rule("kind", Some("tutor")) && !by_rule("city", None));
    // ... and a rule on a command's inputs, what it reads of the record.
    let mut asks = Manifest::from_sources(&crate::tutoring_sources()).unwrap();
    let b = asks
        .blueprints
        .iter_mut()
        .find(|b| b.entity == "occurrence");
    let cancel = b.unwrap().commands.get_mut("cancel").unwrap();
    cancel.form_rules = serde_yaml_ng::from_str(
        "[{ id: a, fields: [detail], visible: \"record.kind == 'joint' && inputs.reason != 'x'\" }]",
    )
    .unwrap();
    let by_input = |field: &str, value: Option<&str>| {
        let all = uses(&asks, "occurrence", field, value);
        (all.iter()).any(|u| u.name == "occurrence: command cancel form rule a")
    };
    assert!(by_input("kind", Some("joint")), "a rule on an input");
    assert!(!by_input("kind", Some("single")) && !by_input("reason", None));

    // The records that hold the agency's calendar are told by a value.
    let calendar = |v| of("period", "kind", v, UsedBy::Condition);
    let this = "period: calendar".to_string();
    assert!(calendar(Some("term")).contains(&this), "the calendar");
    assert!(!calendar(Some("holiday")).contains(&this));

    // Who a message goes to counts in each form: one Party, a set, the guardians of one.
    use crate::model::{Action, RecipientSet};
    let told = |sets: Option<RecipientSet>| {
        let mut m = Manifest::from_sources(&crate::tutoring_sources()).unwrap();
        let all = &mut m.automations.automations;
        let versions = all.iter_mut().filter(|a| a.id == "session_reminder");
        for x in versions.flat_map(|a| &mut a.actions) {
            if let (Action::Notify(n), Some(set)) = (x, &sets) {
                (n.to, n.recipients) = (None, vec![set.clone()]);
            }
        }
        move |entity: &str, field: &str, value: Option<&str>| {
            let mut found = uses(&m, entity, field, value).into_iter();
            found.any(|u| u.by == UsedBy::Automation && u.name == "session_reminder")
        }
    };
    let one = |sets| told(sets)("occurrence", "beneficiary_id", None);
    assert!(one(None), "to");
    let at = || "beneficiary_id".to_string();
    assert!(one(Some(RecipientSet::Field(at()))), "a set's field");
    assert!(
        one(Some(RecipientSet::GuardiansOf(at()))),
        "whose guardians"
    );
    assert!(!one(Some(RecipientSet::Field("provider_id".into()))));
    let mut m = Manifest::from_sources(&crate::tutoring_sources()).unwrap();
    for a in &mut m.automations.automations {
        for x in &mut a.actions {
            if let (Action::Notify(n), "session_reminder") = (x, a.id.as_str()) {
                (n.to, n.recipients) = (None, vec![]);
                n.reply_to = Some(RecipientSet::Field(at()));
            }
        }
    }
    let mut replies = uses(&m, "occurrence", "beneficiary_id", None).into_iter();
    assert!(replies.any(|u| u.name == "session_reminder"), "reply_to");
    // Sets that name fields of another record: its own there, and only there.
    let from = |yaml: &str| told(Some(serde_yaml_ng::from_str(yaml).unwrap()));
    let related = from(
        "!related { entity: participation, by: occurrence_id, party: party_id, where: { role: [learner] } }",
    );
    for field in ["occurrence_id", "party_id", "role"] {
        assert!(related("participation", field, None), "{field} of the rows");
        assert!(!related("occurrence", field, None), "{field} is not here");
    }
    assert!(related("participation", "role", Some("learner")), "a role");
    assert!(!related("participation", "role", Some("tutor")), "not it");
    let through = from("!through { on: engagement_id, field: provider_id }");
    assert!(through("occurrence", "engagement_id", None), "the way");
    assert!(through("engagement", "provider_id", None), "the other's");
    assert!(!through("occurrence", "provider_id", None), "not its own");
    let staff = from("!staff { roles: [coordinator], at: site_id }");
    assert!(staff("occurrence", "site_id", None), "whose staff");
}

/// ADR 038: a pack leaves `x` to its tenants, opens only an entity with internal fields, and its definitions hold what
/// the kernel reads, fixed where a stored value depends on it.
#[test]
fn tenant_fields_are_checked_at_load() {
    const DEFS: &str = "packs/tutoring/blueprints/tenant_field.yaml";
    const SITE: &str = "packs/tutoring/blueprints/option_list.yaml";
    refused(
        SITE,
        "  - { name: description,",
        "  - { name: x, type: text, nullable: true, label: field.option_list.label }\n  - { name: description,",
        "x is kept for the fields a tenant adds",
    );
    refused(
        "packs/tutoring/blueprints/option_value.yaml",
        "    - { name: list_label, of: list_id,",
        "    - { name: x, of: list_id, label: field.option_value.list_label }\n    - { name: list_label, of: list_id,",
        "x is kept for the fields a tenant adds",
    );
    let open = "generic_api: true\ntenant_fields: open\n";
    refused(
        SITE,
        "generic_api: true\n",
        open,
        "extend needs internal fields",
    );
    for (from, to, needle) in [
        (
            "[individual, learner]",
            "[individual]",
            "exactly the entities tenants extend",
        ),
        (
            "tenant_fields: definitions\n",
            "",
            "one blueprint of definitions",
        ),
        ("date, bool, choice,", "date, choice,", "type takes exactly"),
        (
            "  fields: [label, labels, required,",
            "  fields: [type, label, labels, required,",
            "type is fixed at creation",
        ),
        (
            "  fields: [label, labels, required,",
            "  fields: [list_id, label, labels, required,",
            "list_id is fixed at creation",
        ),
        (
            "to: archived, by: [user] }",
            "to: archived, by: [user], fields: [type] }",
            "type is fixed at creation",
        ),
        (
            "to: archived, by: [user] }",
            "to: archived, by: [user], set: { type: text } }",
            "type is fixed at creation",
        ),
        (
            "[tenant_id, entity, code], unique: true",
            "[tenant_id, entity, code]",
            "a unique index",
        ),
        (
            "[tenant_id, entity, code], unique: true",
            "[tenant_id, entity, code], unique: true, where: { status: active }",
            "a unique index",
        ),
        (
            "max_len: 40, format: name }",
            "max_len: 40, format: code }",
            "code needs the name format",
        ),
        (
            "name: required, type: bool, default: false",
            "name: required, type: int, default: 0",
            "a field required of type Bool",
        ),
    ] {
        refused(DEFS, from, to, needle);
    }
    refused(
        SITE,
        "generic_api: true\n",
        "generic_api: true\ntenant_fields: definitions\n",
        "one blueprint of definitions",
    );
}

/// ADR 038 decision 9: a condition names what the format `name` takes, and no word CEL cannot read after a dot.
#[test]
fn a_name_is_one_a_condition_can_read() {
    let name = regex::Regex::new(format_pattern("name").unwrap()).unwrap();
    let ok = |s: &str| name.is_match(s) && !kept_word("name", s);
    for s in ["badge", "badge_2", "a1_b2", "inn"] {
        assert!(
            ok(s) && cel_parses(&format!("record.x.{s} == 1")).is_ok(),
            "{s}"
        );
    }
    for s in ["badge-number", "1a", "_a", "a_", "a__b", "A", ""] {
        assert!(!ok(s), "{s}");
    }
    for s in CEL_WORDS {
        assert!(!ok(s), "a word CEL keeps: {s}");
        assert!(!kept_word("code", s), "another format takes it: {s}");
    }
    assert!(
        cel_parses("record.x.in == 1").is_err(),
        "why the words are kept"
    );
}

/// A name and a postal address on one line, for people to read.
#[test]
fn a_long_line_is_one_line_of_at_most_200_characters() {
    let line = regex::Regex::new(format_pattern("long_line").unwrap()).unwrap();
    for good in ["A", "Agence <Été>, 12 rue X, 75000 Paris", &"é".repeat(200)] {
        assert!(line.is_match(good), "REFUSED: {good}");
    }
    let long = "a".repeat(201);
    for (bad, why) in [
        (long.as_str(), "TOO LONG"),
        ("a\nb", "TWO LINES"),
        ("a\u{202E}b", "TURNED AROUND"),
        (" a", "A SPACE FIRST"),
        ("", "EMPTY"),
    ] {
        assert!(!line.is_match(bad), "TAKEN: {why}");
    }
}

#[test]
fn who_else_joins_names_roles_and_options_of_the_record() {
    let occ = tutoring()
        .blueprint("occurrence")
        .expect("occurrence")
        .clone();
    let v = occ.video.expect("video");
    assert_eq!(
        v.guardians,
        vec!["beneficiary".to_string()],
        "a pupil's guardian joins"
    );
    let st = v.staff.expect("staff on meetings");
    assert_eq!(
        (st.field.as_str(), st.values.clone()),
        ("kind", vec!["meeting".to_string()])
    );
    let staff = "  staff: { field: kind, values: [meeting], roles: [referent, remote_coordinator, coordinator, manager] }\n";
    refused(
        OCC,
        "  guardians: [beneficiary]\n",
        "  guardians: [parent]\n",
        "video.guardians: parent is not a participant role",
    );
    refused(
        OCC,
        staff,
        "  staff: { field: kind, values: [party], roles: [manager] }\n",
        "video.staff.values: party is not an option of kind",
    );
    refused(
        OCC,
        staff,
        "  staff: { field: title, values: [meeting], roles: [manager] }\n",
        "video.staff.field: title is not a text field with options",
    );
    refused(
        OCC,
        staff,
        "  staff: { field: kind, values: [meeting], roles: [] }\n",
        "video.staff: values and roles may not be empty",
    );
    let seats = "  seats: { field: kind, values: [meeting] }\n";
    for (bad, why) in [
        (
            "{ field: kind, values: [party] }",
            "video.seats.values: party is not an option of kind",
        ),
        (
            "{ field: title, values: [meeting] }",
            "video.seats.field: title is not a text field with options",
        ),
        (
            "{ field: kind, values: [] }",
            "video.seats: values may not be empty",
        ),
    ] {
        refused(OCC, seats, &format!("  seats: {bad}\n"), why);
    }
}

#[test]
fn unknown_cause_is_refused() {
    let e = tutoring_with(OCC, "by: [timer]", "by: [robot]").expect_err("robot");
    assert!(e.file.contains("occurrence"), "{e}");
}

#[test]
fn missing_label_is_refused() {
    refused(
        OCC,
        "label: entity.occurrence",
        "label: entity.nope",
        "entity.nope",
    );
}

#[test]
fn bad_cel_is_refused() {
    refused(
        OCC,
        "status in ['planned', 'in_progress']",
        "status in ((",
        "timer provider_late",
    );
}

#[test]
fn undeclared_pack_key_is_refused() {
    refused(
        "packs/tutoring/config.yaml",
        "occurrence.late_alert_minutes: 5",
        "occurrence.late_alert_minutez: 5",
        "not a declared key",
    );
}

#[test]
fn pack_value_of_wrong_type_is_refused() {
    refused(
        "packs/tutoring/config.yaml",
        "occurrence.late_alert_minutes: 5",
        "occurrence.late_alert_minutes: five",
        "does not fit",
    );
}

#[test]
fn kernel_owned_field_is_refused() {
    refused(
        OCC,
        "  - { name: title, type: text, label: field.common.title }",
        "  - { name: title, type: text, label: field.common.title }\n  - { name: tenant_id, type: uuid, label: field.common.id }",
        "tenant_id",
    );
}

#[test]
fn reason_without_label_is_refused() {
    refused(
        "packs/core/reasons.yaml",
        "  - { code: record.duplicate, status: 409 }",
        "  - { code: record.duplicate, status: 409 }\n  - { code: record.brand_new, status: 409 }",
        "reason.record.brand_new",
    );
}

#[test]
fn unlisted_blueprint_is_refused() {
    refused("packs/tutoring/pack.yaml", ", report,", ",", "report");
}

const LEARNER: &str = "packs/tutoring/blueprints/learner.yaml";

#[test]
fn ref_to_unknown_entity_or_non_uuid_is_refused() {
    refused(
        LEARNER,
        "ref: cohort",
        "ref: no_such_entity",
        "ref no_such_entity",
    );
    refused(
        LEARNER,
        "label: field.learner.notes, rules",
        "label: field.learner.notes, ref: cohort, rules",
        "ref cohort must be a uuid field",
    );
}

#[test]
fn update_allow_list_refuses_lifecycle_kernel_owned_and_unknown_fields() {
    for bad in ["status", "created_at", "id", "nope"] {
        refused(
            LEARNER,
            "  fields: [site_id, first_name,",
            &format!("  fields: [{bad}, site_id, first_name,"),
            &format!("update: {bad} is unknown"),
        );
    }
}

#[test]
fn read_only_state_must_be_declared() {
    refused(
        LEARNER,
        "read_only: [archived]",
        "read_only: [gone]",
        "read_only state gone",
    );
}

// Command inputs, guards, locks, relations and `set` (planning step 3a): every expression is type-checked against
// the blueprint, its inputs and its relations when the pack loads, and every reason is a declared 409.

const REPORT: &str = "packs/tutoring/blueprints/report.yaml";
const SCHEDULING: &str = "packs/tutoring/modules/scheduling.yaml";
const GUARD: &str = "{ require: \"now < record.ends_at\", refused: occurrence.already_ended }";

#[test]
fn tutoring_commands_declare_inputs_guards_and_set() {
    let occ = tutoring().blueprint("occurrence").unwrap();
    let c = &occ.commands["cancel"];
    assert_eq!(c.inputs.len(), 3);
    assert!(c.inputs[0].options.contains(&"other".into()));
    assert_eq!(
        c.inputs[0].required_when.as_deref(),
        Some("inputs.reason_id == null")
    );
    assert_eq!(
        c.inputs[2].required_when.as_deref(),
        Some("inputs.reason == 'other'")
    );
    assert_eq!(c.guards[0].refused, "occurrence.already_ended");
    assert_eq!(c.set["overridden"], "true");
    let rep = tutoring().blueprint("report").unwrap();
    assert_eq!(rep.commands["sign"].set["signed_at"], "now");
    let refused: Vec<_> = rep.locks.iter().map(|l| l.refused.as_deref()).collect();
    assert_eq!(
        refused,
        [
            None,
            Some("occurrence.cancelled"),
            Some("occurrence.archived"),
            Some("report.withheld"),
            None
        ]
    );
    let mv = &occ_move();
    assert_eq!(
        (mv.from.as_slice(), mv.to.as_deref()),
        (&["planned".to_string()][..], Some("planned"))
    );
    assert_eq!(mv.guards.len(), 3);
    assert_eq!(mv.set["starts_at"], "inputs.starts_at");
}

fn occ_move() -> crate::CommandDecl {
    tutoring().blueprint("occurrence").unwrap().commands["move"].clone()
}

#[test]
fn guard_on_an_unknown_field_is_refused() {
    refused(
        OCC,
        GUARD,
        "{ require: \"now < record.ends_att\", refused: occurrence.already_ended }",
        "record has no field `ends_att`",
    );
}

#[test]
fn guard_on_an_unknown_relation_is_refused() {
    refused(
        OCC,
        GUARD,
        "{ require: \"related.report.status == 'signed'\", refused: occurrence.already_ended }",
        "related has no field `report`",
    );
}

/// Guards read the blueprint's own instants (`instants.<name>`), as timestamps; `set` expressions read none.
#[test]
fn guard_on_an_unknown_instant_is_refused() {
    refused(
        OCC,
        GUARD,
        "{ require: \"now < instants.closes_att\", refused: occurrence.already_ended }",
        "instants has no field `closes_att`",
    );
    refused(
        OCC,
        GUARD,
        "{ require: \"instants.closes_at\", refused: occurrence.already_ended }",
        "not a boolean",
    );
    refused(
        OCC,
        GUARD,
        "{ require: \"now < instants['closes_at']\", refused: occurrence.already_ended }",
        "write `instants.<name>`, not an index",
    );
}

#[test]
fn guard_with_wrong_types_is_refused() {
    refused(
        OCC,
        GUARD,
        "{ require: \"now < 5\", refused: occurrence.already_ended }",
        "orders values",
    );
    refused(
        OCC,
        GUARD,
        "{ require: \"record.title\", refused: occurrence.already_ended }",
        "not a boolean",
    );
    refused(
        OCC,
        GUARD,
        "{ require: \"inputs.reason == 3\", refused: occurrence.already_ended }",
        "different types",
    );
    refused(
        OCC,
        GUARD,
        "{ require: \"nosuch(record.title)\", refused: occurrence.already_ended }",
        "unknown function",
    );
}

#[test]
fn guard_reason_must_be_a_declared_conflict() {
    refused(
        OCC,
        "refused: occurrence.already_ended }",
        "refused: occurrence.already_endedd }",
        "is not declared",
    );
    refused(
        OCC,
        "refused: occurrence.already_ended }",
        "refused: field.unknown }",
        "not 409",
    );
}

#[test]
fn required_when_sees_only_declared_inputs() {
    refused(
        OCC,
        "required_when: \"inputs.reason == 'other'\"",
        "required_when: \"inputs.raison == 'other'\"",
        "inputs has no field `raison`",
    );
    refused(
        OCC,
        "required_when: \"inputs.reason == 'other'\"",
        "required_when: \"record.title == 'other'\"",
        "unknown variable `record`",
    );
}

#[test]
fn input_rules_are_checked() {
    refused(
        "packs/tutoring/i18n/en.yaml",
        "input.occurrence.cancel.reason.site_closed: \"The site is closed\"\n",
        "",
        "input.occurrence.cancel.reason.site_closed",
    );
    refused(
        OCC,
        "        max: 500\n",
        "        max: 500\n        min: 501\n",
        "min is above max",
    );
    refused(
        OCC,
        "        type: text\n        max: 500",
        "        type: bool\n        max: 500",
        "min and max need type text or int",
    );
    refused(
        OCC,
        "        type: text\n        required: true",
        "        type: int\n        required: true",
        "options and format need type text",
    );
    refused(
        OCC,
        "      - name: detail",
        "      - name: reason",
        "declared twice",
    );
}

#[test]
fn set_must_fit_the_field() {
    refused(
        OCC,
        "overridden: \"true\"",
        "overridden: \"now\"",
        "the field needs Bool",
    );
    refused(
        OCC,
        "overridden: \"true\"",
        "status: \"'x'\"",
        "the kernel owns this field",
    );
    refused(
        OCC,
        "overridden: \"true\"",
        "overriden: \"true\"",
        "unknown field",
    );
}

/// `set` is refused at load on every field the kernel refuses at runtime: its own columns and the subject of any
/// command of the blueprint, not only the command's own (C9).
#[test]
fn set_cannot_target_a_subject_or_a_kernel_column() {
    let other = "commands:\n  close:\n    label: command.report.sign\n    from: [draft]\n    to: signed\n    by: [user]\n    set:\n      author_id: \"record.beneficiary_id\"\n  sign:";
    // The extra command is listed by its module, so the only thing wrong with the pack is the `set`: without the
    // protection the load succeeds (a fixture refused for another reason would pass the mutation for the wrong one).
    let e = tutoring_with_all(&[
        (REPORT, "commands:\n  sign:", other),
        (SCHEDULING, "report.sign]", "report.sign, report.close]"),
    ])
    .expect_err("no refusal: set author_id: the kernel owns this field");
    assert!(
        e.to_string()
            .contains("set author_id: the kernel owns this field"),
        "{e} does not mention set author_id"
    );
    for col in ["tenant_id", "updated_at"] {
        refused(
            REPORT,
            "      signed_at: now",
            &format!("      signed_at: now\n      {col}: now"),
            &format!("set {col}: the kernel owns this field"),
        );
    }
}

/// A command's subject and a field a command `set`s stay out of the update allow-list and of command `fields`:
/// the load-time mirror of the kernel's `subjects_fixed` and `field.kernel_owned` (C14).
#[test]
fn subjects_and_set_fields_stay_out_of_update_and_command_fields() {
    // The report's plain update is the module's (`module_only`); a list in its place is checked the same way.
    refused(
        REPORT,
        "update: { module_only: true }\n",
        "update:\n  fields: [body, author_id]\n",
        "update: author_id is unknown, the id, the lifecycle field, kernel-owned or a command's subject",
    );
    tutoring_with(
        REPORT,
        "update: { module_only: true }\n",
        "update:\n  fields: [body]\n",
    )
    .expect("an update list without the subject loads");
    for f in ["author_id", "signed_at"] {
        refused(
            REPORT,
            "    set:\n      signed_at: now",
            &format!("    fields: [{f}]\n    set:\n      signed_at: now"),
            &format!("command sign: field {f} cannot be set"),
        );
    }
    tutoring_with(
        REPORT,
        "    set:\n      signed_at: now",
        "    fields: [body]\n    set:\n      signed_at: now",
    )
    .expect("command fields without the subject or a set field load");
}

/// Only a 409 or 503 may be declared retryable or `rerun_cures`: sending a malformed or forbidden request again,
/// or running a job that was refused for one again, cannot help.
#[test]
fn retryable_reason_needs_a_conflict_or_unavailable_status() {
    refused(
        "packs/core/reasons.yaml",
        "  - { code: write.contended, status: 409, retryable: true, rerun_cures: true }",
        "  - { code: write.contended, status: 422, retryable: true }",
        "retryable needs status 409 or 503",
    );
    refused(
        "packs/core/reasons.yaml",
        "  - { code: write.contended, status: 409, retryable: true, rerun_cures: true }",
        "  - { code: write.contended, status: 422, rerun_cures: true }",
        "rerun_cures needs status 409 or 503",
    );
}

#[test]
fn locks_and_relations_are_checked() {
    refused(
        REPORT,
        "  - { when: \"record.status == 'signed'\" }",
        "  - { fields: [bodyy], when: \"record.status == 'signed'\" }",
        "unknown field bodyy",
    );
    refused(
        REPORT,
        "  - { when: \"record.status == 'signed'\" }",
        "  - { when: \"inputs.x == 'signed'\" }",
        "unknown variable `inputs`",
    );
    let rel = |r: &str, lock: &str| {
        // The report already relates to its occurrence; the cases add a relation of their own next to it.
        let m = crate::tutoring_sources();
        let src = m.files.iter().find(|(p, _)| *p == REPORT).unwrap().1;
        let rels = "relations:\n  occurrence: { entity: occurrence, on: occurrence_id }\n";
        assert!(src.contains(rels));
        let text = src.replacen(rels, &format!("{rels}  {r}\n"), 1).replacen(
            "locks:\n",
            &format!("locks:\n  - {{ when: \"{lock}\", refused: occurrence.already_ended }}\n"),
            1,
        );
        tutoring_with(REPORT, src, &text)
    };
    let ok = "related.occ.status == 'cancelled'";
    rel("occ: { entity: occurrence, on: occurrence_id }", ok).expect("a typed relation loads");
    let parts = "related.parts.exists(p, p.joined_at != null && p.role == 'provider')";
    rel(
        "parts: { entity: participation, on: occurrence_id, to: occurrence_id, many: true }",
        parts,
    )
    .expect("a many relation is a list of records");
    for (r, lock, needle) in [
        (
            "occ: { entity: occurrence, on: occurrence_id }",
            "related.occ.statuz == 'x'",
            "related.occ has no field `statuz`",
        ),
        (
            "occ: { entity: nope, on: occurrence_id }",
            ok,
            "unknown entity nope",
        ),
        (
            "occ: { entity: occurrence, on: status }",
            ok,
            "status is not a Uuid field",
        ),
        (
            "occ: { entity: occurrence, on: occurrence_id, to: title }",
            ok,
            "occurrence.title is not a uuid field",
        ),
        (
            "parts: { entity: participation, on: occurrence_id, to: occurrence_id, many: true }",
            "related.parts.exists(p, p.joined == true)",
            "has no field `joined`",
        ),
    ] {
        let e = rel(r, lock).expect_err(needle);
        assert!(
            e.to_string().contains(needle),
            "{e} does not mention {needle}"
        );
    }
}

#[test]
fn cel_checker_types_macros_and_operators() {
    use crate::cel::{Env, Ty, check};
    let rec = Ty::Object(
        "record".into(),
        [
            ("n".to_string(), Ty::Int),
            ("at".to_string(), Ty::Timestamp),
        ]
        .into(),
    );
    let env = Env::from([
        ("record".to_string(), rec.clone()),
        ("now".to_string(), Ty::Timestamp),
        ("rows".to_string(), Ty::List(Box::new(rec))),
    ]);
    for (src, want) in [
        ("record.at - now > duration('1h')", Ty::Bool),
        ("rows.exists(r, r.n > 2)", Ty::Bool),
        ("rows.all(r, r.at < now)", Ty::Bool),
        ("rows.exists_one(r, r.n == 1)", Ty::Bool),
        ("size(rows.filter(r, r.n > 1)) > 0", Ty::Bool),
        ("record.n > 1 ? 'a' : 'b'", Ty::String),
        ("record.n in [1, 2]", Ty::Bool),
        ("now + duration('5m')", Ty::Timestamp),
        ("has(record.n)", Ty::Bool),
    ] {
        assert_eq!(check(src, &env), Ok(want), "{src}");
    }
    for src in [
        "rows.exists(r, r.x > 2)",
        "record.n + 'a'",
        "record.at > 3",
        "rows.exists(r, r.n)",
        "record.n.m",
        "'a' in [1, 2]",
    ] {
        assert!(check(src, &env).is_err(), "{src} should not type-check");
    }
}

// H9: no untyped JSON for business data.
#[test]
fn h9_json_field_without_schema_is_refused() {
    refused(
        OCC,
        "type: json, schema: delivery_data,",
        "type: json,",
        "needs a declared schema (H9)",
    );
}

#[test]
fn h9_unknown_schema_and_schema_on_a_scalar_are_refused() {
    refused(
        OCC,
        "schema: delivery_data,",
        "schema: nope,",
        "unknown schema nope",
    );
    refused(
        OCC,
        "{ name: title, type: text,",
        "{ name: title, type: text, schema: uuid_list,",
        "only json fields take a schema",
    );
}

#[test]
fn h9_default_must_fit_its_schema() {
    refused(
        OCC,
        r#"schema: delivery_data, default: "{}""#,
        r#"schema: delivery_data, default: "{\"x\": 1}""#,
        "default does not fit delivery_data at $.x",
    );
}

#[test]
fn h9_schema_file_refuses_unknown_shapes() {
    refused(
        "packs/tutoring/schemas.yaml",
        "items: uuid }",
        "items: person }",
        "unknown shape person",
    );
}

#[test]
fn h9_values_are_checked_against_the_schema() {
    let m = tutoring();
    let ok = serde_json::json!({"room_id": "r", "join_url": "https://x.invalid"});
    assert_eq!(m.check_json("video_room", &ok), Ok(()));
    assert_eq!(
        m.check_json("delivery_data", &serde_json::json!({})),
        Ok(())
    );
    assert_eq!(
        m.check_json(
            "video_room",
            &serde_json::json!({"room_id": 1, "join_url": "u"})
        ),
        Err("$.room_id".into())
    );
    assert_eq!(
        m.check_json("uuid_list", &serde_json::json!(["nope"])),
        Err("$[0]".into())
    );
    assert_eq!(
        m.check_json("report_body", &serde_json::json!({"q1": "fine", "q2": 3})),
        Err("$.q2".into())
    );
}

const MSG: &str = "packs/tutoring/messaging.yaml";
const EN: &str = "packs/tutoring/i18n/en.yaml";

/// The messages that have a file of their own; `automations.lock`'s siblings pin them, no list here does.
fn entries() -> BTreeSet<String> {
    let sources = crate::tutoring_sources().files;
    let name = |p: &str| {
        Some(
            p.split_once("/messaging.d/")?
                .1
                .split('.')
                .next()?
                .to_string(),
        )
    };
    sources.iter().filter_map(|(p, _)| name(p)).collect()
}

#[test]
fn flow_steps_and_template_variants() {
    let m = tutoring();
    let steps: Vec<String> = m
        .flow_steps()
        .iter()
        .map(|s| format!("{}/{}", s.flow(), s.step()))
        .filter(|s| {
            !entries()
                .iter()
                .any(|e| s.starts_with(&format!("automation.{e}/")))
        })
        .collect();
    assert_eq!(
        steps,
        [
            "occurrence/provider_late.tell_beneficiary",
            "occurrence/provider_late.tell_family",
            "occurrence/provider_late.tell_provider",
            "automation.session_reminder/v1.tell_beneficiary",
            "automation.report_nudge/v1.tell_provider",
            "automation.evening_reminder/v1.tell_provider",
            "automation.evening_reminder/v2.tell_provider",
            "automation.session_cancelled/v1.tell_beneficiary",
            "automation.session_cancelled/v1.tell_family",
            "automation.session_cancelled/v1.tell_provider",
            "automation.session_cancelled/v2.tell_beneficiary",
            "automation.session_cancelled/v2.tell_provider",
            "automation.session_cancelled_family/v1.tell_family",
            "automation.session_moved/v1.tell_beneficiary",
            "automation.session_moved/v1.tell_family",
            "automation.session_moved/v1.tell_provider",
            "automation.report_section_overdue/v1.tell_author",
            "automation.staff_report_digest/v1.tell_staff",
            "automation.session_reminder/v2.tell_beneficiary",
            "automation.session_reminder/v3.tell_beneficiary",
            "automation.report_nudge/v2.tell_provider",
            "automation.evening_reminder/v3.tell_provider",
            "automation.evening_reminder/v4.tell_provider",
            "automation.session_cancelled/v3.tell_beneficiary",
            "automation.session_cancelled/v3.tell_provider",
            "automation.session_cancelled_family/v2.tell_family",
            "automation.session_cancelled/v4.tell_beneficiary",
            "automation.session_cancelled/v4.tell_provider",
            "automation.pair_ended/v1.tell_beneficiary",
            "automation.pair_ended/v1.tell_provider",
            "automation.report_nudge/v3.tell_provider",
            "automation.report_nudge/v4.tell_provider",
            "automation.report_nudge/v5.tell_provider",
            "automation.series_planned/v1.tell",
            "automation.series_planned/v2.tell",
            "automation.session_missed_pupil/v1.tell",
            "automation.session_missed_tutor/v1.tell",
            "automation.session_missed_both/v1.tell",
            "automation.pupil_missing/v1.tell_tutor",
            "automation.pupil_missing/v1.tell_pupil",
            "automation.pupil_missing/v1.tell_staff",
            "automation.tutor_missing/v1.tell_staff",
            "automation.pair_cancels_often/v1.tell_tutor",
            "automation.pair_cancels_often/v1.tell_staff",
            "automation.invitation_online/v1.tell",
            "automation.invitation_on_site/v1.tell",
            "automation.invitation_family/v1.tell",
            "automation.invitation_volunteer/v1.tell",
            "automation.invitation_staff/v1.tell",
            "automation.meeting_info_booked/v1.tell",
            "automation.meeting_welcome_booked/v1.tell",
            "automation.meeting_invited/v1.tell",
            "automation.meeting_invited/v1.mail",
            "automation.meeting_series_invited/v1.tell",
            "automation.meeting_series_invited/v1.mail",
            "automation.meeting_recap/v1.tell",
            "automation.meeting_series_recap/v1.tell",
            "automation.meeting_info_reminder_day/v1.tell",
            "automation.meeting_info_reminder_hour/v1.tell",
            "automation.meeting_welcome_reminder_day/v1.tell",
            "automation.meeting_welcome_reminder_hour/v1.tell",
            "automation.meeting_info_reminder_day/v2.tell",
            "automation.meeting_info_reminder_hour/v2.tell",
            "automation.meeting_welcome_reminder_day/v2.tell",
            "automation.meeting_welcome_reminder_hour/v2.tell",
            "automation.meeting_info_missed/v1.tell",
            "automation.meeting_welcome_missed/v1.tell",
            "automation.meeting_info_cancelled/v1.tell",
            "automation.meeting_welcome_cancelled/v1.tell",
            "automation.meeting_info_moved/v1.tell",
            "automation.meeting_welcome_moved/v1.tell",
            "automation.onboarding_meeting_done/v1.tell",
            "automation.onboarding_rules_done/v1.tell",
            "automation.onboarding_completed_tutor/v1.tell",
            "automation.onboarding_completed_family/v1.tell",
            "automation.session_planned/v1.tell",
            "automation.report_section_overdue/v2.tell_author",
            "automation.report_section_overdue/v3.tell_author",
            "automation.report_reminder_first/v1.tell",
            "automation.report_reminder_first/v1.mail",
            "automation.report_reminder_first/v2.tell",
            "automation.report_reminder_first/v2.mail",
            "automation.report_reminder_first/v3.tell",
            "automation.report_reminder_first/v3.mail",
            "automation.report_reminder_second/v1.tell",
            "automation.report_reminder_second/v1.mail",
            "automation.report_reminder_second/v2.tell",
            "automation.report_reminder_second/v2.mail",
            "automation.report_reminder_second/v3.tell",
            "automation.report_reminder_second/v3.mail",
            "automation.report_section_overdue/v4.tell_author",
            "automation.report_section_overdue/v5.tell_author",
            "automation.report_section_asked/v1.tell_author",
            "automation.report_validated/v1.tell_author",
            "automation.report_validated/v1.mail_author",
            "automation.report_low_rating/v1.tell_coordinators",
            "automation.report_low_rating/v1.mail_coordinators",
            "automation.session_cancelled/v5.tell_beneficiary",
            "automation.session_cancelled/v5.tell_provider",
            "automation.session_cancelled_family/v3.tell_family",
            "automation.session_cancelled_remote/v1.tell_beneficiary",
            "automation.session_cancelled_remote/v1.tell_family",
            "automation.session_cancelled_remote/v1.tell_provider",
            "automation.session_cancelled_guardians/v1.tell",
            "automation.session_cancelled_volunteers/v1.tell",
            "automation.training_reminder/v1.tell_person",
            "automation.daily_report_ready/v1.tell",
            "automation.background_check_waiting/v1.tell",
            "automation.background_check_again/v1.tell",
            "automation.background_check_moved/v1.tell",
            "automation.session_to_confirm/v1.tell",
            "automation.session_joined_roster/v1.tell",
            "automation.session_reminder_site_first/v1.tell",
            "automation.session_reminder_site_second/v1.tell",
            "automation.session_reminder_volunteers_first/v1.tell",
            "automation.session_reminder_volunteers_second/v1.tell",
            "automation.session_reminder_remote_tutor_first/v1.tell",
            "automation.session_reminder_remote_tutor_second/v1.tell",
            "automation.session_reminder_remote_family_first/v1.tell",
            "automation.session_reminder_remote_family_second/v1.tell",
            "automation.background_check_renew_soon/v1.tell_person",
            "automation.tell_of_erase/v1.tell_person",
            "automation.tell_of_erase/v1.write_person",
        ]
    );
    let t = m.template("message.occurrence.provider_late").unwrap();
    let to = |audience: &str, mode: Option<&str>| {
        let mut x = Targets::default();
        x.audience.insert(audience.to_string());
        x.mode = mode.map(str::to_string);
        t.variant(&x).unwrap().unwrap().id.clone()
    };
    assert_eq!(to("guardian", None), "for_guardian");
    assert_eq!(to("recipient", Some("remote")), "default");
    let all = m.flow_steps();
    let s = &all[0];
    assert_eq!(
        s.payload_types(m).get("starts_at"),
        Some(&FieldType::Timestamp)
    );
}

/// GM6: template variables are typed and checked against each step's payload and each text's placeholders.
#[test]
fn untyped_or_mismatched_template_variables_are_refused() {
    refused(
        "packs/tutoring/messaging.yaml",
        "shows: [code]",
        "shows: [link]",
        "template message.identity.code variant default: it does not show {link}",
    );
    refused(
        EN,
        "Your session started at {starts_at}",
        "Your session in {room} started at {starts_at}",
        "placeholder {room} is not a declared variable",
    );
    refused(
        OCC,
        "payload: { starts_at: starts_at }",
        "payload: { starts_at: title }",
        "variable starts_at is Time in template message.occurrence.you_are_late but field title is Text",
    );
    refused(
        OCC,
        "payload: { starts_at: starts_at }",
        "payload: {}",
        "needs variable starts_at",
    );
    refused(
        OCC,
        "payload: { starts_at: starts_at }",
        "payload: { starts_at: starts_at, who: provider_id }",
        "payload who is not a variable",
    );
    refused(
        OCC,
        "payload: { starts_at: starts_at }",
        "payload: { starts_at: original_start }",
        "nullable field original_start",
    );
    refused(
        MSG,
        "variables: { starts_at: time }",
        "variables: { starts_at: string }",
        "unknown variant `string`",
    );
}

/// GM5 (partly): a step names a declared template, channel and purpose.
#[test]
fn steps_name_declared_templates_channels_and_purposes() {
    refused(
        OCC,
        "template: message.occurrence.you_are_late",
        "template: message.occurrence.typo",
        "template message.occurrence.typo is not declared",
    );
    refused(
        OCC,
        "channel: in_app",
        "channel: pigeon",
        "channel pigeon is not declared",
    );
    refused(
        OCC,
        "purpose: session_updates\n        payload: { starts_at",
        "purpose: marketing\n        payload: { starts_at",
        "purpose marketing is not declared",
    );
}

/// A step's channels (`channel`, then `also`) are declared, each named once; one that writes to its record's own address
/// has no other.
#[test]
fn a_step_names_each_of_its_channels_once() {
    let ok = tutoring_with(
        OCC,
        "channel: in_app",
        "channel: in_app\n        also: [email, push]",
    );
    ok.expect("a step on several channels");
    for (also, needle) in [
        ("[email, pigeon]", "channel pigeon is not declared"),
        ("[in_app]", "channel in_app is named twice"),
        ("[email, email]", "channel email is named twice"),
    ] {
        let with = format!("channel: in_app\n        also: {also}");
        refused(OCC, "channel: in_app", &with, needle);
    }
    refused(
        AUTO,
        "address: email\n",
        "address: email\n          also: [sms]\n",
        "an email address on other channels",
    );
}

/// H10: one key per message with variants by the closed `applies_when`, never a key per mode.
#[test]
fn template_targets_are_variants_not_keys() {
    refused(
        MSG,
        "key: message.occurrence.you_are_late",
        "key: message.occurrence.you_are_late.remote",
        "config.target_in_name: template message.occurrence.you_are_late.remote names the mode value remote",
    );
    refused(
        MSG,
        "applies_when: { audience: guardian }",
        "applies_when: { role: parent }",
        "config.unknown_target: dimension role is not in the vocabulary",
    );
    refused(
        MSG,
        "applies_when: { audience: guardian }",
        "applies_when: { mode: hybrid }",
        "config.unknown_target: mode hybrid is not declared",
    );
    refused(
        MSG,
        "applies_when: { audience: guardian }",
        "applies_when: { audience: teacher }",
        "config.unknown_target: audience teacher is not a delivery audience",
    );
    refused(
        MSG,
        "applies_when: { audience: guardian }, text",
        "text",
        "exactly one variant without applies_when",
    );
    // Two variants as specific as each other that one message could match: refused, never decided by order.
    refused(
        MSG,
        "      - { id: default, text: message.occurrence.provider_late }",
        "      - { id: by_mode, applies_when: { mode: remote }, text: message.occurrence.provider_late }\n      - { id: default, text: message.occurrence.provider_late }",
        "template message.occurrence.provider_late: config.ambiguous_target: { audience: guardian } and { mode: remote } both apply to { mode: remote, audience: guardian }",
    );
    // The kernel's audiences exclude each other: a variant per audience is not ambiguous.
    let m = tutoring_with(
        MSG,
        "      - { id: default, text: message.occurrence.provider_late }",
        "      - { id: own, applies_when: { audience: recipient }, text: message.occurrence.provider_late }\n      - { id: default, text: message.occurrence.provider_late }",
    )
    .expect("recipient and guardian never hold together");
    let t = m.template("message.occurrence.provider_late").unwrap();
    let mut x = Targets::default();
    x.audience.insert("recipient".into());
    assert_eq!(t.variant(&x).unwrap().unwrap().id, "own");
}

const TARGETS: &str = "packs/tutoring/targets.yaml";
const OVERLAYS: &str = "packs/tutoring/ui/overlays.yaml";
const SCREENS: &str = "packs/tutoring/ui/screens.yaml";
const PAGE: &str = "packs/tutoring/ui/pages/learners.yaml";
const CONFIG: &str = "packs/tutoring/config.yaml";
const REGISTRY: &str = "packs/core/config-registry.yaml";

/// H10's check: a key or id that spells a target value is refused wherever slots are named (planted cases, one
/// per kind of name), as whole words only.
#[test]
fn h10_keys_and_ids_that_name_a_target_are_refused() {
    let cases = [
        (
            REGISTRY,
            "key: api.page_size_max",
            "key: api.page_size_max_mobile",
            "config key api.page_size_max_mobile names the platform value mobile",
        ),
        (
            MSG,
            "key: message.occurrence.you_are_late",
            "key: message.occurrence.you_are_late_in_person",
            "template message.occurrence.you_are_late_in_person names the mode value in_person",
        ),
        (
            SCREENS,
            "route.learners:",
            "route.learners_mentoring:",
            "route route.learners_mentoring names the programme value mentoring",
        ),
        (
            PAGE,
            "id: page.learners",
            "id: page.learners.tutor",
            "page page.learners.tutor names the audience value tutor",
        ),
        (
            PAGE,
            "{ id: detail,",
            "{ id: detail_web,",
            "node page.learners#detail_web names the platform value web",
        ),
    ];
    for (file, from, to, needle) in cases {
        // Routes and pages are renamed where they are referenced too, so only the name check can refuse.
        let e = tutoring_with_all(&[
            (file, from, to),
            (
                SCREENS,
                "page: page.learners }",
                if to.starts_with("id: page.") {
                    "page: page.learners.tutor }"
                } else {
                    "page: page.learners }"
                },
            ),
            (
                OVERLAYS,
                "node: detail,",
                if to.contains("detail_web") {
                    "node: detail_web,"
                } else {
                    "node: detail,"
                },
            ),
        ])
        .expect_err(needle);
        let msg = e.to_string();
        assert!(msg.contains("config.target_in_name"), "{msg}");
        assert!(msg.contains(needle), "{msg} does not mention {needle}");
    }
    // Whole words only: a word that merely contains a value is not a target.
    let v = &tutoring().targets;
    assert_eq!(v.named_in("route.webinars"), None);
    assert_eq!(v.named_in("route.remotely"), None);
    assert!(v.named_in("route.in_person.list").is_some());
}

/// Several replacements in one load (`tutoring_with` makes one). A replacement whose `from` equals its `to` is a
/// no-op; an empty `from` adds the file.
fn tutoring_with_all(edits: &[(&str, &str, &str)]) -> Result<Manifest, ManifestError> {
    let src = tutoring_sources();
    let mut owned: Vec<(String, String)> = src
        .files
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    for (path, from, to) in edits {
        if from == to {
            continue;
        }
        if from.is_empty() {
            // A new file.
            owned.push((path.to_string(), to.to_string()));
            continue;
        }
        let f = owned
            .iter_mut()
            .find(|(p, _)| p == path)
            .unwrap_or_else(|| panic!("no file {path}"));
        assert!(f.1.contains(from), "{path} does not contain {from:?}");
        if to.contains("form_rules:\n") && !to.contains("    form_rules:\n") {
            f.1 = crate::form_rules::without_rules(&f.1);
        }
        f.1 = f.1.replace(from, to);
    }
    for (_, t) in owned.iter_mut().filter(|(p, _)| p.contains("/blueprints/")) {
        *t = crate::erase::decided(t);
    }
    Manifest::from_sources(&Sources {
        files: owned
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
}

/// Values come from the manifests only: listed and labelled, a blueprint field's options, or roles the policies
/// name; an unknown dimension is refused.
#[test]
fn target_vocabulary_comes_from_the_manifests() {
    let v = &tutoring().targets;
    let vals = |d: Dimension| v.values[&d].iter().cloned().collect::<Vec<_>>();
    assert_eq!(
        vals(Dimension::Mode),
        ["in_person", "remote"],
        "learner.mode's options"
    );
    assert_eq!(vals(Dimension::Programme), ["homework_help", "mentoring"]);
    assert!(v.allows(Dimension::Audience, "tutor"), "roles");
    assert!(
        !v.allows(Dimension::Audience, "guardian"),
        "delivery audiences are kept apart"
    );
    assert!(
        !v.values.contains_key(&Dimension::OrgUnit),
        "not declared: no values"
    );
    refused(
        TARGETS,
        "  platform:",
        "  channel:",
        "config.unknown_target: dimension channel",
    );
    refused(
        TARGETS,
        "field: learner.mode",
        "field: learner.colour",
        "field learner.colour is not declared",
    );
    refused(
        TARGETS,
        "field: learner.mode",
        "field: learner.last_name",
        "has no options",
    );
    refused(
        TARGETS,
        "values: [web, mobile]",
        "values: [web, mobile, watch]",
        "label target.platform.watch has no translation",
    );
    refused(
        TARGETS,
        "values: [coordinator,",
        "values: [janitor,",
        "audience janitor is not a role the pack's policies name",
    );
    refused(
        TARGETS,
        "values: [coordinator,",
        "values: [guardian,",
        "audience guardian is the kernel's",
    );
    refused(
        OVERLAYS,
        "applies_when: { platform: mobile }, set: { hidden: true }",
        "applies_when: { org_unit: north }, set: { hidden: true }",
        "config.unknown_target: org_unit north is not declared",
    );
}

/// Ties between equally specific overlays, route variants or targeted values are refused at publish unless a more
/// specific entry covers the context where both hold; equal values never tie.
#[test]
fn ambiguous_targets_are_refused_at_publish() {
    // Without the combined overlay, mentoring on mobile has two equally specific field lists.
    refused(
        OVERLAYS,
        "  - { page: page.learners, node: list, applies_when: { programme: mentoring, platform: mobile }, set: { fields: [last_name, first_name, mode] } }\n",
        "",
        "overlay page.learners list fields: config.ambiguous_target: { platform: mobile } and { programme: mentoring } both apply to { programme: mentoring, platform: mobile }",
    );
    // A role set holds several roles at once: two audience overlays tie.
    refused(
        OVERLAYS,
        "applies_when: { platform: mobile }, set: { hidden: true }",
        "applies_when: { audience: tutor }, set: { hidden: true } }\n  - { page: page.learners, node: detail, applies_when: { audience: coordinator }, set: { variant: wide } }\n  - { page: page.learners, node: detail, applies_when: { audience: manager }, set: { variant: narrow }",
        "overlay page.learners detail variant: config.ambiguous_target: { audience: coordinator } and { audience: manager } both apply to { audience: coordinator, audience: manager }",
    );
    // Equal values do not tie.
    tutoring_with(
        OVERLAYS,
        "applies_when: { programme: mentoring }, set: { fields: [first_name, last_name, mode, email, notes] }",
        "applies_when: { programme: mentoring }, set: { fields: [first_name, last_name, mode, email, notes] } }\n  - { page: page.learners, node: detail, applies_when: { mode: remote }, set: { fields: [first_name, last_name, mode, email, notes] }",
    )
    .expect("same value: not ambiguous");
    let other_page = (
        "packs/tutoring/ui/pages/roster.yaml",
        "",
        "format: page/1\nid: page.roster\nentity: learner\nroot: { id: root, block: stack }\n",
    );
    let e = tutoring_with_all(&[
        other_page,
        (
            SCREENS,
            "      - { page: page.learners }",
            "      - { page: page.learners }\n      - { applies_when: { mode: remote }, page: page.learners }\n      - { applies_when: { platform: web }, page: page.roster }",
        ),
    ])
    .unwrap_err();
    assert!(
        e.to_string().contains(
            "route route.learners: config.ambiguous_target: { mode: remote } and { platform: web } both apply to { mode: remote, platform: web }"
        ),
        "{e}"
    );
    tutoring_with_all(&[
        other_page,
        (
            SCREENS,
            "      - { page: page.learners }",
            "      - { page: page.learners }\n      - { applies_when: { mode: remote }, page: page.learners }\n      - { applies_when: { platform: web }, page: page.roster }\n      - { applies_when: { mode: remote, platform: web }, page: page.roster }",
        ),
    ])
    .expect("the combined variant settles the tie");
    let e = tutoring_with_all(&[
        late_alert_targetable(),
        (
            CONFIG,
            "  test_api.roles: [test_admin]\n",
            "  test_api.roles: [test_admin]\ntargeted:\n  - { key: occurrence.late_alert_minutes, applies_when: { mode: remote }, value: 3 }\n  - { key: occurrence.late_alert_minutes, applies_when: { programme: mentoring }, value: 9 }\n",
        ),
    ])
    .unwrap_err();
    assert!(
        e.to_string()
            .contains("config occurrence.late_alert_minutes: config.ambiguous_target"),
        "{e}"
    );
}

fn late_alert_targetable() -> (&'static str, &'static str, &'static str) {
    (
        REGISTRY,
        "    label: config.occurrence.late_alert_minutes",
        "    label: config.occurrence.late_alert_minutes\n    targets: [mode, programme]",
    )
}

/// A value may vary only by the dimensions its key declares: role lists read by access code declare none, so a
/// pack cannot give one role list to mobile and another to the web.
#[test]
fn targeted_values_need_a_key_that_allows_the_dimension() {
    let targeted = |extra: &str| {
        (
            CONFIG,
            "  test_api.roles: [test_admin]\n",
            Box::leak(
                format!("  test_api.roles: [test_admin]\ntargeted:\n{extra}").into_boxed_str(),
            ) as &str,
        )
    };
    let e = tutoring_with_all(&[targeted(
        "  - { key: admin.roles, applies_when: { platform: mobile }, value: [coordinator, tutor] }\n",
    )])
    .expect_err("no refusal: admin.roles may not vary by platform");
    assert!(
        e.to_string()
            .contains("config.target_not_allowed: admin.roles may not vary by platform"),
        "{e}"
    );
    let e = tutoring_with_all(&[
        late_alert_targetable(),
        targeted("  - { key: occurrence.late_alert_minutes, applies_when: { platform: mobile }, value: 3 }\n"),
    ])
    .unwrap_err();
    assert!(e.to_string().contains("config.target_not_allowed"), "{e}");
    let e = tutoring_with_all(&[
        late_alert_targetable(),
        targeted("  - { key: occurrence.late_alert_minutes, applies_when: { mode: remote }, value: \"3\" }\n"),
    ])
    .unwrap_err();
    assert!(e.to_string().contains("does not fit the type"), "{e}");
    let m = tutoring_with_all(&[
        late_alert_targetable(),
        targeted(
            "  - { key: occurrence.late_alert_minutes, applies_when: { mode: remote }, value: 3 }\n  - { key: occurrence.late_alert_minutes, applies_when: { mode: remote, programme: mentoring }, value: 9 }\n",
        ),
    ])
    .expect("declared dimensions");
    assert_eq!(m.targeted_config.len(), 2);
}

/// Overlays narrow and reorder a page; they never add a field or a node.
#[test]
fn overlays_never_widen_a_page() {
    refused(
        OVERLAYS,
        "set: { variant: cards, fields: [last_name, first_name, status] }",
        "set: { variant: cards, fields: [last_name, first_name, status, notes] }",
        "field notes is not one of the node's own",
    );
    refused(
        OVERLAYS,
        "set: { order: [list, filters, detail] }",
        "set: { order: [list, filters] }",
        "order must list every child once",
    );
    refused(
        OVERLAYS,
        "node: detail, applies_when: { platform: mobile }",
        "node: map, applies_when: { platform: mobile }",
        "node map is not declared",
    );
    refused(
        PAGE,
        "fields: [site_id, level,",
        "fields: [site_id, colour,",
        "field colour is not a field of learner",
    );
}

/// Precedence: the most specific matching entry wins whatever the order; nothing matching falls to the default.
#[test]
fn the_most_specific_match_wins_in_any_order() {
    let w = |pairs: &[(Dimension, &str)]| {
        AppliesWhen::new(pairs.iter().map(|(d, v)| (*d, v.to_string())))
    };
    let (none, mobile, both) = (
        w(&[]),
        w(&[(Dimension::Platform, "mobile")]),
        w(&[
            (Dimension::Platform, "mobile"),
            (Dimension::Programme, "mentoring"),
        ]),
    );
    let (a, b, c) = (
        "default".to_string(),
        "mobile".to_string(),
        "both".to_string(),
    );
    let e = |when, value| Entry { when, value };
    let mut entries = vec![e(&none, &a), e(&mobile, &b), e(&both, &c)];
    let mut t = Targets::default();
    for _ in 0..3 {
        t.platform = Some("mobile".into());
        t.programme = Some("mentoring".into());
        assert_eq!(resolve(&entries, &t).unwrap(), Some(&c));
        t.programme = None;
        assert_eq!(resolve(&entries, &t).unwrap(), Some(&b));
        t.platform = Some("web".into());
        assert_eq!(resolve(&entries, &t).unwrap(), Some(&a));
        entries.rotate_left(1);
    }
    let other = "other".to_string();
    let tie = [e(&mobile, &b), e(&mobile, &other)];
    t.platform = Some("mobile".into());
    assert!(
        resolve(&tie, &t)
            .unwrap_err()
            .contains("config.ambiguous_target")
    );
}

/// Review round 1: a role set can be named in one condition, so ties between roles can be settled; repeated keys
/// are refused (YAML would keep the last one silently); a role audience never stands in a message slot and a
/// delivery audience never in a config or UI slot; overlays that change nothing are refused.
#[test]
fn audiences_by_slot_role_sets_and_repeated_keys() {
    let tie = "applies_when: { audience: coordinator }, set: { variant: wide } }\n  - { page: page.learners, node: detail, applies_when: { audience: tutor }, set: { variant: narrow }";
    let from = "applies_when: { platform: mobile }, set: { hidden: true }";
    refused(
        OVERLAYS,
        from,
        tie,
        "both apply to { audience: coordinator, audience: tutor }; add an entry naming all of it",
    );
    let settled = format!(
        "{tie} }}\n  - {{ page: page.learners, node: detail, applies_when: {{ audience: [coordinator, tutor] }}, set: {{ variant: wide }}"
    );
    let m = tutoring_with(OVERLAYS, from, &settled).expect("the role set settles the tie");
    let roles = |r: &[&str]| {
        r.iter()
            .map(|x| x.to_string())
            .collect::<std::collections::BTreeSet<_>>()
    };
    let variant = |r: &[&str]| {
        let p = m
            .screen("route.learners", &Targets::default(), &roles(r))
            .unwrap();
        p.root
            .children
            .iter()
            .find(|n| n.id == "detail")
            .and_then(|n| n.variant.clone())
    };
    assert_eq!(variant(&["tutor"]), Some("narrow".into()));
    assert_eq!(variant(&["coordinator", "tutor"]), Some("wide".into()));
    assert_eq!(variant(&["parent"]), None, "no overlay: the page itself");

    refused(
        OVERLAYS,
        from,
        "applies_when: { platform: mobile, platform: web }, set: { hidden: true }",
        "duplicate entry with key",
    );
    refused(
        OVERLAYS,
        from,
        "applies_when: { platform: [mobile, web] }, set: { hidden: true }",
        "platform takes one value",
    );
    // Delivery audiences only in message slots, roles only in config and UI slots.
    refused(
        MSG,
        "applies_when: { audience: guardian }",
        "applies_when: { audience: parent }",
        "audience parent is not a delivery audience",
    );
    refused(
        MSG,
        "applies_when: { audience: guardian }",
        "applies_when: { audience: [guardian, recipient] }",
        "delivery audiences exclude each other",
    );
    refused(
        OVERLAYS,
        from,
        "applies_when: { audience: guardian }, set: { hidden: true }",
        "audience guardian is not a role declared in targets.yaml",
    );
    // Overlays that change nothing.
    refused(
        OVERLAYS,
        "set: { hidden: true }",
        "set: { hidden: false }",
        "hidden: false is the page itself",
    );
    refused(
        OVERLAYS,
        "set: { hidden: true }",
        "set: {}",
        "the overlay sets nothing",
    );
    refused(
        OVERLAYS,
        "applies_when: { platform: mobile }, set: { hidden: true }",
        "set: { hidden: true }",
        "an overlay needs applies_when",
    );
    // A role named only in a policy comment is not a role.
    let e = tutoring_with_all(&[
        (
            "packs/tutoring/access/policies.d/meeting_invitation.cedar",
            "Role::\"manager\"",
            "Role::\"coordinator\"",
        ),
        (
            "packs/tutoring/access/policies.cedar",
            "permit (principal in Role::\"manager\"",
            "// Role::\"manager\" was here\npermit (principal in Role::\"coordinator\"",
        ),
        // The manager's scope, read by their policies (it names the role too).
        (
            "packs/tutoring/access/policies.cedar",
            "Role::\"manager\".scope",
            "Role::\"coordinator\".scope",
        ),
        // ... and the units of their self profile.
        (
            "packs/tutoring/access/policies.cedar",
            "Role::\"manager\".units",
            "Role::\"coordinator\".units",
        ),
        // ... and the rules blocks under policies.d that name the role (partners).
        (
            "packs/tutoring/access/policies.d/partner.cedar",
            "Role::\"manager\"",
            "Role::\"coordinator\"",
        ),
        (
            "packs/tutoring/access/policies.d/provider-beneficiary.cedar",
            "Role::\"manager\"",
            "Role::\"coordinator\"",
        ),
        (
            "packs/tutoring/access/policies.d/event_summary.cedar",
            "Role::\"manager\"",
            "Role::\"coordinator\"",
        ),
        (
            "packs/tutoring/access/policies.d/event_guest.cedar",
            "Role::\"manager\"",
            "Role::\"coordinator\"",
        ),
        (
            "packs/tutoring/access/policies.d/legacy_ref.cedar",
            "Role::\"manager\"",
            "Role::\"coordinator\"",
        ),
        (
            "packs/tutoring/access/policies.d/session-roster.cedar",
            "Role::\"manager\"",
            "Role::\"coordinator\"",
        ),
        (
            "packs/tutoring/access/policies.d/background_check.cedar",
            "Role::\"manager\"",
            "Role::\"coordinator\"",
        ),
        (
            "packs/tutoring/access/policies.d/volunteer_assessment.cedar",
            "Role::\"manager\"",
            "Role::\"coordinator\"",
        ),
        (
            "packs/tutoring/access/policies.d/daily_report.cedar",
            "Role::\"manager\"",
            "Role::\"coordinator\"",
        ),
        (
            "packs/tutoring/access/policies.d/school_class.cedar",
            "Role::\"manager\"",
            "Role::\"coordinator\"",
        ),
        (
            "packs/tutoring/access/policies.d/session_rating.cedar",
            "Role::\"manager\"",
            "Role::\"coordinator\"",
        ),
        (
            "packs/tutoring/access/policies.d/special_need.cedar",
            "Role::\"manager\"",
            "Role::\"coordinator\"",
        ),
        (
            "packs/tutoring/access/policies.d/commitment_signature.cedar",
            "Role::\"manager\"",
            "Role::\"coordinator\"",
        ),
        (
            "packs/tutoring/access/policies.d/planning-rights.cedar",
            "Role::\"manager\"",
            "Role::\"coordinator\"",
        ),
    ])
    .unwrap_err();
    assert!(
        e.to_string()
            .contains("audience manager is not a role the pack's policies name"),
        "{e}"
    );
}

/// UI resolution refuses what config resolution refuses: undeclared values and a caller-supplied audience (an
/// ignored target would serve the widest page, since overlays only narrow).
#[test]
fn screens_refuse_unknown_targets_and_caller_audiences() {
    let m = tutoring();
    let none = std::collections::BTreeSet::new();
    let watch = Targets {
        platform: Some("watch".into()),
        ..Default::default()
    };
    assert!(
        m.screen("route.learners", &watch, &none)
            .unwrap_err()
            .contains("config.unknown_target: platform watch")
    );
    let mut claim = Targets::default();
    claim.audience.insert("coordinator".into());
    assert!(
        m.screen("route.learners", &claim, &none)
            .unwrap_err()
            .contains("config.unknown_target: audience coordinator")
    );
}

/// The golden test (H5, H10): one module, the learners back office, rendered for two programmes and two platforms
/// from the pack's YAML alone. The four documents are the golden files under `crates/manifest/golden/`
/// (`KERNEL_WRITE_GENERATED=1` rewrites them); they differ pairwise, and no code names a programme or platform (the
/// H1 scan reads target values from `targets.yaml`).
#[test]
fn golden_one_module_two_programmes_two_platforms() {
    let m = tutoring();
    let roles = std::collections::BTreeSet::new();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("golden");
    let mut docs = BTreeMap::new();
    for programme in &m.targets.values[&Dimension::Programme] {
        for platform in &m.targets.values[&Dimension::Platform] {
            let t = Targets {
                programme: Some(programme.clone()),
                platform: Some(platform.clone()),
                ..Default::default()
            };
            let page = m.screen("route.learners", &t, &roles).expect("resolves");
            let json = serde_json::to_string_pretty(&page).unwrap() + "\n";
            let file = dir.join(format!("learners.{programme}.{platform}.json"));
            if std::env::var_os("KERNEL_WRITE_GENERATED").is_some() {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(&file, &json).unwrap();
            }
            let want = std::fs::read_to_string(&file).unwrap_or_else(|e| {
                panic!(
                    "{}: {e} (KERNEL_WRITE_GENERATED=1 writes it)",
                    file.display()
                )
            });
            assert_eq!(json, want, "{} is stale", file.display());
            docs.insert((programme.clone(), platform.clone()), json);
        }
    }
    assert_eq!(docs.len(), 4, "two programmes x two platforms");
    let all: Vec<&String> = docs.values().collect();
    for (i, a) in all.iter().enumerate() {
        for b in &all[i + 1..] {
            assert_ne!(a, b, "two targets render the same document");
        }
    }
    // What each target sees, independently of the files.
    let at = |programme: &str, platform: &str| {
        let t = Targets {
            programme: Some(programme.into()),
            platform: Some(platform.into()),
            ..Default::default()
        };
        m.screen("route.learners", &t, &roles).unwrap()
    };
    let list = |p: &ui::ResolvedPage| {
        p.root
            .children
            .iter()
            .find(|n| n.id == "list")
            .unwrap()
            .clone()
    };
    let web = at("homework_help", "web");
    assert_eq!(list(&web).variant.as_deref(), Some("table"));
    assert_eq!(
        web.root
            .children
            .iter()
            .map(|n| n.id.as_str())
            .collect::<Vec<_>>(),
        ["filters", "list", "detail"]
    );
    let phone = at("mentoring", "mobile");
    assert_eq!(list(&phone).variant.as_deref(), Some("cards"));
    assert_eq!(
        list(&phone).fields,
        ["last_name", "first_name", "mode"],
        "the combined overlay wins"
    );
    assert_eq!(
        phone
            .root
            .children
            .iter()
            .map(|n| n.id.as_str())
            .collect::<Vec<_>>(),
        ["list", "filters"]
    );
    assert_eq!(
        list(&at("mentoring", "web")).fields,
        ["last_name", "first_name", "mode", "status"]
    );
    // Nothing known: the page itself.
    assert_eq!(
        m.screen("route.learners", &Targets::default(), &roles)
            .unwrap()
            .root
            .children
            .len(),
        3
    );
}

const COHORT: &str = "packs/tutoring/blueprints/cohort.yaml";

#[test]
fn create_allow_list_follows_the_update_rule() {
    for bad in ["status", "created_at", "id", "nope"] {
        refused(
            LEARNER,
            "  fields: [first_name, last_name, site_id,",
            &format!("  fields: [{bad}, first_name, last_name, site_id,"),
            &format!("create: {bad} is unknown"),
        );
    }
}

/// The rows a list leaves aside are those of a summary: without one, the declaration says nothing.
#[test]
fn rows_are_set_aside_beside_a_summary_only() {
    refused(
        "packs/tutoring/blueprints/org_unit.yaml",
        "  summary: [name]\n",
        "",
        "summary_beside without a summary",
    );
}

#[test]
fn ref_target_needs_an_access_map() {
    refused(
        "packs/tutoring/blueprints/org_unit.yaml",
        "access:\n  entity_type: OrgUnitRecord\n  attrs:\n    tenant: { field: tenant_id, ref: Tenant }\n    unit: { field: id, ref: OrgUnit, closure: org_closure }\n    # The unit a new unit is created under (create policies read it: the parent is fixed once created).\n    parent: { field: parent_id, ref: OrgUnit, closure: org_closure }\n  # What a label read as the kernel shows (G-PCB-17): the unit's name, which is its display.\n  # A tutor and a pupil read their own school so too. Staff who also tutor filter the schools they read in full.\n  summary: [name]\n  summary_beside: true\n",
        "",
        "ref org_unit must be a uuid field (or a json list with multiple) to a known entity with access",
    );
}

// H8: every copy is a declared read-model column with a known source.
#[test]
fn read_model_declarations_are_checked() {
    let cases = [
        (
            LEARNER,
            "display: \"{last_name} {first_name}\"",
            "display: \"{last_name} {nope}\"",
            "display: nope is not a field",
        ),
        (
            LEARNER,
            "display: \"{last_name} {first_name}\"",
            "display: \"none\"",
            "names no field",
        ),
        (
            LEARNER,
            "{ name: site_label, of: site_id,",
            "{ name: site_label, of: level,",
            "level is not a ref field",
        ),
        (
            LEARNER,
            "{ name: site_label, of: site_id,",
            "{ name: first_name, of: site_id,",
            "declared twice",
        ),
        (
            LEARNER,
            "{ name: site_label, of: site_id,",
            "{ name: updated_at, of: site_id,",
            "a kernel column",
        ),
        (
            COHORT,
            "display: \"{name}\"\n",
            "",
            "cohort declares no display",
        ),
        (
            LEARNER,
            "expr: \"first_name + ' ' + last_name\"",
            "expr: \"first_name + 1\"",
            "computed full_name",
        ),
        (
            LEARNER,
            "expr: \"first_name + ' ' + last_name\"",
            "expr: \"first_name.startsWith('a')\"",
            "outside the expression subset",
        ),
        (
            LEARNER,
            "expr: \"first_name + ' ' + last_name\"",
            "expr: \"nope\"",
            "unknown column nope",
        ),
        // A label is masked per reader; a stored generated copy of it could not be (S66).
        (
            LEARNER,
            "expr: \"first_name + ' ' + last_name\"",
            "expr: \"first_name + group_label\"",
            "unknown column group_label",
        ),
        (
            COHORT,
            "entity: learner, by: group_id",
            "entity: learner, by: site_id",
            "must be a ref to cohort",
        ),
        (
            COHORT,
            "entity: learner, by: group_id",
            "entity: nope, by: group_id",
            "must be a ref to cohort",
        ),
        (
            COHORT,
            "sort: [name, site_label, learner_count]",
            "sort: [name, nope]",
            "list.sort: nope",
        ),
        (
            COHORT,
            "search: [name]",
            "search: [learner_count]",
            "list.search: learner_count",
        ),
        // A label is masked per reader and a count is no column: both sort, neither filters nor searches.
        (
            COHORT,
            "filter: [site_id]",
            "filter: [site_id, site_label]",
            "list.filter: site_label",
        ),
        (
            COHORT,
            "search: [name]",
            "search: [name, site_label]",
            "list.search: site_label",
        ),
    ];
    for (path, from, to, needle) in cases {
        refused(path, from, to, needle);
    }
    // A count filters (D2, G28): the kernel renders the list's own count under the reader's view.
    tutoring_with(
        COHORT,
        "filter: [site_id]",
        "filter: [site_id, learner_count]",
    )
    .expect("a count in list.filter");
}

#[test]
fn a_json_field_cannot_be_a_list_filter() {
    // No filter operator applies to json (docs/filters.md): the contract would offer a filter nothing can run.
    let path = "packs/tutoring/blueprints/learner.yaml";
    let src = tutoring_sources();
    let text = src.files.iter().find(|(p, _)| *p == path).unwrap().1;
    let json_notes = text.replacen(
        "{ name: notes, type: text, nullable: true, label: field.learner.notes, rules: { max_len: 2000 } }",
        "{ name: notes, type: json, schema: uuid_list, default: \"[]\", label: field.learner.notes }",
        1,
    );
    assert_ne!(json_notes, text, "the notes field moved");
    let load = |t: &str| {
        Manifest::from_sources(&Sources {
            files: src
                .files
                .iter()
                .map(|(p, x)| (*p, if *p == path { t } else { *x }))
                .collect(),
        })
    };
    load(&json_notes).expect("a json field outside the list contract loads");
    let filtered = json_notes.replacen("filter: [site_id,", "filter: [notes, site_id,", 1);
    let e = load(&filtered).expect_err("a json filter field is refused");
    assert!(
        e.to_string()
            .contains("list.filter: notes is not a usable field"),
        "{e}"
    );
}

/// ADR 025: `list.measure` offers number fields and spans between two dates or two instants, and a measure of
/// `metrics.yaml` has a new id, a label and an entity the lists serve.
#[test]
fn measures_are_checked_at_load() {
    const OCCURRENCE: &str = "packs/tutoring/blueprints/occurrence.yaml";
    const METRICS: &str = "packs/tutoring/metrics.yaml";
    let span = "{ name: duration_minutes, from: starts_at, to: ends_at, unit: minutes,";
    for (to, needle) in [
        (
            "{ name: duration_minutes, from: starts_at, to: title, unit: minutes,",
            "duration_minutes cannot be measured",
        ),
        (
            "{ name: duration_minutes, from: title, to: title, unit: minutes,",
            "duration_minutes cannot be measured",
        ),
        (
            "{ name: title, from: starts_at, to: ends_at, unit: minutes,",
            "title cannot be measured",
        ),
        (
            "{ name: duration_hours, from: starts_at, to: ends_at, unit: minutes,",
            "duration_hours cannot be measured",
        ),
        (
            "{ name: duration_minutes, from: starts_at, to: ends_at, unit: number,",
            "duration_minutes cannot be measured",
        ),
    ] {
        refused(OCCURRENCE, span, to, needle);
    }
    refused(
        "packs/tutoring/blueprints/capacity.yaml",
        "to: slots, unit: number,",
        "to: slots, unit: hours,",
        "places_taken cannot be measured",
    );
    refused(
        "packs/tutoring/blueprints/report_section.yaml",
        "measure: [rating_overall]",
        "measure: [summary]",
        "summary cannot be measured",
    );
    refused(
        "packs/tutoring/blueprints/individual.yaml",
        "measure: [engagement_months, attendance_rate, days_to_pair]",
        "measure: [engagement_months, matching_status]",
        "matching_status cannot be measured",
    );
    for (from, to, needle) in [
        (
            "- id: hours_done",
            "- id: sessions",
            "sessions: not a new lower-case id",
        ),
        (
            "- id: hours_done",
            "- id: Hours",
            "Hours: not a new lower-case id",
        ),
        (
            "label: metric.hours_done",
            "label: metric.nope",
            "metric.nope has no translation",
        ),
        (
            "entity: report_section",
            "entity: nope",
            "nope is not an entity the lists serve",
        ),
        ("format: metrics/1", "format: metrics/2", "format metrics/2"),
        (
            "    of: duration_hours\n",
            "",
            "hours_done: of does not go with its kind",
        ),
        (
            "    of: duration_minutes\n",
            "    of: duration_minutes\n    once_per: series_id\n",
            "session_length: once_per does not go with its kind",
        ),
        (
            "    part: { field: status, op: eq, value: done }\n",
            "",
            "sessions_held_share: part does not go with its kind",
        ),
        (
            "    over: slots\n",
            "",
            "capacity_used: over does not go with its kind",
        ),
        (
            "    over: slots\n",
            "    over: slots\n    goal: { value: 0.8, warn: 0.9, better: more }\n",
            "capacity_used: goal does not go with its kind",
        ),
    ] {
        refused(METRICS, from, to, needle);
    }
}

/// The roles that set a field come from a declared key, a command's field has none, and no kernel copy goes past them.
#[test]
fn a_fields_roles_are_checked_at_load() {
    const PERIOD: &str = "packs/tutoring/blueprints/period.yaml";
    const FEEDBACK: &str = "packs/tutoring/blueprints/session_feedback.yaml";
    const SET: &str = "set_by: { target: period.target_roles }";
    for (path, from, to, needle) in [
        (
            PERIOD,
            SET,
            "set_by: { target: period.no_such_key }",
            "access.set_by target",
        ),
        (
            PERIOD,
            SET,
            "set_by: { status: period.target_roles }",
            "access.set_by status",
        ),
        (
            FEEDBACK,
            "  entity_type: SessionFeedback\n",
            "  entity_type: SessionFeedback\n  set_by: { completed_at: period.target_roles }\n",
            "access.set_by completed_at",
        ),
        (
            FEEDBACK,
            "  entity_type: SessionFeedback\n",
            "  entity_type: SessionFeedback\n  set_by: { site_id: period.target_roles }\n",
            "create.copy site_id: only some roles set it",
        ),
    ] {
        refused(path, from, to, needle);
    }
}

/// The agency's calendar names date fields, a unit and known spans, in one blueprint of the pack.
#[test]
fn a_calendar_is_checked_at_load() {
    const PERIOD: &str = "packs/tutoring/blueprints/period.yaml";
    const CAL: &str = "calendar:\n  from: starts_on\n";
    let misfit = "calendar: a span or a field does not fit";
    for (from, to) in [
        (CAL, "calendar:\n  from: name\n"),
        ("  unit: org_unit_id\n", "  unit: name\n"),
        ("spans: { this_term:", "spans: { this_moon:"),
        ("this_term: { kind: term }", "this_term: { target: term }"),
    ] {
        refused(PERIOD, from, to, misfit);
    }
    refused(
        "packs/tutoring/blueprints/availability.yaml",
        "\nfields:\n",
        "\ncalendar: { from: valid_from, to: valid_until, unit: site_id, spans: {} }\nfields:\n",
        "calendar: another blueprint has one",
    );
}

/// A create cascade reads a span set, fits both records and names no internal field: the made records would show it.
#[test]
fn a_create_cascade_is_checked_at_load() {
    const PERIOD: &str = "packs/tutoring/blueprints/period.yaml";
    for (from, to, needle) in [
        (
            "      setting: period.terms\n",
            "      setting: period.target_roles\n",
            "period.target_roles is not a span_set key",
        ),
        (
            "      name: name\n",
            "      name: target\n",
            "create: target does not fit",
        ),
        (
            "      from: starts_on\n",
            "      from: name\n",
            "create: name does not fit",
        ),
        (
            "      copy: [org_unit_id, time_zone]\n",
            "      copy: [org_unit_id, nothing]\n",
            "create: nothing does not fit",
        ),
    ] {
        refused(PERIOD, from, to, needle);
    }
    let copy = "      copy: [org_unit_id, time_zone]\n";
    let e = tutoring_with_all(&[
        (
            PERIOD,
            copy,
            "      copy: [org_unit_id, time_zone, description]\n",
        ),
        (
            PERIOD,
            "  entity_type: Period\n",
            "  entity_type: Period\n  internal: [description]\n",
        ),
    ])
    .expect_err("a create cascade copies an internal field");
    assert!(
        e.to_string()
            .contains("cascade over terms: description is internal"),
        "{e}"
    );
}

#[test]
fn a_span_set_holds_at_most_its_declared_entries() {
    let m = tutoring();
    let k = m.key("period.terms").unwrap();
    let n = |n: usize| -> Vec<serde_json::Value> {
        (1..=n)
            .map(|i| {
                let d = format!(
                    "{:02}-{:02}",
                    (i - 1) / 2 + 1,
                    if i % 2 == 1 { 1 } else { 15 }
                );
                serde_json::json!({ "name": "T", "starts": d, "ends": d })
            })
            .collect()
    };
    assert!(k.accepts(&serde_json::json!(n(12))));
    assert!(
        !k.accepts(&serde_json::json!(n(13))),
        "a span set takes more than its declared entries"
    );
}

/// G79: a list of references (`refs`) is a json list of uuids naming an entity with access, optionally narrowed by a
/// text field of the target to one of its values (`ref_where`); it can be a list filter (`contains_any`). Anything
/// else is refused at load.
#[test]
fn a_list_of_references_is_checked_at_load() {
    let path = "packs/tutoring/blueprints/learner.yaml";
    let src = tutoring_sources();
    let text = src.files.iter().find(|(p, _)| *p == path).unwrap().1;
    let plain = "{ name: notes, type: text, nullable: true, label: field.learner.notes, rules: { max_len: 2000 } }";
    assert!(text.contains(plain), "the notes field moved");
    let with = |field: &str| {
        let t = text.replacen(plain, field, 1).replacen(
            "filter: [site_id,",
            "filter: [notes, site_id,",
            1,
        );
        Manifest::from_sources(&Sources {
            files: src
                .files
                .iter()
                .map(|(p, x)| (*p, if *p == path { t.as_str() } else { *x }))
                .collect(),
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
    };
    let field = |rest: &str| {
        format!("{{ name: notes, type: json, nullable: true, label: field.learner.notes, {rest} }}")
    };
    const LIST: &str = "ref: ref_item, rules: { multiple: true }";
    with(&field(&format!("{LIST}, ref_where: {{ kind: subject }}")))
        .expect("a list of subjects, filterable");
    with(&field(LIST)).expect("a list of reference items of any kind");
    for (rest, why) in [
        (
            "ref: nowhere, rules: { multiple: true }".to_string(),
            "must be a uuid field",
        ),
        (
            format!("{LIST}, ref_where: {{ kind: colour }}"),
            "ref_where kind: colour",
        ),
        (
            format!("{LIST}, ref_where: {{ nope: subject }}"),
            "ref_where nope: subject",
        ),
        (
            "ref: ref_item, ref_where: { kind: subject }".to_string(),
            "needs a declared schema",
        ),
        (
            "schema: uuid_list, ref_where: { kind: subject }".to_string(),
            "ref_where needs a reference (ref)",
        ),
        (
            "ref: ref_item, rules: { multiple: true, options: [a] }".to_string(),
            "options or a ref (not both)",
        ),
        (
            "schema: uuid_list, ref: ref_item, rules: { multiple: true }".to_string(),
            "no schema",
        ),
        (
            "ref: ref_item, ref_edit: true, rules: { multiple: true }".to_string(),
            "ref_edit needs a ref",
        ),
    ] {
        let e = with(&field(&rest)).expect_err(&rest);
        assert!(e.contains(why), "{rest}: {e}");
    }
    // A single reference takes ref_where too (G88), checked against its target alike.
    with("{ name: notes, type: uuid, nullable: true, label: field.learner.notes, ref: ref_item, ref_where: { kind: subject } }")
        .expect("ref_where on a single reference");
    let e = with("{ name: notes, type: uuid, nullable: true, label: field.learner.notes, ref: ref_item, ref_where: { kind: colour } }")
        .expect_err("ref_where on a single reference, a value its target does not hold");
    assert!(e.contains("ref_where kind: colour"), "{e}");
}

const AUTO: &str = "packs/tutoring/automations.yaml";

/// An event's guests are read as one page when it moves: more of them than a page holds would keep it where it is.
#[test]
fn the_guests_of_an_event_fit_one_read() {
    let m = tutoring();
    let key = |k: &str| m.key(k).expect("declared");
    let page = key("kernel.list_limit_max").default.as_i64().unwrap();
    let most = key("event_guest.per_event_max").max.unwrap();
    assert!(most < page, "AN EVENT WITH {most} GUESTS CANNOT MOVE");
}

/// Its messages leave whatever the reader may view: a step of `erase_asked` reaches the person alone, with the day alone.
#[test]
fn a_step_that_tells_of_an_erase_holds_nothing_else() {
    let last = "          fallback: guardian\n          payload: { due_at: event.due_at }";
    let with = |more: &str| format!("{last}\n          {more}");
    for (what, from, to) in [
        (
            "OTHER PEOPLE ARE TOLD",
            "          to: actor_id\n          channel: in_app\n          template: message.account.erase_asked",
            "          recipients: [{ field: actor_id }]\n          channel: in_app\n          template: message.account.erase_asked"
                .to_string(),
        ),
        (
            "MORE THAN THE DAY IS TOLD",
            "payload: { due_at: event.due_at }",
            "payload: { due_at: record.created_at }".to_string(),
        ),
        ("A REPLY ADDRESS IS TOLD", last, with("reply_to: { field: actor_id }")),
        ("A NAME IS TOLD", last, with("names: { who: record.label }")),
        ("A STEP HOLDS MORE THAN IT NEEDS", last, with("once: true")),
        ("A STEP GOES OUT ON MORE CHANNELS", last, with("also: [email]")),
        (
            "WHO TURNED IT OFF IS NOT TOLD",
            last,
            "          payload: { due_at: event.due_at }\n          honours: { entity: notification_setting, party: actor_id, field: session_reminders }"
                .to_string(),
        ),
    ] {
        let e = tutoring_with(AUTO, from, &to).err();
        let e = e.unwrap_or_else(|| panic!("{what}")).to_string();
        assert!(e.contains("tells somebody else, or more than the day"), "{what}: {e}");
    }
}

/// Automations name only what the pack declares: entities, fields, states, commands a flow may run, principals,
/// templates; conditions parse; offsets are exactly one kind.
#[test]
fn automations_resolve_in_the_pack() {
    // The number below is of `automations.yaml`, and of the first message that left it: a message in a file of its own
    // changes nothing here.
    let tutoring = || {
        let (mut m, own) = (tutoring().clone(), entries());
        let counted = |id: &str| id == "pair_matched" || !own.contains(id);
        m.automations.automations.retain(|a| counted(&a.id));
        m
    };
    let m = tutoring();
    assert_eq!(m.live_automations().len(), 74);
    assert_eq!(m.principal("planning").unwrap().role(), "system_planning");
    refused(
        AUTO,
        "entity: occurrence, field: starts_at",
        "entity: lesson, field: starts_at",
        "unknown entity lesson",
    );
    refused(
        AUTO,
        "field: starts_at, offset",
        "field: title, offset",
        "field title",
    );
    refused(
        AUTO,
        "offset: { days: -1 }",
        "offset: { days: -1, minutes: 5 }",
        "exactly one of minutes, days, before or after",
    );
    refused(
        AUTO,
        "states: [done, beneficiary_absent]",
        "states: [done, finished]",
        "states",
    );
    refused(
        AUTO,
        "{ name: cancel,",
        "{ name: sign,",
        "has no command sign",
    );
    // What is counted as "too often": fields of their types, keys that give a number or a list.
    for (from, to, needle) in [
        (
            "by: engagement_id\n",
            "by: title\n",
            "title is no visible Uuid field",
        ),
        (
            "at: cancel_counted_at\n",
            "at: title\n",
            "title is no visible Timestamp field",
        ),
        (
            "field: cancel_reason_code,",
            "field: overridden,",
            "overridden is no visible Text field",
        ),
        (
            "key: occurrence.cancel_alert_ignores",
            "key: occurrence.cancel_alert_days",
            "occurrence.cancel_alert_days is no text_list key",
        ),
        (
            "count: occurrence.cancel_alert_count",
            "count: occurrence.missing_alerts",
            "occurrence.missing_alerts is no int key",
        ),
        (
            "days: occurrence.cancel_alert_days",
            "days: occurrence.cancel_alert_count",
            "with a min of 1 or more",
        ),
    ] {
        refused(AUTO, from, to, needle);
    }
    // A mark or a timer waits on a value its list may hold.
    let pupil = "listed: { key: occurrence.missing_alerts, value: pupil }";
    refused(
        OCC,
        pupil,
        "listed: { key: occurrence.missing_alerts, value: parent }",
        "parent",
    );
    // A `command_run` trigger names declared commands of its entity, each once.
    refused(
        AUTO,
        "commands: [move]",
        "commands: [shift]",
        "commands [\"shift\"] of occurrence",
    );
    refused(
        AUTO,
        "commands: [move]",
        "commands: []",
        "commands [] of occurrence",
    );
    refused(
        AUTO,
        "commands: [move]",
        "commands: [move, move]",
        "commands [\"move\", \"move\"] of occurrence",
    );
    // `erase_asked` is of a person, and it alone knows the day of an erase.
    refused(
        AUTO,
        "trigger: { erase_asked: { entity: individual } }",
        "trigger: { erase_asked: { entity: occurrence } }",
        "occurrence is no person with an erase",
    );
    refused(
        AUTO,
        "trigger: { erase_asked: { entity: individual } }",
        "trigger: { record_created: { entity: individual } }",
        "payload due_at: event is no single read",
    );
    refused(
        AUTO,
        "run_as: planning",
        "run_as: root",
        "not a declared principal",
    );
    refused(AUTO, "- { id: planning,", "- { id: flow,", "a cause name");
    refused(
        AUTO,
        "when: \"record.status == 'planned'\"",
        "when: \"record.status ==\"",
        "when:",
    );
    refused(AUTO, "at: \"18:00\"", "at: \"6pm\"", "is not HH:MM");
    refused(
        AUTO,
        "template: message.report.write_now",
        "template: message.report.nope",
        "is not declared",
    );
    refused(
        AUTO,
        "trigger: { record_changed:",
        "trigger: { record_moved:",
        "unknown variant",
    );
    refused(
        AUTO,
        "    actions:\n      - command: { name: cancel, inputs: { reason: beneficiary_unavailable } }",
        "    actions:\n      - delete: occurrence",
        "unknown variant",
    );
}

/// A schedule's fan-out filter is type-checked at load (ADR 015) against the entity's fields, must fit the subset
/// that compiles to a list filter (so it runs in SQL), and may only use fields the entity's `list.filter` declares.
#[test]
fn fanout_filters_are_checked_at_load() {
    let f = "filter: \"record.status == 'planned' && record.starts_at >= now";
    for (to, why) in [
        (
            "filter: \"record.statuz == 'planned' && record.starts_at >= now",
            "filter:",
        ),
        (
            "filter: \"record.status == 1 && record.starts_at >= now",
            "filter:",
        ),
        (
            "filter: \"record.status == 'planned' && record.starts_at >= 3",
            "filter:",
        ),
        (
            "filter: \"record.title == 'planned' && record.starts_at >= now",
            "not in the list.filter",
        ),
        (
            "filter: \"record.status == 'planned' && record.starts_at > now",
            "use >=",
        ),
        (
            "filter: \"record.status.startsWith('p') && record.starts_at >= now",
            "not allowed",
        ),
        (
            "filter: \"record.status == record.title && record.starts_at >= now",
            "a value must be",
        ),
        (
            "filter: \"record.status == 'planned' && record.starts_at >= now || ",
            "filter:",
        ),
    ] {
        refused(AUTO, f, to, why);
    }
}

/// The settings of a schedule's filter: whole numbers a tenant may set, each read by the filter.
#[test]
fn schedule_settings_are_checked() {
    let on = "settings: { sessions: person.sessions_to_active }";
    let with = |to: &str| tutoring_with(AUTO, on, to).err().map(|e| e.to_string());
    let says = |to: &str, needle: &str, why: &str| {
        let e = with(to).unwrap_or_default();
        assert!(e.contains(needle), "{why}: {e}");
    };
    let text = "settings: { sessions: person.exit_required }";
    says(text, "is no int key of a tenant", "A TEXT KEY IS TAKEN");
    let platform = "settings: { sessions: automations.batch }";
    says(
        platform,
        "is no int key of a tenant",
        "A PLATFORM KEY IS TAKEN",
    );
    let more = "settings: { sessions: person.sessions_to_active, other: person.teaching_min_age }";
    says(
        more,
        "the filter does not read it",
        "AN UNREAD SETTING IS TAKEN",
    );
    assert!(with("settings: {}").is_some(), "A SETTING NOT GIVEN");
    refused(
        AUTO,
        "record.tutorials_attended >= settings.sessions",
        "record.attendance_recorded >= settings.sessions",
        "not in the list.filter",
    );
    // Only a filter reads them.
    let filter = "        filter: \"record.kind == 'learner' && record.status == 'pre_registered' && record.tutorials_attended >= settings.sessions\"\n";
    refused(AUTO, filter, "", "settings are read by a filter");
}

/// Where a change ends is one of the list's own values, and nothing decides from the value it replaces before it lands.
#[test]
fn where_a_change_lands_is_checked() {
    const PUPIL: &str = "packs/tutoring/blueprints/individual.yaml";
    let on = "to: active\n    lands: pre_registered\n    when: \"record.kind == 'learner'\"\n";
    let with = |to: &str| tutoring_with(PUPIL, on, to).err().map(|e| e.to_string());
    let says = |to: &str, needle: &str, why: &str| {
        let e = with(to).unwrap_or_default();
        assert!(e.contains(needle), "{why}: {e}");
    };
    let to =
        |lands: &str, when: &str| format!("to: active\n    lands: {lands}\n    when: \"{when}\"\n");
    let pupil = "record.kind == 'learner'";
    says(
        &to("waiting", pupil),
        "no option",
        "A VALUE OFF THE LIST LANDS",
    );
    says(&to("active", pupil), "three values", "NOTHING CHANGES");
    let own = "record.status == 'active'";
    says(
        &to("pre_registered", own),
        "another visible field",
        "ITS OWN FIELD IS READ",
    );
    let enough = "record.tutorials_attended >= settings.enough";
    let asks = |filter: &str, needle: &str, why: &str| {
        let e = tutoring_with(PUPIL, enough, filter).err();
        let e = e.map(|e| e.to_string()).unwrap_or_default();
        assert!(e.contains(needle), "{why}: {e}");
    };
    let hidden = format!("{enough} && record.city == 'x'");
    asks(&hidden, "city is internal", "A HIDDEN FIELD DECIDES");
    let own = format!("{enough} && record.status == 'archived'");
    asks(&own, "status is the field", "THE STATUS DECIDES ITSELF");
    let form = "required: \"record.status == 'archived' && 'exited_on' in settings.exit_asked\"";
    let asks = "required: \"record.status == 'active' && 'exited_on' in settings.exit_asked\"";
    refused(PUPIL, form, asks, "is read by the form rule exit_date");
}

/// `always_runs` is for a duty: live, and commands only, since a person may always refuse a message.
#[test]
fn an_automation_that_always_runs_is_live_and_sends_nothing() {
    let m = tutoring();
    let always: Vec<&str> = m.always_running().collect();
    assert_eq!(
        always,
        [
            "guest_retention",
            "background_check_file_expires",
            "background_check_lapses",
            "background_check_lapses_waiting"
        ],
        "A DUTY AN AGENCY CAN STOP"
    );
    const WHY: &str = "always_runs is for a live version that runs commands only";
    let on = "    always_runs: true\n";
    refused(AUTO, on, &format!("{on}    mode: shadow\n"), WHY);
    let run_as = "    run_as: reminders\n";
    refused(AUTO, run_as, &format!("{run_as}{on}"), WHY);
    // Nor does an agency turn one off (ADR 008 amendment of 22 Dec): the pack cannot offer it.
    refused(
        AUTO,
        on,
        &format!("{on}    tenant: {{ can_turn_off: true }}\n"),
        "always_runs cannot be turned off by an agency",
    );
}

/// `mode` is `live` (default) or `shadow`, part of the version (its fingerprint): going live is a new version.
#[test]
fn run_mode_is_closed_and_part_of_the_version() {
    let m = tutoring();
    let live = m.automation("report_nudge", 1).unwrap();
    assert_eq!(live.mode, RunMode::Live);
    let shadow = AutomationDecl {
        mode: RunMode::Shadow,
        ..live.clone()
    };
    assert_ne!(live.fingerprint(), shadow.fingerprint());
    refused(
        AUTO,
        "    run_as: planning\n",
        "    run_as: planning\n    mode: dry\n",
        "unknown variant",
    );
    let m = tutoring_with(
        AUTO,
        "    run_as: planning\n",
        "    run_as: planning\n    mode: shadow\n",
    )
    .expect("shadow loads");
    let e = check_automation_lock(&m, &lock_text()).expect_err("same version, other mode");
    assert!(e.to_string().contains("without a new version"), "{e}");
}

/// The command must allow the flow cause (ADR 018): an automation cannot run a user-only command.
#[test]
fn automation_commands_need_the_flow_cause() {
    refused(
        OCC,
        "    to: cancelled\n    by: [user, flow]",
        "    to: cancelled\n    by: [user]",
        "cannot be run by a flow",
    );
}

/// ADR 008 amendment of 22 Dec: a version declares what a tenant may change (`tenant:`), checked at load. The range
/// suits the trigger, is ordered and holds the version's own timing; nothing declared means nothing changeable.
#[test]
fn a_version_declares_what_a_tenant_may_change() {
    const REL: &str = "  - id: session_reminder\n    version: 1\n";
    const SCH: &str = "  - id: evening_reminder\n    version: 2\n";
    const STATE: &str = "  - id: report_nudge\n    version: 1\n";
    let with = |anchor: &str, block: &str| format!("{anchor}    tenant: {block}\n");
    // Nothing declared: nothing changeable, and the fingerprint is the one locked.
    let plain = tutoring();
    let rel = plain.automation("session_reminder", 1).unwrap();
    assert!(rel.tenant.is_none() && !rel.tenant.can_turn_off && !rel.tenant.tunable());
    let m = tutoring_with(
        AUTO,
        REL,
        &with(
            REL,
            "{ can_turn_off: true, offset: { days: { min: -3, max: -1 }, minutes: { min: -720, max: -30 } } }",
        ),
    )
    .unwrap();
    let t = &m.automation("session_reminder", 1).unwrap().tenant;
    assert!(t.can_turn_off && t.tunable());
    let r = t.offset.unwrap();
    assert!(r.holds(&Offset {
        minutes: Some(-120),
        days: None,
        ..Default::default()
    }));
    assert!(!r.holds(&Offset {
        minutes: Some(-10),
        days: None,
        ..Default::default()
    }));
    assert!(!r.holds(&Offset {
        minutes: None,
        days: Some(-4),
        ..Default::default()
    }));
    assert_ne!(
        m.automation("session_reminder", 1).unwrap().fingerprint(),
        rel.fingerprint(),
        "THE TENANT BLOCK IS NOT PART OF THE VERSION"
    );
    let sch = tutoring_with(
        AUTO,
        SCH,
        &with(
            SCH,
            "{ at: { from: \"06:00\", to: \"21:00\" }, days: true }",
        ),
    )
    .unwrap();
    let t = &sch.automation("evening_reminder", 2).unwrap().tenant;
    assert!(t.days && t.at.is_some() && !t.can_turn_off);
    // A flow without a timing may still be one a tenant turns off.
    tutoring_with(AUTO, STATE, &with(STATE, "{ can_turn_off: true }")).unwrap();
    for (anchor, block, needle) in [
        (
            REL,
            "{ offset: { days: { min: -3, max: -2 } } }",
            "outside the range of its unit",
        ),
        (
            REL,
            "{ offset: { minutes: { min: -720, max: -30 } } }",
            "outside the range of its unit",
        ),
        (
            REL,
            "{ offset: { days: { min: -1, max: -3 } } }",
            "is above max",
        ),
        (REL, "{ offset: {} }", "names no unit"),
        (
            REL,
            "{ at: { from: \"06:00\", to: \"21:00\" } }",
            "belong to a schedule trigger",
        ),
        (REL, "{ days: true }", "belong to a schedule trigger"),
        (
            SCH,
            "{ at: { from: \"19:00\", to: \"21:00\" } }",
            "outside 19:00 to 21:00",
        ),
        (
            SCH,
            "{ at: { from: \"21:00\", to: \"06:00\" } }",
            "is after",
        ),
        (
            SCH,
            "{ at: { from: \"6am\", to: \"21:00\" } }",
            "is not HH:MM",
        ),
        (
            SCH,
            "{ offset: { days: { min: -3, max: 0 } } }",
            "belongs to a relative_time trigger",
        ),
        (
            STATE,
            "{ days: true }",
            "only a relative_time or schedule trigger",
        ),
        (STATE, "{ can_turn_of: true }", "unknown field"),
    ] {
        refused(AUTO, anchor, &with(anchor, block), needle);
    }
}

/// The highest listed version is live; older ones stay for pinned jobs.
#[test]
fn the_highest_version_is_live() {
    let m = tutoring_with(
        AUTO,
        "  - id: staff_report_digest\n    version: 1",
        "  - id: staff_report_digest\n    version: 2\n    label: automation.staff_report_digest\n    run_as: reminders\n    trigger: { record_created: { entity: occurrence } }\n    actions: [ { command: { name: cancel, inputs: { reason: site_closed } } } ]\n  - id: staff_report_digest\n    version: 1",
    )
    .unwrap();
    let live: Vec<(String, i64)> = m
        .live_automations()
        .iter()
        .map(|a| (a.id.clone(), a.version))
        .collect();
    assert!(
        live.contains(&("staff_report_digest".into(), 2)),
        "{live:?}"
    );
    assert!(m.automation("staff_report_digest", 1).is_some());
}

fn pack_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/tutoring")
}

fn lock_text() -> String {
    crate::packs::locks(&pack_dir()).unwrap()
}

/// ADR 008: a published version is immutable. The lock pins each version's fingerprint;
/// `MANIFEST_WRITE_LOCK=1 cargo test -p manifest lock` adds new versions (it never rewrites a locked one).
#[test]
fn automation_versions_match_the_lock() {
    let lock = lock_text();
    let missing = check_automation_lock(tutoring(), &lock).unwrap_or_else(|e| panic!("{e}"));
    if std::env::var("MANIFEST_WRITE_LOCK").as_deref() == Ok("1") && !missing.is_empty() {
        for l in &missing {
            // A message of `messaging.d` is pinned beside its file.
            let entry = format!("messaging.d/{}", l.split(' ').next().unwrap());
            let entry = pack_dir().join(entry);
            let p = match entry.with_extension("yaml").exists() {
                true => entry.with_extension("lock"),
                false => pack_dir().join("automations.lock"),
            };
            let mut text = std::fs::read_to_string(&p).unwrap_or_default();
            if text.is_empty() {
                text.push_str("# <automation> <version> <fingerprint>: written once per version, never edited (ADR 008).\n");
            }
            text.push_str(l);
            text.push('\n');
            std::fs::write(p, text).unwrap();
        }
        return;
    }
    assert!(
        missing.is_empty(),
        "versions not locked: {missing:?} (MANIFEST_WRITE_LOCK=1 cargo test -p manifest lock)"
    );
}

/// The lock check can fail: the same version with another condition is refused.
#[test]
fn changed_definition_needs_a_new_version() {
    let m = tutoring_with(
        AUTO,
        "when: \"record.status == 'planned'\"",
        "when: \"true\"",
    )
    .unwrap();
    let e = check_automation_lock(&m, &lock_text())
        .expect_err("no refusal: session_reminder version 1 changed without a new version");
    assert!(
        e.contains("session_reminder version 1 changed without a new version"),
        "{e}"
    );
}

/// Lesson C47: every int key declares bounds; values outside them are refused (default, pack value, write).
#[test]
fn int_keys_declare_bounds() {
    const REG: &str = "packs/core/config-registry.yaml";
    refused(
        REG,
        "    default: 3\n    min: 0\n    max: 10\n",
        "    default: 3\n",
        "an int key declares min <= max",
    );
    refused(
        REG,
        "    default: 3\n    min: 0\n    max: 10\n",
        "    default: 30\n    min: 0\n    max: 10\n",
        "default does not fit",
    );
    let k = tutoring().key("automations.max_chain_depth").unwrap();
    assert!(k.accepts(&serde_json::json!(10)) && !k.accepts(&serde_json::json!(11)));
    assert_eq!(
        k.capped(serde_json::json!(5), &serde_json::json!(3)),
        serde_json::json!(3)
    );
    assert_eq!(
        k.capped(serde_json::json!(2), &serde_json::json!(3)),
        serde_json::json!(2)
    );
}

/// ADR 011 groups (26 Dec): `safety` is for int keys, and a key varies by site through the unit level or through
/// groups of sites, never both.
#[test]
fn a_safety_key_is_an_int_and_a_unit_key_takes_no_groups_of_sites() {
    const REG: &str = "packs/core/config-registry.yaml";
    refused(
        REG,
        "    label: config.tenant.time_zone\n",
        "    label: config.tenant.time_zone\n    safety: lower\n",
        "tenant.time_zone: safety is for int keys",
    );
    refused(
        REG,
        "    scopes: [platform, pack, tenant, org_unit]\n",
        "    scopes: [platform, pack, tenant, org_unit]\n    targets: [org_unit]\n",
        "a key of the unit scope does not also take groups of sites",
    );
    // A ceiling and `higher` leave only the platform's value (3c pre-review).
    refused(
        REG,
        "    label: config.series.retro_edit_days\n",
        "    label: config.series.retro_edit_days\n    safety: higher\n",
        "series.retro_edit_days: a ceiling key cannot be safety: higher",
    );
}

/// ADR 011 groups (26 Dec, rev6): a key the agency sets reads its site as a unit of the agency's own tree, so a
/// pack value naming a site would load and never apply. It is refused; the same value by mode still loads.
#[test]
fn a_pack_value_of_a_tenant_key_names_no_site() {
    let reg = (
        REGISTRY,
        "    label: config.occurrence.late_alert_minutes",
        "    label: config.occurrence.late_alert_minutes\n    targets: [mode, org_unit]",
    );
    let targeted = |when: &'static str| {
        (
            CONFIG,
            CONFIG_AT,
            Box::leak(
                format!("{CONFIG_AT}targeted:\n  - {{ key: occurrence.late_alert_minutes, applies_when: {{ {when} }}, value: 3 }}\n")
                    .into_boxed_str(),
            ) as &str,
        )
    };
    // The site is declared, so only the scope refuses the value, not the vocabulary.
    let north = [
        (
            "packs/tutoring/targets.yaml",
            "dimensions:\n",
            "dimensions:\n  org_unit: { values: [north] }\n",
        ),
        (
            "packs/tutoring/i18n/en.yaml",
            "target.programme.mentoring: \"Mentoring\"\n",
            "target.programme.mentoring: \"Mentoring\"\ntarget.org_unit.north: \"North\"\n",
        ),
        (
            "packs/tutoring/i18n/fr.yaml",
            "target.programme.mentoring: \"Mentorat\"\n",
            "target.programme.mentoring: \"Mentorat\"\ntarget.org_unit.north: \"Nord\"\n",
        ),
    ];
    let e = tutoring_with_all(&[
        reg,
        north[0],
        north[1],
        north[2],
        targeted("org_unit: north"),
    ])
    .expect_err("A PACK VALUE FOR A SITE OF A TENANT KEY LOADED");
    assert!(
        e.to_string().contains(
            "occurrence.late_alert_minutes: a pack value of a key the agency sets may not name a site"
        ),
        "{e}"
    );
    tutoring_with_all(&[reg, targeted("mode: remote")]).expect("a pack value by mode loads");
}

/// Lesson series-cal-2: a date list key bounds its length; `union` is for list keys at org-unit scope only.
#[test]
fn date_list_keys_are_bounded_and_union_needs_a_unit_list() {
    const REG: &str = "packs/core/config-registry.yaml";
    let cal = "    default: []\n    max: 400\n    inherit: union\n";
    refused(
        REG,
        cal,
        "    default: []\n    inherit: union\n",
        "a date_list key declares max >= 1",
    );
    refused(
        REG,
        "    inherit: union\n    scopes: [pack, tenant, org_unit]\n",
        "    inherit: union\n    scopes: [pack, tenant]\n",
        "inherit union is for list keys a unit of the tree may set",
    );
    refused(
        REG,
        "    allowed: [skip, allow]\n",
        "    allowed: [skip, allow]\n    inherit: union\n",
        "inherit union is for list keys",
    );
    let k = tutoring().key("calendar.closed_days").unwrap();
    assert!(k.accepts(&serde_json::json!(["2026-12-25"])));
    assert!(!k.accepts(&serde_json::json!(["25/12/2026"])));
    let many: Vec<String> = (0..401).map(|_| "2026-12-25".to_string()).collect();
    assert!(!k.accepts(&serde_json::json!(many)), "more than max dates");
}

/// kmob #147: the terms text's address is an absolute https link with a host, or none; no other scheme or shape.
#[test]
fn an_https_url_key_takes_an_https_link_or_none() {
    let k = tutoring().key("identity.terms_url").unwrap();
    for ok in [
        "",
        "https://example.test/terms",
        "https://terms.example.test:8443/v3?lang=fr#top",
        "https://example.test",
    ] {
        assert!(k.accepts(&serde_json::json!(ok)), "accepted: {ok}");
    }
    for bad in [
        "http://example.test/terms",
        "javascript:alert(1)",
        "//example.test/terms",
        "https://",
        "https:///terms",
        "https://exa mple.test/terms",
        "https://example.test/te rms",
        "https://example.test/\"><script>",
        "https://user@example.test/terms",
        "https://example.test:/terms",
        "/terms",
        "https://.",
        "https://-",
        "https://example..test/terms",
        "https://-example.test/terms",
        "https://example.test./terms",
    ] {
        assert!(
            !k.accepts(&serde_json::json!(bad)),
            "AN ADDRESS THAT IS NOT AN HTTPS LINK IS REFUSED: {bad}"
        );
    }
    assert!(!k.accepts(&serde_json::json!(7)));
    assert!(
        !k.accepts(&serde_json::json!(format!(
            "https://example.test/{}",
            "a".repeat(2000)
        ))),
        "too long"
    );
}

/// Lesson C54: a command action gives the command's declared inputs; required ones must be there, each value
/// reads as its type and is one of its options.
#[test]
fn command_actions_give_declared_inputs() {
    let from = "inputs: { reason: beneficiary_unavailable }";
    refused(AUTO, from, "inputs: {}", "input reason is required");
    refused(
        AUTO,
        from,
        "inputs: { reason: beneficiary_unavailable, colour: red }",
        "input colour is not declared",
    );
    refused(
        AUTO,
        from,
        "inputs: { reason: bored }",
        "is not one of its options",
    );
}

/// Lesson C41 for command guards: a truncated guard is refused, it does not crash the loader.
#[test]
fn truncated_guards_are_refused_not_a_crash() {
    refused(
        OCC,
        "require: \"now < record.ends_at\"",
        "require: \"now <\"",
        "guard",
    );
}

// ---------------------------------------------------------------------------------------------------------------
// Module manifests (gap 4).

const SCHED: &str = "packs/tutoring/modules/scheduling.yaml";
const ROSTER: &str = "packs/tutoring/modules/roster.yaml";

/// One edit of a pack file: (path, from, to).
type Edit<'a> = (&'a str, &'a str, &'a str);

/// The tutoring pack with several edits (path, from, to) and extra files.
fn tutoring_edited(
    edits: &[(&str, &str, &str)],
    extra: &[(&str, &str)],
) -> Result<Manifest, ManifestError> {
    let mut owned: Vec<(String, String)> = tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    for (path, from, to) in edits {
        let f = owned
            .iter_mut()
            .find(|(p, _)| p == path)
            .unwrap_or_else(|| panic!("no file {path}"));
        assert!(f.1.contains(from), "{path} does not contain {from:?}");
        f.1 = f.1.replacen(from, to, 1);
    }
    for (p, t) in extra {
        owned.push((p.to_string(), t.to_string()));
    }
    for (_, t) in owned.iter_mut().filter(|(p, _)| p.contains("/blueprints/")) {
        *t = crate::erase::decided(t);
    }
    Manifest::from_sources(&Sources {
        files: owned
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
}

#[test]
fn modules_declare_what_they_provide_and_bind_commands() {
    let m = tutoring();
    let s = m.module("scheduling").expect("scheduling module");
    assert_eq!(
        m.module_of_entity("report").map(|x| x.id.as_str()),
        Some("scheduling")
    );
    assert_eq!(
        m.module_of_entity("learner").map(|x| x.id.as_str()),
        Some("roster")
    );
    // Platform contracts belong to no module: they are always on.
    assert!(m.module_of_entity("membership").is_none());
    assert_eq!(
        m.module_of_route("POST", "/v1/reports/{id}/sign")
            .map(|x| x.id.as_str()),
        Some("scheduling")
    );
    let seal = s.binding("seal").expect("seal binding");
    assert_eq!(
        (seal.entity.as_str(), seal.command.as_str()),
        ("report", "sign")
    );
    // The pack default set resolves, dependencies first.
    let on: Vec<String> = m.pack_config["modules.enabled"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        m.resolve_modules(&on, &kernel_api::CAPABILITIES)
            .unwrap()
            .len(),
        5
    );
}

#[test]
fn module_manifest_refusals_at_load() {
    let cases: &[(&[Edit], &str)] = &[
        (
            &[(SCHED, "entities: [period,", "entities: [ghost, period,")],
            "entity ghost is not a blueprint",
        ),
        (
            &[(
                ROSTER,
                "entities: [learner, cohort]",
                "entities: [learner, cohort, period]",
            )],
            "entity period is also provided by module scheduling",
        ),
        (
            &[(ROSTER, "commands: [learner.archive, ", "commands: [")],
            "command learner.archive is not listed",
        ),
        (
            &[(
                ROSTER,
                "learner.reactivate]",
                "learner.reactivate, report.sign]",
            )],
            "command report.sign is not a command of a provided entity",
        ),
        (
            &[(
                SCHED,
                "    - period.list_max\n",
                "    - period.list_max\n    - no.such_key\n",
            )],
            "config key no.such_key is not declared",
        ),
        (
            &[(
                ROSTER,
                "needs:\n",
                "  config_keys: [period.list_max]\nneeds:\n",
            )],
            "config key period.list_max is also provided by module scheduling",
        ),
        (
            &[(
                SCHED,
                "    - report.already_signed\n",
                "    - report.already_signed\n    - no.such_reason\n",
            )],
            "reason no.such_reason is not declared",
        ),
        (
            &[(
                ROSTER,
                "entities: [learner, cohort]",
                "entities: [learner, cohort]\n  write_checks: [ghost]",
            )],
            "write check on ghost, which is not a blueprint",
        ),
        (
            &[(SCHED, "version: 1.0.0", "version: one")],
            "version one is not semver",
        ),
        (
            &[(ROSTER, "records: \"^1.0\"", "records: \"about one\"")],
            "capability records about one is malformed",
        ),
        (
            &[(ROSTER, "needs:\n", "needs:\n  modules: { ghost: \"^1\" }\n")],
            "needs module ghost, which is not declared",
        ),
        (
            &[(
                ROSTER,
                "needs:\n",
                "needs:\n  modules: { roster: \"^1\" }\n",
            )],
            "a module cannot need itself",
        ),
        (
            &[(
                ROSTER,
                "needs:\n",
                "needs:\n  modules: { scheduling: \"one\" }\n",
            )],
            "range one does not parse",
        ),
        (
            &[(
                SCHED,
                "seal: { entity: report, command: sign }",
                "seal: { entity: report, command: burn }",
            )],
            "binding seal: report.burn is not a command the module provides",
        ),
        (
            &[(
                SCHED,
                "{ method: GET, path: \"/v1/periods\" }",
                "{ method: FETCH, path: \"/v1/periods\" }",
            )],
            "route FETCH /v1/periods is malformed",
        ),
        (
            &[(
                ROSTER,
                "needs:\n",
                "  routes: [{ method: GET, path: \"/v1/periods\" }]\nneeds:\n",
            )],
            "route GET /v1/periods is also provided by module scheduling",
        ),
        (
            &[(ROSTER, "label: module.roster", "label: module.nobody")],
            "label module.nobody has no translation",
        ),
        (
            &[(ROSTER, "format: module/1", "format: module/9")],
            "format module/9",
        ),
        (
            &[(
                "packs/tutoring/pack.yaml",
                "modules: [scheduling, roster, matching, reporting, onboarding]",
                "modules: [scheduling, matching, reporting, onboarding]",
            )],
            "module roster is not listed",
        ),
        (
            &[(
                "packs/tutoring/pack.yaml",
                "modules: [scheduling, roster, matching, reporting, onboarding]",
                "modules: [scheduling, roster, matching, reporting, onboarding, ghost]",
            )],
            "module ghost not found",
        ),
        // The pack's default set must resolve, like a tenant's.
        (
            &[(
                "packs/tutoring/config.yaml",
                "modules.enabled: [scheduling, roster, matching, reporting, onboarding]",
                "modules.enabled: [scheduling, roster, matching, reporting, onboarding, ghost]",
            )],
            "module ghost is not declared",
        ),
        (
            &[(ROSTER, "records: \"^1.0\"", "records: \">=2.0\"")],
            "module roster needs records >=2.0, found 1.1.0",
        ),
        (
            &[(ROSTER, "records: \"^1.0\"", "teleport: \"^1.0\"")],
            "module roster needs teleport, which is not on",
        ),
        (
            &[(
                ROSTER,
                "needs:\n",
                "needs:\n  modules: { scheduling: \"^2\" }\n",
            )],
            "module roster needs scheduling ^2, found 1.0.0",
        ),
        (
            &[
                (
                    "packs/tutoring/config.yaml",
                    "modules.enabled: [scheduling, roster, matching, reporting, onboarding]",
                    "modules.enabled: [roster]",
                ),
                (
                    ROSTER,
                    "needs:\n",
                    "needs:\n  modules: { scheduling: \"^1\" }\n",
                ),
            ],
            "module roster needs scheduling, which is not on",
        ),
        (
            &[
                (
                    ROSTER,
                    "needs:\n",
                    "needs:\n  modules: { scheduling: \"^1\" }\n",
                ),
                (SCHED, "needs:\n", "needs:\n  modules: { roster: \"^1\" }\n"),
            ],
            // The cycle is reported from wherever the walk enters it (reporting needs scheduling, so from there).
            "modules need each other: scheduling > roster > scheduling",
        ),
        (
            &[(
                "packs/tutoring/config.yaml",
                "modules.enabled: [scheduling, roster, matching, reporting, onboarding]",
                "modules.enabled: [roster, roster]",
            )],
            "does not fit the type",
        ),
    ];
    for (edits, needle) in cases {
        let e = tutoring_edited(edits, &[]).expect_err(needle);
        assert!(
            e.to_string().contains(needle),
            "{e} does not mention {needle}"
        );
    }
}

#[test]
fn an_entity_referring_to_another_module_needs_it() {
    // Groups move to their own module: learners (roster) refer to them through `group_id`.
    let groups = "format: module/1\nid: groups\nversion: 1.0.0\nlabel: module.roster\nprovides:\n  entities: [cohort]\n";
    let edits = [
        (ROSTER, "entities: [learner, cohort]", "entities: [learner]"),
        (
            "packs/tutoring/pack.yaml",
            "modules: [scheduling, roster, matching, reporting, onboarding]",
            "modules: [scheduling, roster, matching, reporting, onboarding, groups]",
        ),
    ];
    let e = tutoring_edited(&edits, &[("packs/tutoring/modules/groups.yaml", groups)])
        .expect_err("ref");
    assert!(
        e.to_string()
            .contains("learner.group_id refers to module groups"),
        "{e}"
    );
    // A relation (read by command guards) counts like a reference field.
    let e = tutoring_edited(
        &[(
            "packs/tutoring/blueprints/learner.yaml",
            "relations:\n",
            "relations:\n  lessons: { entity: occurrence, on: id, to: beneficiary_id, many: true }\n",
        )],
        &[],
    )
    .expect_err("relation");
    assert!(
        e.to_string()
            .contains("learner.lessons refers to module scheduling"),
        "{e}"
    );
    let mut fixed = edits.to_vec();
    fixed.push((
        ROSTER,
        "needs:\n",
        "needs:\n  modules: { groups: \"^1\" }\n",
    ));
    fixed.push((
        "packs/tutoring/config.yaml",
        "modules.enabled: [scheduling, roster, matching, reporting, onboarding]",
        "modules.enabled: [scheduling, roster, matching, reporting, onboarding, groups]",
    ));
    // A count reaches the counted entity's records: cohorts (groups) counting learners (roster) need roster too,
    // which here would be a cycle, so the count has to go.
    let e = tutoring_edited(&fixed, &[("packs/tutoring/modules/groups.yaml", groups)])
        .expect_err("count");
    assert!(
        e.to_string().contains(
            "cohort.learner_count refers to module roster, which is not in needs.modules"
        ),
        "{e}"
    );
    fixed.push((
        "packs/tutoring/blueprints/cohort.yaml",
        "  counts:\n    - { name: learner_count, entity: learner, by: group_id, label: field.cohort.learner_count }\n",
        "",
    ));
    fixed.push((
        "packs/tutoring/blueprints/cohort.yaml",
        "sort: [name, site_label, learner_count]",
        "sort: [name, site_label]",
    ));
    let m =
        tutoring_edited(&fixed, &[("packs/tutoring/modules/groups.yaml", groups)]).expect("loads");
    let order: Vec<&str> = m
        .resolve_modules(
            &["roster".into(), "groups".into()],
            &kernel_api::CAPABILITIES,
        )
        .unwrap()
        .iter()
        .map(|x| x.id.as_str())
        .collect();
    assert_eq!(order, ["groups", "roster"], "dependencies first");
}

#[test]
fn a_platform_entity_reaching_a_module_entity_is_refused_at_load() {
    // Org units are a platform contract (no module provides them), so they are on for every tenant; learners
    // (roster) and sessions (scheduling) can be off. A reference or a relation that reaches their records is refused.
    const ORG: &str = "packs/tutoring/blueprints/org_unit.yaml";
    const AT: &str = "display: \"{name}\"\n";
    let ref_field = (
        "fields:\n",
        "fields:\n  - { name: head_id, type: uuid, nullable: true, label: field.org_unit.parent, ref: learner }\n",
    );
    let cases = [
        // A reference field (checked on each write against the target's records), with or without its label.
        (
            ORG,
            ref_field.0,
            ref_field.1,
            "org_unit.head_id refers to module roster",
        ),
        // A single relation read by guards and locks.
        (
            ORG,
            AT,
            "display: \"{name}\"\nrelations:\n  session: { entity: occurrence, on: id }\n",
            "org_unit.session refers to module scheduling",
        ),
    ];
    // A relation to many into a module's entity loads: the kernel reads an empty list for a tenant with that module
    // off (G78, `Kernel::relation_on`; `people.rs::archiving_holds_open_pairs_and_follows_the_guardian`).
    tutoring_edited(
        &[(
            ORG,
            "display: \"{name}\"\n",
            "display: \"{name}\"\nrelations:\n  sessions: { entity: occurrence, on: id, to: site_id, many: true }\n",
        )],
        &[],
    )
    .expect("a platform entity's relation to many into a module's entity, gated at read time");
    // A count of records of a module's entity loads: the kernel counts nothing for a tenant with that module off
    // (D2, read-time gate in `browse`; `people.rs::a_person_counts_their_pairs_sessions_and_attendance`).
    // (org_unit already counts sessions, a module's entity: this adds a second count, of the roster's learners.)
    tutoring_edited(
        &[(
            ORG,
            "read_model:\n  counts:\n",
            "read_model:\n  counts:\n    - { name: learners, entity: learner, by: site_id, label: field.cohort.learner_count }\n",
        )],
        &[],
    )
    .expect("a platform entity counts a module's entity, gated at read time");
    for (file, from, to, needle) in cases {
        let e = tutoring_edited(&[(file, from, to)], &[]).expect_err(needle);
        assert!(
            e.to_string().contains(needle),
            "{e} does not mention {needle}"
        );
        assert!(e.to_string().contains("org_unit is always on"), "{e}");
    }
    // The reference label rides on its field: the field is what is refused.
    let e = tutoring_edited(
        &[
            (ORG, ref_field.0, ref_field.1),
            (
                ORG,
                "read_model:\n",
                "read_model:\n  labels:\n    - { name: head_label, of: head_id, label: field.org_unit.name }\n",
            ),
        ],
        &[],
    )
    .expect_err("label");
    assert!(
        e.to_string()
            .contains("org_unit.head_id refers to module roster"),
        "{e}"
    );
    // Inside one module the same declarations load: learners refer to cohorts and cohorts count learners, both
    // in roster (across modules, `an_entity_referring_to_another_module_needs_it`).
    tutoring_edited(&[], &[]).expect("the pack loads");
}

/// Record rules (step 3b): typed like guards over the record as written and its relations; the reason is declared
/// with status 409 or 422.
#[test]
fn record_rules_are_type_checked_and_their_codes_declared() {
    const RULE: &str = "  - { require: \"record.ends_at > record.starts_at\", refused: occurrence.ends_before_start }";
    tutoring_with(OCC, RULE, RULE).expect("the pack's rule loads");
    for (to, needle) in [
        (
            "  - { require: \"record.ends_att > record.starts_at\", refused: occurrence.ends_before_start }",
            "record has no field `ends_att`",
        ),
        // The code of a choice is read, its label never: a rename would change the answer.
        (
            "  - { require: \"record.cancel_reason_label != 'Other'\", refused: occurrence.ends_before_start }",
            "record has no field `cancel_reason_label`",
        ),
        // What the agency says of a value may change: read when the choice is made, by no other write.
        (
            "  - { require: \"record.cancel_reason_needs_detail != true\", refused: occurrence.ends_before_start }",
            "needs on_set: [cancel_reason_id]",
        ),
        (
            "  - { require: \"record.cancel_reason_needs_detail != true\", refused: occurrence.ends_before_start, on_set: [cancel_reason_id, title] }",
            "needs on_set: [cancel_reason_id]",
        ),
        (
            "  - { when: \"record.cancel_reason_needs_detail == true\", require: \"record.title != null\", refused: occurrence.ends_before_start, on_set: [cancel_reason_id, title] }",
            "reads cancel_reason_needs_detail, so it needs on_set",
        ),
        (
            "  - { require: \"record.ends_at > record.title\", refused: occurrence.ends_before_start }",
            "timestamp",
        ),
        (
            "  - { require: \"record.title\", refused: occurrence.ends_before_start }",
            "not a boolean",
        ),
        (
            "  - { require: \"inputs.reason == 'x'\", refused: occurrence.ends_before_start }",
            "unknown variable `inputs`",
        ),
        (
            "  - { require: \"related.nope.id == record.id\", refused: occurrence.ends_before_start }",
            "related has no field `nope`",
        ),
        (
            "  - { require: \"record.ends_at > record.starts_at\", refused: occurrence.nope }",
            "occurrence.nope is not declared",
        ),
        (
            "  - { require: \"record.ends_at > record.starts_at\", refused: record.not_found }",
            "status 404, not 409 or 422",
        ),
    ] {
        refused(OCC, RULE, to, needle);
    }
    // The kernel's version is a field rules may read.
    tutoring_with(
        OCC,
        RULE,
        "  - { require: \"record.version > 0\", refused: occurrence.ends_before_start }",
    )
    .expect("version is an int");
}

/// Derived rules and timer conditions are type-checked against the variables the derivation runner hands over
/// (the record's fields, `now`, `participations`, and `deadline` for timers), not only parsed.
#[test]
fn derived_rules_and_timers_are_type_checked() {
    const DERIVED: &str = "      when: \"now >= starts_at\"";
    for (to, needle) in [
        (
            "      when: \"now >= startz_at\"",
            "unknown variable `startz_at`",
        ),
        ("      when: \"now >= title\"", "timestamp"),
        ("      when: \"title\"", "not a boolean"),
        (
            "      when: \"participations.exists(p, p.joind)\"",
            "has no field `joind`",
        ),
        (
            "      when: \"deadline > now\"",
            "unknown variable `deadline`",
        ),
    ] {
        refused(OCC, DERIVED, to, needle);
    }
    const TIMER: &str = "p.joined_at <= deadline)\"";
    for (to, needle) in [
        ("p.joined_at <= deadlin)\"", "unknown variable `deadlin`"),
        ("p.joined_at <= title)\"", "timestamp"),
    ] {
        refused(OCC, TIMER, to, needle);
    }
}

/// `version` is the kernel's column: no blueprint field, command field or update field may take the name.
#[test]
fn version_is_a_kernel_column() {
    refused(
        OCC,
        "  - { name: overridden, type: bool, default: false, label: field.occurrence.overridden }",
        "  - { name: overridden, type: bool, default: false, label: field.occurrence.overridden }\n  - { name: version, type: int, label: field.common.id }",
        "version",
    );
}

/// A matcher is refused at load when its proposals could be created on the generic edge, a weight has no declared
/// int key, or its accept or take could run alone (review of feat/matching, F1 and F3).
#[test]
fn matcher_refusals_at_load() {
    const P: &str = "packs/tutoring/blueprints/proposal.yaml";
    const C: &str = "packs/tutoring/blueprints/capacity.yaml";
    const M: &str = "packs/tutoring/matching.yaml";
    let cases: &[(Edit, &str)] = &[
        (
            (
                P,
                "  module_only: true\n  fields: [site_id, title",
                "  fields: [site_id, title",
            ),
            "create must be module_only",
        ),
        (
            (
                M,
                "weight_key: matching.weight.same_site",
                "weight_key: matching.weight.nope",
            ),
            "is not a declared int key",
        ),
        (
            (
                M,
                "weight_key: matching.weight.same_site",
                "weight_key: tenant.time_zone",
            ),
            "is not a declared int key",
        ),
        (
            (
                P,
                "    module_only: true\n    fields: [engagement_id]",
                "    fields: [engagement_id]",
            ),
            "must be module_only",
        ),
        (
            (
                C,
                "    module_only: true\n    inputs:\n      - { name: count",
                "    inputs:\n      - { name: count",
            ),
            "must be module_only",
        ),
    ];
    tutoring_edited(&[], &[]).expect("the unedited pack loads");
    for (edit, want) in cases {
        let e = tutoring_edited(&[*edit], &[]).expect_err(want);
        assert!(e.to_string().contains(want), "{e} does not mention {want}");
    }
}

/// A matcher's `compatibility:` is refused at load unless it names a declared principal, a person entity with a
/// filterable party, the request field of every side but the searched one, and boolean rules over the sides with a
/// bool key each (k-match-compatibility, ADR 022 amendment 4).
#[test]
fn matcher_compatibility_refusals_at_load() {
    const M: &str = "packs/tutoring/matching.yaml";
    let with = |from: &'static str, to: &'static str| [(M, from, to)];
    let cases: &[([Edit; 1], &str)] = &[
        (
            with("principal: matching", "principal: nobody"),
            "nobody is not a declared principal",
        ),
        (
            with("party: actor_id, items", "party: first_name, items"),
            "individual.first_name",
        ),
        (
            with(
                "field: subject_ids, entity: ref_item",
                "field: gender, entity: ref_item",
            ),
            "items subjects: gender is not a json field of the person",
        ),
        (
            with("items: { subjects:", "items: { gender:"),
            "items gender: the person has a field of that name",
        ),
        (
            with("items: { subjects:", "items: { updated_at:"),
            "items updated_at: the person has a field of that name",
        ),
        (
            with(
                "field: subject_ids, entity: ref_item",
                "field: subject_ids, entity: ghost",
            ),
            "items subjects: ",
        ),
        (
            with(
                "provider_without_subject: matching.provider_without_subject",
                "provider_without_subject: no.such_key",
            ),
            "params provider_without_subject: no.such_key is not a declared key",
        ),
        (
            with(
                "request: { beneficiary: beneficiary_id }",
                "request: { beneficiary: beneficiary_id, provider: beneficiary_id }",
            ),
            "side provider is the one searched",
        ),
        (
            with("request: { beneficiary: beneficiary_id }", "request: {}"),
            "side beneficiary has no request field",
        ),
        (
            with(
                "request: { beneficiary: beneficiary_id }",
                "request: { beneficiary: site_id }",
            ),
            "request.site_id is not a required uuid request field",
        ),
        (
            with(
                "beneficiary.gender == 'male'\" }",
                "tutor.gender == 'male'\" }",
            ),
            "rule gender",
        ),
        (
            with(
                "when: \"provider.gender != 'male' || beneficiary.gender == 'male'\"",
                "when: \"provider.gender\"",
            ),
            "rule gender",
        ),
        (
            with(
                "request: { beneficiary: beneficiary_id }",
                "request: { beneficiary: beneficiary_id, tutor: beneficiary_id }",
            ),
            "tutor is not a side",
        ),
        (
            with(
                "request: { beneficiary: beneficiary_id }",
                "request: { beneficiary: title }",
            ),
            "request.title is not a required uuid request field",
        ),
        (
            with(
                "      rules:\n",
                "      rules:\n        - { name: gender, setting: matching.rule.gender, when: \"true\" }\n",
            ),
            "rule gender is declared twice",
        ),
        (
            with(
                "setting: matching.rule.gender",
                "setting: matching.weight.same_site",
            ),
            "is not a declared bool key",
        ),
    ];
    for (edits, want) in cases {
        let e = tutoring_edited(edits, &[]).expect_err(want);
        assert!(e.to_string().contains(want), "{e} does not mention {want}");
    }
    let shadow = tutoring_edited(
        &[
            (
                M,
                "        - name: beneficiary\n          outcome:",
                "        - name: params\n          outcome:",
            ),
            (
                M,
                "request: { beneficiary: beneficiary_id }",
                "request: { params: beneficiary_id }",
            ),
        ],
        &[],
    )
    .expect_err("a side named params");
    assert!(
        shadow.to_string().contains("a side named params"),
        "{shadow}"
    );
    // No write check, or one on another entity only: the outcome's writes would not be judged.
    for to in ["write_checks: []", "write_checks: [proposal]"] {
        let unchecked = tutoring_edited(
            &[(
                "packs/tutoring/modules/matching.yaml",
                "write_checks: [engagement]",
                to,
            )],
            &[],
        )
        .expect_err(&format!("{to}: loads with no write check on engagement"));
        assert!(
            unchecked
                .to_string()
                .contains("module matching has no write check on engagement"),
            "{to}: {unchecked}"
        );
    }
    let none = tutoring_edited(
        &[
            (M, "      rules:\n", "      rules: []\n"),
            (M, "        - { name: active,", "        # { name: active,"),
            (
                M,
                "        - { name: profile,",
                "        # { name: profile,",
            ),
            (M, "        - { name: gender,", "        # { name: gender,"),
            (M, "        - { name: level,", "        # { name: level,"),
            (
                M,
                "        - { name: subject,",
                "        # { name: subject,",
            ),
        ],
        &[],
    )
    .expect_err("no rule");
    assert!(none.to_string().contains("no rule is declared"), "{none}");
}

/// A matcher's `holds:` is refused at load when a side names no filterable party field, a place count or a ledger
/// field is wrong, or the live outcome reads a request.
#[test]
fn matcher_holds_refusals_at_load() {
    const M: &str = "packs/tutoring/matching.yaml";
    let cases: &[(Edit, &str)] = &[
        (
            (M, "outcome: provider_id\n", "outcome: title\n"),
            "engagement.title is not of type Uuid",
        ),
        (
            (M, "proposal: provider_id\n", "proposal: score\n"),
            "proposal.score is not of type Uuid",
        ),
        (
            (M, "places: 1\n", "places: 0\n"),
            "places must be at least 1",
        ),
        (
            (M, "places: slots\n", "places: note\n"),
            "capacity.note is not of type Int",
        ),
        (
            (M, "places: slots\n", "places: nope\n"),
            "capacity.nope is not a field",
        ),
        (
            (
                M,
                "request: [weekday, start_minute, end_minute]\n",
                "request: [weekday, start_minute, nope]\n",
            ),
            "slot request field nope",
        ),
        (
            (
                M,
                "request: [weekday, start_minute, end_minute]\n",
                "request: [weekday, start_minute]\n",
            ),
            "constraint overlaps",
        ),
        (
            (
                M,
                "when: \"candidate.status in ['active', 'paused']\"",
                "when: \"candidate.starts_on <= request.starts_on\"",
            ),
            "constraint live_pair",
        ),
        (
            (M, "- name: beneficiary\n", "- name: provider\n"),
            "side provider is declared twice",
        ),
        (
            (
                M,
                "request: [weekday, start_minute, end_minute, starts_on]",
                "request: [weekday, start_minute, end_minute, nope]",
            ),
            "find request field nope",
        ),
        (
            (
                M,
                "request: [weekday, start_minute, end_minute, starts_on]",
                "request: [weekday, start_minute, end_minute]",
            ),
            "constraint valid_on_start",
        ),
        (
            (M, "party: actor_id\n", "party: first_name\n"),
            "individual.first_name is not of type Uuid",
        ),
        (
            (
                M,
                "when: \"candidate.kind == 'learner' && candidate.status == 'active'\"",
                "when: \"candidate.kind == request.weekday\"",
            ),
            "constraint pupil",
        ),
    ];
    for (edit, want) in cases {
        let e = tutoring_edited(&[*edit], &[]).expect_err(want);
        assert!(e.to_string().contains(want), "{e} does not mention {want}");
    }
}

/// The tutoring pack declares a journey per audience (ADR 032), in order; another format is refused.
#[test]
fn onboarding_journeys_load() {
    let m = tutoring_edited(&[], &[]).expect("the tutoring pack loads");
    let ids: Vec<&str> = m
        .onboarding
        .journeys
        .iter()
        .map(|j| j.id.as_str())
        .collect();
    assert_eq!(ids, ["guardian", "remote_tutor", "in_person_tutor"]);
    let g = m.onboarding.journey("guardian").expect("guardian journey");
    assert_eq!(g.steps.len(), 4, "the guardian journey lost a step");
    let e = tutoring_edited(
        &[(
            "packs/tutoring/onboarding.yaml",
            "format: onboarding/1",
            "format: onboarding/9",
        )],
        &[],
    )
    .expect_err("an unknown onboarding format loads");
    assert!(e.to_string().contains("format onboarding/9"), "{e}");
}

/// ADR 050 point 5: when a person is erased, their initials and the place go; the row stays to say a version was
/// signed. The door's own test reads goes-or-stays from the pack, so this pins the pack's choice.
#[test]
fn an_erased_signer_loses_their_initials_and_place() {
    let m = tutoring_edited(&[], &[]).expect("the tutoring pack loads");
    let e = m
        .blueprint("commitment_signature")
        .and_then(|b| b.erase.as_ref())
        .expect("an erase decision");
    for way in &e.of {
        for f in ["initials", "place"] {
            assert!(
                way.clear.iter().any(|c| c == f) && !e.stays.iter().any(|s| s == f),
                "ERASED SIGNER: {f} stays when the person is erased"
            );
        }
    }
    assert!(!e.of.is_empty(), "nobody's erasure reaches a signature");
}

/// A sign step (ADR 050) is the person's alone and names a signature entity that nothing changes: created by a module
/// only, no update field, no command, no lifecycle, the signature shape and a `ref` to the subject, a declared int
/// setting for its version. Anything else is refused at load.
#[test]
fn onboarding_sign_steps_load() {
    const O: &str = "packs/tutoring/onboarding.yaml";
    const S: &str = "packs/tutoring/blueprints/commitment_signature.yaml";
    let m = tutoring_edited(&[], &[]).expect("the tutoring pack loads");
    let g = m.onboarding.journey("in_person_tutor").expect("declared");
    let sign = g
        .steps
        .iter()
        .find(|s| s.kind == StepKind::Sign)
        .and_then(|s| s.sign.as_ref());
    assert_eq!(
        sign.map(|d| (d.entity.as_str(), d.in_person)),
        Some(("commitment_signature", true))
    );
    let cases: &[((&str, &str, &str), &str)] = &[
        (
            (
                O,
                "by: [subject], kind: sign",
                "by: [subject, staff], kind: sign",
            ),
            "a signature is by the subject only",
        ),
        (
            (O, "kind: sign,", "kind: accept,"),
            "only a signing step has signatures",
        ),
        (
            (O, "record: individual_id", "record: person_id"),
            "commitment_signature.person_id is no ref to individual",
        ),
        (
            (
                O,
                "version: onboarding.commitments_version",
                "version: tenant.time_zone",
            ),
            "tenant.time_zone is no declared int setting",
        ),
        (
            (
                O,
                "sign: { entity: commitment_signature",
                "sign: { entity: individual",
            ),
            "individual.individual_id is no ref",
        ),
        (
            (
                S,
                "create:\n  module_only: true",
                "create:\n  fields: [individual_id, person_id]",
            ),
            "signature is created by others than a module",
        ),
        (
            (
                S,
                "update:\n  module_only: true\n  fields: []",
                "update:\n  module_only: true\n  fields: [initials]",
            ),
            "signature can be changed",
        ),
        (
            (
                S,
                "update:\n  module_only: true",
                "update:\n  module_only: false",
            ),
            "signature can be changed",
        ),
        (
            (
                S,
                "{ name: place, type: text, nullable: true,",
                "{ name: place, type: text,",
            ),
            "signature has no nullable Text field place",
        ),
        (
            (
                S,
                "{ name: commitments_version, type: int, label",
                "{ name: commitments_version, type: int, nullable: true, label",
            ),
            "signature has no required Int field commitments_version",
        ),
        (
            (
                O,
                "kind: sign,\n          sign: { entity: commitment_signature, record: individual_id, version: onboarding.commitments_version, in_person: false } }",
                "kind: sign }",
            ),
            "a signing step names its signatures",
        ),
    ];
    for (edit, want) in cases {
        let e = tutoring_edited(&[*edit], &[]).expect_err(want);
        assert!(e.to_string().contains(want), "{e} does not mention {want}");
    }
    // A command on the entity changes it: refused like an update field (added on the loaded manifest, as a
    // command of its own would need a lifecycle to load at all).
    let mut cmd = m.clone();
    let b = cmd
        .blueprints
        .iter_mut()
        .find(|b| b.entity == "commitment_signature")
        .expect("declared");
    let any = m
        .blueprint("individual")
        .and_then(|b| b.commands.get("onboarding_step"))
        .cloned();
    b.commands.insert("redo".into(), any.expect("a command"));
    let e = crate::onboarding::validate(&cmd).expect_err("a command on the signatures");
    assert!(e.contains("signature can be changed"), "{e}");
    // A lifecycle moves a row from state to state, and an edge field rewrites its links: both change a signature.
    let edited = |f: &dyn Fn(&mut crate::model::Blueprint)| {
        let mut e = m.clone();
        let b = e
            .blueprints
            .iter_mut()
            .find(|b| b.entity == "commitment_signature")
            .expect("declared");
        f(b);
        crate::onboarding::validate(&e)
    };
    let lifecycle = m
        .blueprint("availability")
        .and_then(|b| b.lifecycle.clone());
    assert!(lifecycle.is_some(), "an availability has a lifecycle");
    let e =
        edited(&|b| b.lifecycle = lifecycle.clone()).expect_err("a lifecycle on the signatures");
    assert!(e.contains("signature can be changed"), "LIFECYCLE: {e}");
    let e = edited(&|b| {
        if let Some(u) = b.update.as_mut() {
            u.edge_fields = Some(vec!["individual_id".into()]);
        }
    })
    .expect_err("an edge field on the signatures");
    assert!(e.contains("signature can be changed"), "EDGE FIELD: {e}");
    assert_eq!(edited(&|_| {}), Ok(()), "the signatures as declared load");
}

/// The hand-in checks (#120) load when they name journeys with an acceptance or a review, the subject's fields with
/// their types, a slot entity of the window shape with an offered option and a current state, and (if any) two
/// declared int settings; anything else is refused at load.
#[test]
fn onboarding_hand_in_checks_load() {
    const O: &str = "packs/tutoring/onboarding.yaml";
    const H: &str = "hand_in:\n  journeys: [remote_tutor, in_person_tutor]\n  wanted: pupils_wanted\n  programmes: programme_ids\n  modes: { field: modes, remote: remote, in_person: in_person }\n  slots: { entity: availability, owner: party_id, programme: programme_id, offered: available, current: active }\n  in_person_hours: { start: occurrence.related_read_max, end: series.max_occurrences }\njourneys:\n";
    // The pack's own block, replaced by `H` (which names stand-in settings for the hours).
    const PACK: &str = "hand_in:\n  journeys: [remote_tutor, in_person_tutor]\n  wanted: pupils_wanted\n  programmes: programme_ids\n  modes: { field: modes, remote: remote, in_person: in_person }\n  slots: { entity: availability, owner: party_id, programme: programme_id, offered: available, current: active }\n  in_person_hours: { start: person.slot_hours_start, end: person.slot_hours_end }\njourneys:\n";
    let with = |from: &str, to: &str| {
        assert!(H.contains(from), "{from} is not in the block");
        tutoring_edited(&[(O, PACK, H.replace(from, to).as_str())], &[])
    };
    let m = with("", "").expect("the hand-in checks load");
    let h = m.onboarding.hand_in.as_ref().expect("declared");
    assert_eq!(h.journeys, ["remote_tutor", "in_person_tutor"]);
    assert_eq!(
        (
            h.slots.entity.as_str(),
            h.slots.offered.as_str(),
            h.in_person_hours.as_ref().map(|x| x.end.as_str())
        ),
        ("availability", "available", Some("series.max_occurrences"))
    );
    let bare = with(
        "  in_person_hours: { start: occurrence.related_read_max, end: series.max_occurrences }\n",
        "",
    )
    .expect("the hours are optional");
    assert_eq!(
        bare.onboarding.hand_in.map(|h| h.in_person_hours),
        Some(None)
    );
    let cases: &[((&str, &str), &str)] = &[
        (
            ("[remote_tutor, in_person_tutor]", "[remote_tutor, nope]"),
            "the profile checks: journey nope is not declared",
        ),
        (
            ("[remote_tutor, in_person_tutor]", "[]"),
            "the profile checks: it names no journey",
        ),
        (
            ("wanted: pupils_wanted", "wanted: first_name"),
            "individual has no Int field first_name",
        ),
        (
            ("programmes: programme_ids", "programmes: programme_id"),
            "individual has no Json field programme_id",
        ),
        (
            ("field: modes", "field: kind"),
            "individual has no Json field kind",
        ),
        (
            ("entity: availability", "entity: classroom"),
            "classroom has no Uuid field party_id",
        ),
        (
            ("remote: remote", "remote: remot"),
            "remot is no option of individual.modes",
        ),
        (
            ("in_person: in_person", "in_person: onsite"),
            "onsite is no option of individual.modes",
        ),
        (
            ("in_person: in_person", "in_person: remote"),
            "both modes are remote",
        ),
        (
            ("programme: programme_id", "programme: note"),
            "availability has no Uuid field note",
        ),
        (
            ("owner: party_id", "owner: weekday"),
            "availability has no Uuid field weekday",
        ),
        (
            (
                "entity: availability, owner: party_id",
                "entity: series, owner: provider_id",
            ),
            "series has no Text field weekday",
        ),
        (
            (
                "start: occurrence.related_read_max",
                "start: tenant.time_zone",
            ),
            "tenant.time_zone is no declared int setting",
        ),
        (
            ("offered: available", "offered: busy"),
            "busy is no option of availability.kind",
        ),
        (
            ("current: active", "current: live"),
            "live is no state of availability",
        ),
        (
            ("end: series.max_occurrences", "end: nope.key"),
            "nope.key is no declared int setting",
        ),
    ];
    for (edit, want) in cases {
        let e = with(edit.0, edit.1).expect_err(want);
        assert!(e.to_string().contains(want), "{e} does not mention {want}");
    }
    // Refused by the journey's own checks first in YAML, so changed on the loaded manifest.
    let h = m.onboarding.hand_in.clone().expect("declared");
    let journey = |id: &str, m: &crate::Manifest| -> usize {
        m.onboarding
            .journeys
            .iter()
            .position(|j| j.id == id)
            .expect(id)
    };
    let mut cut = m.clone();
    let i = journey("remote_tutor", &cut);
    cut.onboarding.journeys[i].steps.truncate(1);
    let e = crate::onboarding::hand_in(&cut, &h).expect_err("a journey with only its meeting");
    assert_eq!(
        e, "journey remote_tutor has no acceptance or review to check at",
        "a journey with only its meeting"
    );
    let mut two = m.clone();
    let i = journey("in_person_tutor", &two);
    two.onboarding.journeys[i].subject = "learner".into();
    let e = crate::onboarding::hand_in(&two, &h).expect_err("two subjects");
    assert_eq!(e, "its journeys have more than one subject", "two subjects");
}

/// Onboarding journeys (ADR 032): each declaration error is refused at load, naming what is wrong.
#[test]
fn onboarding_refusals_at_load() {
    const O: &str = "packs/tutoring/onboarding.yaml";
    let rules = "- { id: rules, label: onboarding.step.rules, done: rules_accepted_on, after: [info_meeting], by: [subject], kind: accept }";
    let cases: &[(Edit, &str)] = &[
        (
            (
                O,
                "subject: individual\n    actor: actor_id\n    when: \"record.kind == 'guardian'\"",
                "subject: nope\n    actor: actor_id\n    when: \"record.kind == 'guardian'\"",
            ),
            "subject nope is not an entity",
        ),
        (
            (
                O,
                "when: \"record.kind == 'guardian'\"",
                "when: \"record.kind\"",
            ),
            "journey guardian: when",
        ),
        (
            (
                O,
                "when: \"record.kind == 'guardian'\"",
                "when: \"record.nope == 'guardian'\"",
            ),
            "journey guardian: when",
        ),
        (
            (
                O,
                rules,
                "- { id: rules, label: onboarding.step.rules, done: first_name, after: [info_meeting], by: [subject], kind: accept }",
            ),
            "first_name is not a nullable date field",
        ),
        (
            (
                "packs/tutoring/blueprints/individual.yaml",
                "    fields: [info_meeting_on, rules_accepted_on, record_validated_on, contract_signed_on, certificate_on]\n",
                "    fields: [info_meeting_on, rules_accepted_on, contract_signed_on, certificate_on]\n",
            ),
            "step validation: record_validated_on is written by no module-only command of individual",
        ),
        (
            (
                O,
                rules,
                "- { id: rules, label: onboarding.step.rules, done: info_meeting_on, after: [info_meeting], by: [subject], kind: accept }",
            ),
            "info_meeting_on records another step too",
        ),
        (
            (
                O,
                rules,
                "- { id: rules, label: onboarding.step.rules, done: rules_accepted_on, after: [validation], by: [subject], kind: accept }",
            ),
            "after validation is not an earlier step",
        ),
        (
            (
                O,
                rules,
                "- { id: rules, label: onboarding.step.rules, done: rules_accepted_on, after: [info_meeting], by: [subject, staff], kind: accept }",
            ),
            "an acceptance is by the subject only",
        ),
        (
            (
                O,
                rules,
                "- { id: rules, label: onboarding.step.rules, done: rules_accepted_on, after: [info_meeting], by: [], kind: accept }",
            ),
            "by names no one",
        ),
        (
            (
                O,
                rules,
                "- { id: rules, label: onboarding.step.rules, done: rules_accepted_on, after: [info_meeting], by: [subject], kind: form }",
            ),
            "a form writes no field",
        ),
        (
            (
                O,
                rules,
                "- { id: rules, label: onboarding.step.rules, done: rules_accepted_on, after: [info_meeting], by: [subject], kind: form, fields: [actor_id] }",
            ),
            "field actor_id is not a writable field",
        ),
        (
            (
                O,
                rules,
                "- { id: rules, label: onboarding.step.rules, done: rules_accepted_on, after: [info_meeting], by: [subject], kind: accept, fields: [phone] }",
            ),
            "only a form writes fields",
        ),
        (
            (
                O,
                "done: record_validated_on, after: [rules], by: [staff], kind: review",
                "done: record_validated_on, after: [rules], by: [subject], kind: review",
            ),
            "a review is by staff only",
        ),
        (
            (
                O,
                "when: \"steps.validation\" }\n      - { id: to_validate, label: onboarding.status.to_validate, when: \"steps.rules\" }",
                "when: \"steps.nope\" }\n      - { id: to_validate, label: onboarding.status.to_validate, when: \"steps.rules\" }",
            ),
            "status active",
        ),
        (
            (
                O,
                "when: \"steps.rules\" }\n      - { id: pre_registered, label: onboarding.status.pre_registered, when: \"true\" }",
                "when: \"steps.rules\" }",
            ),
            "the last status rule must be `true`",
        ),
        (
            (O, "  - id: remote_tutor\n", "  - id: guardian\n"),
            "journey guardian declared twice",
        ),
        // The person's own form setting the date of the staff review.
        (
            (
                O,
                rules,
                "- { id: rules, label: onboarding.step.rules, done: rules_accepted_on, after: [info_meeting], by: [subject], kind: accept }\n      - { id: profile, label: onboarding.step.rules, done: certificate_on, after: [rules], by: [subject], kind: form, fields: [record_validated_on] }",
            ),
            "field record_validated_on records a step",
        ),
        // A staff form setting the date of the person's acceptance.
        (
            (
                O,
                rules,
                "- { id: rules, label: onboarding.step.rules, done: rules_accepted_on, after: [info_meeting], by: [subject], kind: accept }\n      - { id: profile, label: onboarding.step.rules, done: certificate_on, after: [rules], by: [staff], kind: form, fields: [rules_accepted_on] }",
            ),
            "field rules_accepted_on records a step",
        ),
    ];
    for (edit, want) in cases {
        let e = tutoring_edited(&[*edit], &[]).expect_err(want);
        assert!(e.to_string().contains(want), "{e} does not mention {want}");
    }
}

// Lifecycle variants (ADR 018, planning step 9): fields fixed at creation choose one lifecycle per record.

fn occ_lifecycle(kind: &str, mode: &str) -> Lifecycle {
    let m = tutoring();
    let occ = m.blueprint("occurrence").expect("occurrence");
    let t = occ.variant_targets(|f| match f {
        "kind" => Some(kind),
        "delivery_mode" => Some(mode),
        _ => None,
    });
    occ.variant_for(&t)
        .expect("one variant")
        .expect("lifecycle")
        .lifecycle
}

/// A rule's `when` names the rows it is about from what every reader sees; anything else would tell a hidden value by
/// who is refused.
#[test]
fn a_rule_when_reads_visible_fields_of_the_row_only() {
    const PART: &str = "packs/tutoring/blueprints/participation.yaml";
    const RULE: &str = "  - { when: \"record.absence_reason == 'other' || record.absence_reason_code == 'other'\",";
    const ON: &str = "refused: participation.absence_note_required, on_set: [absence_reason, absence_reason_id, attendance_note] }";
    for (from, to, needle) in [
        (
            RULE,
            "  - { when: \"record.attendance_note != null\",",
            "when: reads internal field attendance_note",
        ),
        (
            RULE,
            "  - { when: \"before.attendance_note != null\",",
            "when: reads internal field attendance_note",
        ),
        (
            RULE,
            "  - { when: \"related.occurrence.status == 'done'\",",
            "when: the rule reads a related record",
        ),
        (RULE, "  - { when: \"record.absence_reason\",", "when: "),
        (
            RULE,
            "  - { when: \"record['attendance_note'] != null\",",
            "when: the condition uses record other than as record.<field>",
        ),
        (
            RULE,
            "  - { when: \"[before].exists(b, b.attendance_note != null)\",",
            "when: the condition uses before other than as before.<field>",
        ),
        (
            ON,
            "refused: participation.absence_note_required }",
            "when: needs on_set",
        ),
    ] {
        refused(PART, from, to, needle);
    }
    refused(
        PART,
        "require: \"record.attendance_note != null",
        "require: \"related.occurrence.status != 'done' && record.attendance_note != null",
        "when: the rule reads a related record",
    );
    refused(
        PART,
        "require: \"record.attendance_note != null",
        "require: \"record['attendance_note'] != null",
        "when: require uses record other than as record.<field>",
    );
}

#[test]
fn variants_choose_a_lifecycle_per_kind_and_mode() {
    // One state list across variants (lists and metrics span them), different transitions.
    for (kind, mode) in [
        ("tutorial", "remote"),
        ("tutorial", "in_person"),
        ("meeting", "remote"),
        ("meeting", "in_person"),
        ("field_event", "remote"),
        ("field_event", "in_person"),
    ] {
        let lc = occ_lifecycle(kind, mode);
        assert!(lc.has_state("beneficiary_absent"), "{kind} {mode}");
        assert!(
            lc.allows("done", "archived", CauseName::User),
            "{kind} {mode}: shared transition"
        );
        assert_eq!(
            lc.allows("planned", "beneficiary_absent", CauseName::Timer),
            kind != "field_event",
            "{kind} {mode}: a field event has no absent beneficiary"
        );
    }
    let m = tutoring();
    let occ = m.blueprint("occurrence").unwrap();
    let chosen = |k: &'static str, md: &'static str| {
        let t = occ.variant_targets(move |f| match f {
            "kind" => Some(k),
            "delivery_mode" => Some(md),
            _ => None,
        });
        occ.derived_of(occ.variant_for(&t).unwrap().as_ref())
            .unwrap()
            .at
            .clone()
    };
    assert_eq!(
        chosen("tutorial", "in_person"),
        ["starts_at", "closes_at"],
        "settled after the overrun grace"
    );
    assert_eq!(
        chosen("tutorial", "remote"),
        [
            "opens_at",
            "starts_at",
            "provider_due_at",
            "pupil_due_at",
            "ends_at"
        ],
        "opens with the room"
    );
    assert_eq!(
        chosen("field_event", "remote"),
        ["starts_at", "closes_at"],
        "settled after the grace"
    );
    assert_eq!(
        chosen("meeting", "in_person"),
        ["starts_at", "closes_at"],
        "attendance is taken on site"
    );
    assert_eq!(
        chosen("meeting", "remote"),
        ["opens_at", "starts_at", "ends_at"],
        "opens before the start"
    );
    assert!(
        occ.fixes_variant("kind")
            && occ.fixes_variant("delivery_mode")
            && !occ.fixes_variant("title")
    );
    // A value outside the options finds no variant (the kernel answers `lifecycle.no_variant`).
    let t = occ.variant_targets(|f| (f == "kind").then_some("webinar"));
    assert!(occ.variant_for(&t).is_err());
}

#[test]
fn variant_fields_are_fixed_typed_and_known_to_the_vocabulary() {
    // Fixed at creation: no update allow-list and no command may write one.
    refused(
        OCC,
        "update: { module_only: true }",
        "update: { module_only: true, fields: [title, kind] }",
        "fixed at creation; remove it from update.fields",
    );
    refused(
        OCC,
        "      overridden: \"true\"",
        "      overridden: \"true\"\n      delivery_mode: \"'remote'\"",
        "command cancel sets it",
    );
    refused(
        OCC,
        "{ name: kind, type: text, default: tutorial,",
        "{ name: kind, type: text, nullable: true, default: tutorial,",
        "not a non-null text field with options",
    );
    // Every option of a `by` field is a value of its dimension: `mode` takes the learner's modes.
    let e = tutoring_with_all(&[
        (
            OCC,
            "rules: { options: [in_person, remote] } }",
            "rules: { options: [in_person, remote, hybrid] } }",
        ),
        (
            "packs/tutoring/i18n/en.yaml",
            "option.occurrence.delivery_mode.remote: \"Remote\"\n",
            "option.occurrence.delivery_mode.remote: \"Remote\"\noption.occurrence.delivery_mode.hybrid: \"Hybrid\"\n",
        ),
    ])
    .expect_err("an option outside the vocabulary");
    assert!(
        e.to_string().contains(
            "allows hybrid, which is not a mode value of targets.yaml (config.unknown_target)"
        ),
        "{e}"
    );
    // Only record dimensions: the audience and the platform describe a request, never a record.
    refused(
        OCC,
        "by: { kind: kind, mode: delivery_mode }",
        "by: { kind: kind, audience: delivery_mode }",
        "audience is not a record dimension",
    );
    refused(
        OCC,
        "- applies_when: { kind: meeting }",
        "- applies_when: { kind: meeting, programme: mentoring }",
        "programme is not one of variants.by",
    );
}

#[test]
fn every_value_combination_finds_exactly_one_variant() {
    // A gap: a field event in person would have no lifecycle.
    refused(
        OCC,
        "- applies_when: { kind: field_event }",
        "- applies_when: { kind: field_event, mode: remote }",
        "{ mode: in_person, kind: field_event } -> occurrence: no lifecycle variant",
    );
    // A tie: a field event in person matches two entries naming one dimension each; order never decides.
    refused(
        OCC,
        "    # Remote meeting:",
        "    - applies_when: { mode: in_person }\n    # Remote meeting:",
        "config.ambiguous_target",
    );
}

#[test]
fn variant_declarations_are_checked() {
    refused(
        OCC,
        "    - applies_when: { kind: meeting }\n      transitions:\n",
        "    - applies_when: { kind: meeting }\n      transitions:\n        - { from: planned, to: postponed, by: [timer] }\n",
        "unknown state postponed",
    );
    // No dead declarations: a transition may not leave a state the variant never reaches. Commands reach states
    // in every variant (`absent_beneficiary` reaches beneficiary_absent, its guard aside), so the case points that
    // command elsewhere: a field event then never reaches beneficiary_absent, and a transition out of it is dead.
    let e = tutoring_with_all(&[
        (
            OCC,
            "    to: beneficiary_absent\n    by: [user]\n    inputs:",
            "    to: provider_absent\n    by: [user]\n    inputs:",
        ),
        (
            OCC,
            "    - applies_when: { kind: field_event }\n      transitions:\n",
            "    - applies_when: { kind: field_event }\n      transitions:\n        - { from: beneficiary_absent, to: done, by: [timer] }\n",
        ),
    ])
    .expect_err("a dead declaration is refused");
    assert!(
        e.to_string()
            .contains("leaves a state the variant never reaches"),
        "{e}"
    );
    refused(
        OCC,
        "            when: \"now >= opens_at\"",
        "            when: \"now >= opens_at\"\n          - state: postponed\n            when: \"true\"",
        "derived: unknown state postponed",
    );
    // Variant rules are typed like the blueprint's: `related` names declared relations only.
    refused(
        OCC,
        "related.children.exists(",
        "related.helpers.exists(",
        "derived rule done",
    );
}

#[test]
fn instants_are_a_timestamp_plus_a_declared_offset() {
    refused(
        OCC,
        "{ name: closes_at, field: ends_at,",
        "{ name: title, field: ends_at,",
        "the name of a field or variable",
    );
    refused(
        OCC,
        "{ name: closes_at, field: ends_at,",
        "{ name: closes_at, field: title,",
        "title is not a timestamp field",
    );
    refused(
        OCC,
        "offset_key: occurrence.overrun_grace_minutes }",
        "offset_key: occurrence.no_such_key }",
        "is not a declared int key",
    );
    refused(
        OCC,
        "at: [starts_at, closes_at]\n        rules:\n          - state: done\n            when: \"now >= closes_at\"",
        "at: [starts_at, later_at]\n        rules:\n          - state: done\n            when: \"now >= closes_at\"",
        "later_at is neither a timestamp field nor a declared instant",
    );
}

/// An automation's condition reads a parent of its record through a fixed link, one of its plain fields: never a list
/// or a link read as the principal, whose answer would depend on what it may see, nor an internal field.
#[test]
fn an_automation_condition_reads_a_fixed_parent_only() {
    const FILE: &str = "packs/tutoring/automations.yaml";
    let of = "related.occurrence.status != 'cancelled'";
    for (to, needle) in [
        (
            "related.scores.exists(s, s.score != null)",
            "when: scores is no single read: kernel relation",
        ),
        (
            "related.subject_1.status == 'active'",
            "when: subject_1 is no single read: kernel relation",
        ),
        (
            "related.session.status == 'planned'",
            "when: session is no single read: kernel relation",
        ),
        (
            "related.occurrence.stat == 'x'",
            "when: stat is not a field of occurrence",
        ),
        (
            "related.occurrence != null",
            "when: the whole record is not a field of occurrence",
        ),
    ] {
        refused(FILE, of, to, needle);
    }
    // A parent's internal field: its reader could tell it from whether the run is on the trail.
    let src = tutoring_sources();
    let patched = src.files.iter().map(|(p, t)| {
        let t = match *p {
            FILE => t.replace(of, "related.report.homework != null"),
            "packs/tutoring/blueprints/report.yaml" => t.replace(
                "    status: { field: status, kind: string }\n",
                "    status: { field: status, kind: string }\n  internal: [homework]\n",
            ),
            _ => t.to_string(),
        };
        (*p, t)
    });
    let files: Vec<(&str, String)> = patched.collect();
    let e = Manifest::from_sources(&Sources {
        files: files.iter().map(|(p, t)| (*p, t.as_str())).collect(),
    })
    .expect_err("no refusal: a parent's internal field")
    .to_string();
    assert!(
        e.contains("when reads internal field report.homework"),
        "{e}"
    );
}

/// A command's pause on a record is counted from the instant the command itself stamps, by a declared number of minutes.
#[test]
fn a_commands_pause_is_its_own_stamp_and_a_declared_number() {
    let since = "since: reminded_at,";
    let key = "within_key: report.remind_pause_minutes,";
    let code = "refused: report_section.reminded_lately }";
    for (from, to, needle) in [
        (
            since,
            "since: due_at,",
            "not_again: due_at is not set to now by it",
        ),
        (
            key,
            "within_key: report.reminded_by,",
            "report.reminded_by is no key of 0 minutes or more",
        ),
        (
            key,
            "within_key: report.nope,",
            "report.nope is no key of 0 minutes or more",
        ),
        (
            key,
            "within_key: report.section_due_days,",
            "report.section_due_days is no key of 0 minutes or more",
        ),
        (
            code,
            "refused: report_section.nope }",
            "reason report_section.nope is not declared",
        ),
    ] {
        refused(SECTION, from, to, needle);
    }
    // Below 0 the pause would be over before it began.
    refused(
        "packs/core/config-registry.yaml",
        "    default: 1440\n    min: 60\n    max: 43200\n    scopes: [platform, pack, tenant]\n    consumers: [kernel]\n    label: config.report.remind_pause_minutes\n",
        "    default: 1440\n    min: -60\n    max: 43200\n    scopes: [platform, pack, tenant]\n    consumers: [kernel]\n    label: config.report.remind_pause_minutes\n",
        "report.remind_pause_minutes is no key of 0 minutes or more",
    );
}

/// A command that honours a person's choice names them by a uuid of the record, and a choice that has a default.
#[test]
fn a_command_honours_a_declared_choice() {
    let who = "who: author_id\n";
    let field = "field: report_reminders }\n      refused: report_section.reminders_off";
    for (from, to, needle) in [
        (who, "who: subject\n", "honours: subject is no uuid field"),
        (who, "who: nope\n", "honours: nope is no uuid field"),
        (
            field,
            "field: session_reminder_hours }\n      refused: report_section.reminders_off",
            "honours: ",
        ),
        (
            field,
            "field: report_reminders }\n      refused: report_section.nope",
            "reason report_section.nope is not declared",
        ),
    ] {
        refused(SECTION, from, to, needle);
    }
}

/// A command's list of roles is a declared list, on a command only people run: a flow holds no role an agency lists.
#[test]
fn a_command_names_its_roles_by_a_declared_list() {
    const FILE: &str = "packs/tutoring/blueprints/report_section.yaml";
    let key = "    roles_key: report.corrected_by\n";
    for to in [
        "    roles_key: report.corrected_byy\n",
        "    roles_key: report.section_due_days\n",
    ] {
        refused(
            FILE,
            key,
            to,
            "not a text_list key on a command run by users alone",
        );
    }
    refused(
        FILE,
        "    by: [user]\n    roles_key: report.corrected_by\n",
        "    by: [user, flow]\n    roles_key: report.corrected_by\n",
        "not a text_list key on a command run by users alone",
    );
}

/// What entering a state does may follow settings: each names a declared list that may hold what it is asked for.
#[test]
fn an_effect_follows_only_a_list_that_may_ask_for_it() {
    for (from, to) in [
        (
            "states_key: report.opens_in",
            "states_key: report.no_such_key",
        ),
        (
            "states_key: report.opens_in",
            "states_key: report.section_due_days",
        ),
        (
            "states_key: report.opens_in",
            "states_key: report.opens_for",
        ),
        (
            "key: report.opens_for, value: tutorial",
            "key: report.opens_for, value: tutoral",
        ),
    ] {
        refused(OCC, from, to, "is no text_list key that may list");
    }
}

/// An effect may name what another module opens after it, where that module declares the job and has the entity.
#[test]
fn an_effect_names_only_what_a_module_says_it_opens() {
    const MODULE: &str = "packs/tutoring/modules/reporting.yaml";
    const JOB: &str = "  jobs: [occurrence.starts.report_section]\n";
    let m = tutoring();
    let of = |kind: &str| m.module_of_job(kind).map(|x| x.id.as_str());
    assert_eq!(
        of("occurrence.starts.report_section"),
        Some("reporting"),
        "THE MODULE THAT NAMES IT"
    );
    assert_eq!(of("occurrence.starts.session_feedback"), Some("scheduling"));
    let bad = "on_enter: report_section needs the effect record.open";
    refused(MODULE, JOB, "", bad);
    let other = "  jobs: [occurrence.starts.report_score]\n";
    refused(MODULE, JOB, other, bad);
    // One of a module whose prefix takes every such job, and that says nothing of this one.
    const DRAFTS: &str = "value: remote_meeting }, effect: report.draft, opens: report_section }";
    refused(
        OCC,
        DRAFTS,
        "value: remote_meeting }, effect: report.draft, opens: participation }",
        "on_enter: participation needs the effect record.open",
    );
    // An effect that plans no such job, and a job another effect runs by itself.
    const WITHHELD: &str =
        "states_key: report.withheld_in, effect: report.withhold }\n# Alerts at known";
    refused(
        OCC,
        WITHHELD,
        "states_key: report.withheld_in, effect: report.withhold, opens: report_section }\n# Alerts at known",
        bad,
    );
    refused(
        MODULE,
        JOB,
        "  jobs: [occurrence.starts.report_section, occurrence.starts.session_feedback]\n",
        "jobs: occurrence.starts.session_feedback: no on_enter of occurrence leaves it to a module",
    );
}

/// An effect that opens a record names an entity one session alone can open, once; a setting it waits for is one that
/// can hold the value.
#[test]
fn an_effect_opens_only_what_a_session_alone_fills_once() {
    const FEEDBACK: &str = "packs/tutoring/blueprints/session_feedback.yaml";
    const OPENS: &str = "value: remote }, effect: record.open, opens: session_feedback }";
    let tutoring = tutoring();
    let session = tutoring.blueprint("occurrence").unwrap();
    let (to, by) = crate::opened_by(tutoring, session, "session_feedback").unwrap();
    assert_eq!(
        (to.entity.as_str(), by),
        ("session_feedback", "occurrence_id")
    );
    let bad = "on_enter: session_feedback needs the effect record.open";
    for (file, from, to, needle) in [
        (
            OCC,
            OPENS,
            "value: remote }, effect: record.open }",
            "record.open needs its entity",
        ),
        (
            OCC,
            OPENS,
            "value: remote }, effect: summary.open, opens: session_feedback }",
            bad,
        ),
        // Two may stand for one session; a person the create does not copy; no such entity.
        (
            OCC,
            OPENS,
            "value: remote }, effect: record.open, opens: participation }",
            "on_enter: participation needs",
        ),
        (
            OCC,
            OPENS,
            "value: remote }, effect: record.open, opens: no_such }",
            "on_enter: no_such needs",
        ),
        (
            FEEDBACK,
            "columns: [tenant_id, occurrence_id, beneficiary_id], unique: true",
            "columns: [tenant_id, occurrence_id, beneficiary_id]",
            bad,
        ),
        (FEEDBACK, "provider_id: occurrence.provider_id, ", "", bad),
        // Copied, from a field the session may leave empty.
        (
            FEEDBACK,
            "provider_id: occurrence.provider_id, ",
            "provider_id: occurrence.substitute_id, ",
            bad,
        ),
        (
            OCC,
            "setting: { key: feedback.form, value: full }",
            "setting: { key: feedback.form, value: long }",
            "is no text key that may hold long",
        ),
        (
            OCC,
            "setting: { key: feedback.form, value: full }",
            "setting: { key: feedback.opens_for, value: remote }",
            "is no text key that may hold remote",
        ),
    ] {
        refused(file, from, to, needle);
    }
}

/// A relation read with the kernel's rights (`read: kernel`) must be a fixed link to one parent; anything a caller
/// can point elsewhere is refused at load, so no rule reads a record its writer chose (lesson rv-2).
#[test]
fn kernel_read_relations_are_fixed_parent_links() {
    const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
    const LINK: &str = "report: { entity: report, on: report_id, read: kernel }";
    assert!(
        tutoring().blueprint("report_section").unwrap().relations["report"].read
            == RelationRead::Kernel
    );
    // The link written by a plain update.
    refused(
        SECTION,
        "  fields: [summary, progress, homework, next_steps, subject, rating_overall, rating_attention, rating_engagement, rating_participation, rating_understanding, rating_focus, rating_motivation, rating_autonomy, activities, activities_other, confidential_note, cross_curricular, advice_to_pupil, message_to_pupil, message_to_parent, subject_1_id, subject_2_id, subject_3_id, feeling, feeling_id, activity_ids, comment]\nlist:",
        "  fields: [summary, progress, homework, next_steps, subject, rating_overall, rating_attention, rating_engagement, rating_participation, rating_understanding, rating_focus, rating_motivation, rating_autonomy, activities, activities_other, confidential_note, cross_curricular, advice_to_pupil, message_to_pupil, message_to_parent, report_id]\nlist:",
        "relation report: read: kernel needs an update list without report_id",
    );
    // Not a ref to the target.
    refused(
        SECTION,
        "label: field.report_section.report, ref: report }",
        "label: field.report_section.report }",
        "relation report: read: kernel needs report_id to be a ref to report",
    );
    // Several records.
    refused(
        SECTION,
        LINK,
        "report: { entity: report, on: report_id, read: kernel, many: true }",
        "relation report: read: kernel needs one record by its id",
    );
    // Set by a command.
    refused(
        SECTION,
        "      returned_reason: inputs.reason\n",
        "      returned_reason: inputs.reason\n      report_id: record.report_id\n",
        "relation report: read: kernel needs report_id not written by command send_back",
    );
}

/// A relation read whoever writes (`read: facts`) shows a rule a yes or no and dates of one record, and nothing else
/// reads it (k-background-check).
#[test]
fn facts_relations_are_checked() {
    const REL: &str = "provider_check: { entity: background_check, on: provider_id, to: person_id, read: facts, shows: [in_force, next_check_at] }";
    const HELD: &str = "related.provider_check.in_force == true";
    let cases = [
        // Several records, or a narrowed read.
        (REL, REL.replace("to: person_id", "to: site_id"), "one record by a unique field of background_check"),
        (REL, REL.replace("read: facts", "read: facts, many: true"), "one record by a unique field of background_check"),
        // What it shows: something, small, and all a rule reads.
        (REL, REL.replace(", shows: [in_force, next_check_at]", ""), "shows names the fields read"),
        (REL, REL.replace("[in_force,", "[refused_reason, in_force,"), "shows refused_reason: not a bool, date or timestamp"),
        (REL, REL.replace("[in_force, next_check_at]", "[in_force]"), "reads next_check_at, not in shows"),
        (REL, REL.replace("read: facts, ", ""), "shows is for read: facts"),
        (REL, REL.replace("[in_force,", "[nothing_there, in_force,"), "shows nothing_there: not a bool, date or timestamp"),
        // Read by its name only: an index, a function or a whole record compared could show another field.
        (HELD, "related.provider_check['status'] == null".into(), "other than as related.provider_check.<field>"),
        (HELD, "size(related.provider_check) == 2".into(), "other than as related.provider_check.<field>"),
        (HELD, "related.provider_check == related.substitute_check".into(), "other than as related.provider_check.<field>"),
        (HELD, "related['provider_check'] != null".into(), "`related` used other than as related.<name>"),
        // Read by a rule about one change only: no guard, no rule without `on_set`.
        (
            "      - { require: \"now < record.ends_at\", refused: occurrence.already_ended }",
            "      - { require: \"related.provider_check != null\", refused: occurrence.already_ended }".into(),
            "read by command cancel guard; record rules only",
        ),
        (
            "on_set: [provider_id, starts_at, kind], settings",
            "settings".into(),
            "has no on_set",
        ),
        // A record only its listed readers know of.
        (REL, format!("{REL}\n  need: {{ entity: special_need, on: beneficiary_id, to: person_id, read: facts, shows: [declared] }}"), "special_need is for its listed readers only"),
    ];
    for (from, to, why) in cases {
        let e = tutoring_with(OCC, from, &to).expect_err(&format!("FACTS: no refusal: {why}"));
        assert!(
            e.to_string().contains(why),
            "FACTS: {e} does not mention {why}"
        );
    }
}

/// Planning step 8: a cascade names a relation of the right arity, commands and fields of both sides, the target's
/// states, and the inputs the run command requires (checked by name and type); one kind per entry.
#[test]
fn cascades_are_checked_at_load() {
    let line = "  - { relation: children, command: cancel, run: cancel }";
    for (to, needle) in [
        (
            "  - { relation: kids, command: cancel, run: cancel }",
            "no such relation",
        ),
        (
            "  - { relation: parent, command: cancel, run: cancel }",
            "need a many relation",
        ),
        (
            "  - { relation: children, command: cancel, run: void }",
            "has no command void",
        ),
        (
            "  - { relation: children, command: cancel }",
            "command and run go together",
        ),
        (
            "  - { relation: children, command: cancel, run: cancel, rederive: true }",
            "exactly one",
        ),
        (
            "  - { relation: children, fields: [status] }",
            "status cannot be copied",
        ),
        (
            "  - { relation: children, fields: [parent_id] }",
            "parent_id cannot be copied",
        ),
        (
            "  - { relation: children, fields: [nope] }",
            "nope is not a field of both",
        ),
        (
            "  - { relation: children, fields: [title], in: [gone] }",
            "gone is not a state",
        ),
        (
            "  - { relation: children, rederive: true }",
            "rederive needs a one relation",
        ),
    ] {
        refused(OCC, line, to, needle);
    }
}

/// Planning step 8 with step 4: a conflict rule's `group` is a reference to the same entity (a joint session's
/// children point at it), so a group shares its slot and nothing else does.
#[test]
fn a_conflict_group_is_a_reference_to_the_entity() {
    let occ = crate::tutoring().blueprint("occurrence").unwrap();
    assert_eq!(
        occ.conflicts.as_ref().unwrap().group.as_deref(),
        Some("parent_id")
    );
    refused(
        OCC,
        "  group: parent_id",
        "  group: classroom_id",
        "conflicts: group classroom_id is not a reference to occurrence",
    );
    refused(
        OCC,
        "  group: parent_id",
        "  group: title",
        "conflicts: group title is not a reference to occurrence",
    );
}

/// The roster of an overlap rule names visible fields of both sides, fixed once a roster row is created: the rule
/// runs on the create, so a row whose role could change later would escape it.
#[test]
fn a_conflict_roster_is_checked_at_load() {
    const PART: &str = "packs/tutoring/blueprints/participation.yaml";
    let occ = crate::tutoring().blueprint("occurrence").unwrap();
    let r = occ.conflicts.as_ref().unwrap().roster.as_ref().unwrap();
    assert_eq!((r.entity.as_str(), r.values.len()), ("participation", 1));
    for (from, to, needle) in [
        (
            "roster: { entity: participation,",
            "roster: { entity: nosuch,",
            "conflicts: roster entity nosuch is unknown",
        ),
        (
            "by: occurrence_id, party",
            "by: site_id, party",
            "conflicts: roster by site_id is not a reference to occurrence",
        ),
        (
            "party: party_id, field: role",
            "party: party_id, field: joined_at",
            "conflicts: roster needs a uuid party_id and a text joined_at",
        ),
        (
            "field: role, values",
            "field: attendance_note, values",
            "conflicts: roster reads internal field attendance_note",
        ),
        (
            "field: role, values",
            "field: attendance, values",
            "conflicts: roster field attendance may change after the create",
        ),
        (
            "values: [organiser]",
            "values: []",
            "conflicts: roster names no value",
        ),
        (
            "with: [provider_id, substitute_id]",
            "with: [provider_id, title]",
            "conflicts: roster with title is not a visible uuid field",
        ),
        (
            "ignore_states: [removed] }",
            "ignore_states: [gone] }",
            "conflicts: roster ignores unknown state gone",
        ),
    ] {
        refused(OCC, from, to, needle);
    }
    refused(
        PART,
        "  fields: [joined_at, left_at,",
        "  fields: [role, joined_at, left_at,",
        "conflicts: roster field role may change after the create",
    );
}

/// Review of #83 (round 3): `group_shares` names `over` fields and needs a group; `ref_edit` needs a reference.
#[test]
fn group_shares_and_ref_edit_are_checked_at_load() {
    refused(
        OCC,
        "  group_shares: [classroom_id]",
        "  group_shares: [title]",
        "conflicts: group_shares title is not an `over` field",
    );
    refused(
        OCC,
        "  group: parent_id\n  group_shares: [classroom_id]",
        "  group_shares: [classroom_id]",
        "conflicts: group_shares needs a group",
    );
    refused(
        OCC,
        "label: field.common.title }",
        "label: field.common.title, ref_edit: true }",
        "title: ref_edit needs a ref",
    );
}

/// `ref_member` names a unit of the org tree, the only record a membership is at.
#[test]
fn ref_member_is_checked_at_load() {
    const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
    let needle = "ref_member needs a ref to a unit of the org tree, without ref_edit or ref_where";
    for (from, to) in [
        (
            "label: field.individual.partner_id,",
            "label: field.individual.partner_id, ref_member: true,",
        ),
        (
            "label: field.individual.city",
            "label: field.individual.city, ref_member: true",
        ),
        (
            "ref: org_unit, ref_member: true",
            "ref: org_unit, ref_member: true, ref_edit: true",
        ),
        (
            "ref: org_unit, ref_member: true",
            "ref: org_unit, ref_member: true, ref_where: { kind: site }",
        ),
    ] {
        refused(PERSON, from, to, needle);
    }
}

#[test]
fn a_write_declaration_closes_fields_or_is_module_only() {
    // Occurrences: creates and plain updates are the module's, with the field list left open (its routes write
    // the status and fields no client list names).
    let occ = crate::tutoring().blueprint("occurrence").unwrap();
    for d in [&occ.create, &occ.update] {
        let d = d.as_ref().unwrap();
        assert!(d.module_only && d.fields.is_none(), "{d:?}");
    }
    refused(
        OCC,
        "update: { module_only: true }",
        "update: {}",
        "update: give `fields`, `edge_fields` or `module_only: true`",
    );
}

/// Demo lane A1, a1-4: `update.edge_fields` is the generic edge's own update list. It goes with an update the edge
/// offers (never a create, never `module_only`), names fields an update may set (within `fields` where they are
/// closed), and is never empty. Participations: the edge sets the attendance, the module presence too.
#[test]
fn edge_fields_are_an_update_the_edge_offers() {
    const PART: &str = "packs/tutoring/blueprints/participation.yaml";
    let p = crate::tutoring().blueprint("participation").unwrap();
    let u = p.update.as_ref().unwrap();
    assert_eq!(
        u.edge_list().unwrap(),
        &[
            "attendance",
            "absence_reason",
            "absence_reason_id",
            "attendance_note"
        ]
    );
    assert!(
        !u.module_only
            && u.fields
                .as_ref()
                .unwrap()
                .contains(&"joined_at".to_string())
    );
    let from = "  edge_fields: [attendance, absence_reason, absence_reason_id, attendance_note]\n";
    for (to, needle) in [
        (
            "  edge_fields: [attendance, party_id]\n",
            "update: edge field party_id is not in `fields`",
        ),
        (
            "  edge_fields: []\n",
            "update: `edge_fields` names no field",
        ),
        (
            "  edge_fields: [attendance]\n  module_only: true\n",
            "update: `edge_fields` is an update the edge offers",
        ),
    ] {
        refused(PART, from, to, needle);
    }
    // With no `fields`, the edge's own list alone declares the update; its fields are checked the same way.
    let fields = "  fields: [joined_at, left_at, attendance, absence_reason, absence_reason_id, attendance_note]\n";
    // (The overlap rule's roster, the cascade onto score rows and the messages of a booking ask for a closed list, so
    // they are taken out here, with the relations only these read.)
    let autos = tutoring_sources();
    let autos = autos.files.iter().find(|(p, _)| *p == AUTO).unwrap().1;
    let booked = autos.find("  - id: meeting_info_booked").unwrap();
    let end = autos.find("  - id: meeting_info_reminder_day").unwrap();
    let booked = &autos[booked..end];
    let joined_roster = autos.find("  - id: session_joined_roster").unwrap();
    let after = autos
        .find("  # k-background-check: a tutor's document")
        .unwrap();
    let joined_roster = &autos[joined_roster..after];
    let session = "  session: { entity: occurrence, on: occurrence_id, read: kernel }\n";
    let scores = "  - { relation: scores, fields: [removed_at], run_as: session_roster }\n";
    let to_scores =
        "  scores: { entity: report_score, on: id, to: participation_id, many: true }\n";
    let roster = "  roster: { entity: participation, by: occurrence_id, party: party_id, field: role, values: [organiser], with: [provider_id, substitute_id], ignore_states: [removed] }\n";
    // and a calendar names the roster too
    const CALENDAR: &str = "packs/tutoring/calendar.yaml";
    let joined = "  joined: { entity: participation, of: occurrence_id, person: party_id, states: [active] }\n";
    // and two message files that read the session of a place on it
    const PUT_ON: &str = "packs/tutoring/messaging.d/session_joined_roster_email.yaml";
    const COPY: &str = "packs/tutoring/messaging.d/meeting_booked_staff.yaml";
    let text = |path: &str| {
        let all = tutoring_sources().files;
        all.iter().find(|(p, _)| *p == path).unwrap().1
    };
    let asks = |path: &str| {
        let line = text(path).lines().find(|l| l.contains("related.session"));
        line.unwrap()
    };
    let bare = "  when: \"record.role == 'organiser'\"";
    let without_readers = |fields: &str, to: &str| {
        tutoring_with_all(&[
            (PART, fields, to),
            (PUT_ON, asks(PUT_ON), bare),
            (COPY, asks(COPY), bare),
            (COPY, "  payload: { starts_at: session.starts_at }\n", ""),
            (COPY, "meeting on {starts_at}", "meeting"),
            (COPY, "réunion du {starts_at}", "réunion"),
            (PART, scores, ""),
            (PART, to_scores, ""),
            (PART, session, ""),
            (AUTO, booked, ""),
            (AUTO, joined_roster, ""),
            (OCC, roster, ""),
            (CALENDAR, joined, ""),
        ])
    };
    let edge_only = without_readers(fields, "");
    assert!(edge_only.is_ok(), "{:?}", edge_only.err());
    let whole = format!("{fields}{from}");
    let e = without_readers(&whole, "  edge_fields: [id]\n")
        .expect_err("no refusal: an edge list naming the id");
    assert!(
        e.to_string().contains("update: id is unknown, the id, the lifecycle field, kernel-owned or a command's subject"),
        "{e}"
    );
    refused(
        PART,
        "create: { module_only: true, beside: { field: occurrence_id, roles: [manager, remote_coordinator] } }",
        "create: { edge_fields: [attendance] }",
        "create: `edge_fields` is an update the edge offers",
    );
}

/// ADR 004 field masks: an internal field is a real field of the blueprint, and never one every answer about the
/// record shows (its state, its display, a stored computed value), which no mask could hide per reader.
#[test]
fn internal_fields_are_maskable_fields_only() {
    const LEARNER: &str = "packs/tutoring/blueprints/learner.yaml";
    let person = "    person: { field: person_id, ref: User }\n";
    let attrs =
        "    person: { field: person_id, ref: User }\n  internal: [email, birth_date, notes]\n";
    let with = |fields: &str| format!("{person}  internal: [{fields}]\n");
    assert!(tutoring_with(LEARNER, attrs, &with("email, notes")).is_ok());
    for (fields, needle) in [
        ("nickname", "nickname is not a field that can be masked"),
        ("id", "id is not a field that can be masked"),
        ("version", "version is not a field that can be masked"),
        ("tenant_id", "tenant_id is not a field that can be masked"),
        ("status", "status is the lifecycle field"),
        (
            "last_name",
            "last_name is the lifecycle field, a variant field or in the display",
        ),
    ] {
        refused(LEARNER, attrs, &with(fields), needle);
    }
    // A computed column reading an internal field: the read model and the access block, patched together.
    let text = tutoring_sources()
        .files
        .iter()
        .find(|(p, _)| *p == LEARNER)
        .map(|(_, t)| t.to_string())
        .unwrap();
    let from = &text[text.find("first_name + ' ' + last_name").unwrap()
        ..text.find(attrs).unwrap() + attrs.len()];
    let to = from.replacen("first_name + ' ' + last_name", "email", 1);
    refused(
        LEARNER,
        from,
        &to,
        "computed full_name: reads an internal field",
    );
}

/// ADR 004 field masks: an overlap rule answers from other rows' values and a message carries a value to its
/// recipient; neither may read an internal field (checked at load).
#[test]
fn conflicts_and_payloads_read_no_internal_field() {
    let attrs = "    mode: { field: delivery_mode, kind: string }\n";
    // The occurrence's cascades are left out: with any internal field, its open (module-only) update is a hidden
    // write, which they would follow (`cascades_follow_no_hidden_write`).
    let sources = tutoring_sources();
    let occ = sources
        .files
        .iter()
        .find(|(p, _)| *p == OCC)
        .map(|(_, t)| t.to_string())
        .unwrap();
    let (a, z) = (
        occ.find("cascades:\n").unwrap(),
        occ.find("commands:\n").unwrap(),
    );
    // The expected count (G-PCB-19) reads the provider too: left to the beneficiary here.
    let patched = format!("{}{}", &occ[..a], &occ[z..])
        .replacen(attrs, &format!("{attrs}  internal: [provider_id]\n"), 1)
        .replacen(
            "with: [provider_id, beneficiary_id]",
            "with: [beneficiary_id]",
            1,
        );
    let files: Vec<(&str, &str)> = sources
        .files
        .iter()
        .map(|(p, t)| (*p, if *p == OCC { patched.as_str() } else { *t }))
        .collect();
    let e = Manifest::from_sources(&Sources { files })
        .expect_err("no refusal: conflicts: provider_id is internal");
    assert!(
        e.to_string().contains("conflicts: provider_id is internal"),
        "{e} does not mention conflicts: provider_id is internal"
    );
    // A payload reading an internal field (the overlap rule is left as it is: it reads none; the cascades are left
    // out as above).
    let patched = format!("{}{}", &occ[..a], &occ[z..])
        .replacen(attrs, &format!("{attrs}  internal: [has_report]\n"), 1)
        .replacen(
            "payload: { starts_at: starts_at }",
            "payload: { starts_at: starts_at, mode: has_report }",
            1,
        );
    let files: Vec<(&str, &str)> = sources
        .files
        .iter()
        .map(|(p, t)| (*p, if *p == OCC { patched.as_str() } else { *t }))
        .collect();
    let e = Manifest::from_sources(&Sources { files })
        .expect_err("no refusal: payload mode reads internal field has_report");
    assert!(
        e.to_string()
            .contains("payload mode reads internal field has_report"),
        "{e} does not refuse the payload mode reads internal field has_report"
    );
}

#[test]
fn selected_paths_name_the_fields_read_through_a_variable() {
    let p = crate::cel::selected_paths(
        "related.section.author_id == record.author_id && related.scores.all(s, s.score != null) && related.report.status == 'x'",
        "related",
    );
    assert_eq!(
        p,
        std::collections::BTreeSet::from([
            ("report".to_string(), Some("status".to_string())),
            // The comprehension reads `score` of each element (see the test below).
            ("scores".to_string(), Some("score".to_string())),
            ("section".to_string(), Some("author_id".to_string())),
        ])
    );
}

/// ADR 004 field masks: a comprehension over a relation reads, of each element, only the fields its loop variable
/// selects; counting the records reads none (a derived rule over `related.attendance` does not read an internal note).
#[test]
fn selected_paths_of_comprehensions_and_counts() {
    assert_eq!(
        crate::cel::selected_paths(
            "related.scores.exists(s, s.score > 1 && s.kind == 'x')",
            "related"
        ),
        std::collections::BTreeSet::from([
            ("scores".to_string(), Some("kind".to_string())),
            ("scores".to_string(), Some("score".to_string())),
        ]),
        "a comprehension reads only the fields its loop variable selects"
    );
    // The variable used whole (passed on, compared as a record) reads every field of its element.
    assert_eq!(
        crate::cel::selected_paths("related.scores.exists(s, s == record)", "related"),
        std::collections::BTreeSet::from([("scores".to_string(), None)])
    );
    // Counting the records reads none of their fields.
    assert!(
        crate::cel::selected_paths(
            "related.scores.size() > 0 && size(related.parts) == 0",
            "related"
        )
        .is_empty()
    );
    // A two-variable comprehension stays whole too.
    assert_eq!(
        crate::cel::selected_paths("related.scores.all(i, s, s.score != null)", "related"),
        std::collections::BTreeSet::from([("scores".to_string(), None)])
    );
}

/// ... and never counts fewer than it reads: every way the loop variable leaves the comprehension whole (kept by a
/// filter, mapped as is, indexed by name) reads every field (kernel#72 review, S1).
#[test]
fn selected_paths_never_undercount_a_comprehension() {
    let whole = |x: &str| std::collections::BTreeSet::from([(x.to_string(), None)]);
    let field =
        |x: &str, f: &str| std::collections::BTreeSet::from([(x.to_string(), Some(f.to_string()))]);
    let paths = |src: &str| crate::cel::selected_paths(src, "related");
    // `filter` keeps the element itself (`accu + [v]`): whatever is read of it afterwards.
    assert_eq!(
        paths("related.x.filter(v, true)[0].f == 1"),
        whole("x"),
        "a filter keeps its element whole"
    );
    assert!(paths("related.x.filter(v, v.g == 1).size() > 0").contains(&("x".to_string(), None)));
    // `map` to the element is the element; to one of its fields, that field.
    assert_eq!(paths("related.x.map(v, v).size() > 0"), whole("x"));
    assert_eq!(
        paths("related.x.map(v, v.f).exists(y, y == 1)"),
        field("x", "f")
    );
    // Indexing by name reads a field the expression does not name.
    assert_eq!(paths("related.x.exists(v, v['f'] == 1)"), whole("x"));
    // `has` reads the presence of one field.
    assert_eq!(paths("related.x.exists(v, has(v.f))"), field("x", "f"));
    assert_eq!(paths("related.x.exists_one(v, v.f == 1)"), field("x", "f"));
    // A nested comprehension binding the same name reads its own elements; the outer one's range still counts.
    assert_eq!(
        paths("related.x.exists(v, v.f == 1 && related.y.exists(v, v.g == 2))"),
        std::collections::BTreeSet::from([
            ("x".to_string(), Some("f".to_string())),
            ("y".to_string(), Some("g".to_string())),
        ])
    );
    assert_eq!(
        paths("related.x.exists(v, [v].exists(v, v.g == 2))"),
        whole("x")
    );
    // The element inside a map or struct literal is used whole.
    assert_eq!(paths("related.x.exists(v, {'k': v}.k.f == 1)"), whole("x"));
}

/// ADR 004 field masks: a reference label and a count of another entity's records match by a reference field; when
/// that field is internal they would show which record it points at (checked at load).
#[test]
fn labels_and_counts_match_by_no_internal_reference() {
    const LEARNER: &str = "packs/tutoring/blueprints/learner.yaml";
    let person = "    person: { field: person_id, ref: User }\n";
    let attrs =
        "    person: { field: person_id, ref: User }\n  internal: [email, birth_date, notes]\n";
    refused(
        LEARNER,
        attrs,
        &format!("{person}  internal: [site_id]\n"),
        "label site_label: site_id is internal",
    );
    // The group's count on the cohort, without the learner's own group label.
    let sources = tutoring_sources();
    let text = sources
        .files
        .iter()
        .find(|(p, _)| *p == LEARNER)
        .map(|(_, t)| t.to_string())
        .unwrap();
    let patched = text
        .replacen(attrs, &format!("{person}  internal: [group_id]\n"), 1)
        .replacen(
            "    - { name: group_label, of: group_id, label: field.learner.group_label }\n",
            "",
            1,
        )
        .replacen(
            ", site_label, group_label, full_name]",
            ", site_label, full_name]",
            1,
        );
    let files: Vec<(&str, &str)> = sources
        .files
        .iter()
        .map(|(p, t)| (*p, if *p == LEARNER { patched.as_str() } else { *t }))
        .collect();
    let e = Manifest::from_sources(&Sources { files })
        .expect_err("no refusal: count learner_count: learner.group_id is internal");
    assert!(
        e.to_string()
            .contains("count learner_count: learner.group_id is internal"),
        "{e} does not refuse the count by an internal reference"
    );
}

/// ADR 004 field masks: a relation finds its records by `to`, read by every check through it; it may not be internal
/// on the target (checked at load).
#[test]
fn a_relation_key_is_no_internal_field() {
    const SCORE: &str = "packs/tutoring/blueprints/report_score.yaml";
    let attrs = "    beneficiary: { field: beneficiary_id, ref: User }\n";
    let hidden =
        "    beneficiary: { field: beneficiary_id, ref: User }\n  internal: [section_id]\n";
    // The section's count of its rows matches by this key ...
    refused(
        SCORE,
        attrs,
        hidden,
        "count score_count: report_score.section_id is internal",
    );
    // ... and so does its relation to them (refused on its own once the count is gone).
    const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
    let count = "    - { name: score_count, entity: report_score, by: section_id, label: field.report_section.score_count }\n    # ... and those not scored yet: scoring completeness (D13).\n    - { name: unscored_count, entity: report_score, by: section_id, where: { score: [null] }, label: field.report_section.unscored_count }\n";
    let mut owned: Vec<(String, String)> = tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    for (path, from, to) in [(SCORE, attrs, hidden), (SECTION, count, "")] {
        let f = owned.iter_mut().find(|(p, _)| p == path).unwrap();
        assert!(f.1.contains(from), "{path} does not contain {from:?}");
        f.1 = f.1.replacen(from, to, 1);
    }
    let e = Manifest::from_sources(&Sources {
        files: owned
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .expect_err("no refusal: relation scores: report_score.section_id is internal");
    assert!(
        e.to_string()
            .contains("relation scores: report_score.section_id is internal"),
        "{e}"
    );
}

/// A message step names its recipients by fields, entities and roles the pack declares, none of them internal, in
/// one way only; a blueprint timer's step has one Party (`to`).
#[test]
fn no_set_of_recipients_reads_an_internal_field() {
    let m = tutoring();
    for (set, entity, field) in [
        (
            "{ guardians_of: beneficiary_id }",
            "occurrence",
            "beneficiary_id",
        ),
        (FAMILY, "occurrence", "beneficiary_id"),
        (FAMILY, "occurrence", "provider_id"),
        (RELATED, "participation", "occurrence_id"),
        (RELATED, "participation", "party_id"),
        (RELATED, "participation", "role"),
        (
            "{ staff: { roles: [coordinator], at: site_id } }",
            "occurrence",
            "site_id",
        ),
        (THROUGH, "occurrence", "engagement_id"),
        (THROUGH, "engagement", "referent_id"),
    ] {
        let step = format!(
            "{{ id: tell, recipients: [{set}], channel: in_app, template: t, purpose: session_updates }}"
        );
        let n: Notify = serde_yaml_ng::from_str(&step).unwrap();
        let on = |m: &Manifest| {
            let t = Trigger::RecordCreated {
                entity: "occurrence".into(),
                where_in: Default::default(),
            };
            crate::recipients::check(m, m.blueprint("occurrence").unwrap(), &n, Some(&t))
        };
        assert_eq!(on(m), Ok(()), "{set}");
        let mut hidden = m.clone();
        let b = hidden.blueprints.iter_mut().find(|b| b.entity == entity);
        let access = b.unwrap().access.as_mut().unwrap();
        access.internal.push(field.into());
        let part = if set == FAMILY && field == "provider_id" {
            "except: "
        } else {
            ""
        };
        assert_eq!(
            on(&hidden),
            Err(format!("recipients: {part}{field} of {entity} is internal")),
            "a set reads an internal field: {set}"
        );
    }
}

const FAMILY: &str = "{ family_of: { party: beneficiary_id, except: [provider_id] } }";
const RELATED: &str = "{ related: { entity: participation, by: occurrence_id, party: party_id, where: { role: [beneficiary] } } }";
const THROUGH: &str = "{ through: { on: engagement_id, field: referent_id } }";

/// Who already did what a message asks: rows of the step's own record, with values their field can hold, on an
/// automation's step alone.
#[test]
fn a_step_leaves_out_who_already_did_it() {
    const AUTO: &str = "packs/tutoring/automations.yaml";
    const DONE: &str = "{ entity: report_section, by: occurrence_id, party: author_id, where: { status: [submitted, validated, deleted] } }";
    let with = |from: &str, to: &str, needle: &str| {
        refused(AUTO, DONE, &DONE.replace(from, to), needle);
    };
    with(
        "entity: report_section",
        "entity: nothing",
        "unless: unknown entity nothing",
    );
    with(
        "by: occurrence_id",
        "by: report_id",
        "report_id of report_section does not reference occurrence",
    );
    with(
        "party: author_id",
        "party: role",
        "role of report_section is Text",
    );
    with(
        "status: [submitted, validated, deleted]",
        "status: []",
        "where status lists no value",
    );
    with("submitted,", "sent,", "sent is no value of status");
    with(
        "status: [submitted, validated, deleted]",
        "role: [tutor]",
        "tutor is no value of role",
    );
    with(
        "status: [submitted, validated, deleted]",
        "summary: [x]",
        "summary of report_section is internal",
    );
    with(
        "where: { status: [submitted, validated, deleted] }",
        "where: {}",
        "where names no field",
    );
    refused(
        "packs/tutoring/blueprints/occurrence.yaml",
        "to: provider_id",
        &format!("to: provider_id\n        unless: [{DONE}]"),
        "unless is for an automation's step",
    );
    refused(
        AUTO,
        "          to: beneficiary_id\n          channel: sms\n",
        &format!(
            "          to: beneficiary_id\n          unless: [{DONE}]\n          channel: sms\n"
        ),
        "unless with a guardian fallback",
    );
}

/// The rows a message depends on: they reference its record, by fields they show and values those can hold.
#[test]
fn a_message_depends_only_on_rows_it_may_tell_of() {
    const AUTO: &str = "packs/tutoring/automations.yaml";
    const AT: &str = "          to: beneficiary_id\n          channel: sms\n";
    let with = |row: &str| {
        let still = format!("          still: {{ none: [{{ {row} }}] }}\n          channel: sms\n");
        tutoring_with(AUTO, AT, &format!("          to: beneficiary_id\n{still}"))
    };
    let on = "entity: participation, by: occurrence_id";
    let good =
        format!("{on}, party: party_id, where: {{ role: [provider], joined_at: {{ set: true }} }}");
    if let Err(e) = with(&good) {
        panic!("a good row is refused: {e}");
    }
    for (row, needle) in [
        (
            "entity: nothing, by: occurrence_id, where: { role: [provider] }".to_string(),
            "still: unknown entity nothing",
        ),
        (
            "entity: participation, by: party_id, where: { role: [provider] }".to_string(),
            "party_id of participation does not reference occurrence",
        ),
        (format!("{on}, where: {{}}"), "where names no field"),
        (
            format!("{on}, where: {{ role: [driver] }}"),
            "driver is no value of role",
        ),
        (
            format!("{on}, where: {{ role: {{ set: true }} }}"),
            "role of participation always has a value",
        ),
        (
            format!("{on}, where: {{ gone_at: {{ set: true }} }}"),
            "participation has no field gone_at",
        ),
        (
            "entity: report_section, by: occurrence_id, party: author_id, where: { summary: { set: true } }"
                .to_string(),
            "summary of report_section is internal",
        ),
        (
            "entity: report_section, by: occurrence_id, where: { status: [submitted] }".to_string(),
            "no index of report_section starts with tenant_id and occurrence_id",
        ),
    ] {
        let e = with(&row).expect_err(&format!("no refusal: {needle}"));
        assert!(e.to_string().contains(needle), "{needle}: {e}");
    }
}

/// What is asked of a participant's own record: closed lists it shows, and values among their options.
#[test]
fn a_set_asks_a_person_only_for_options_they_show() {
    const WHOLE: &str = "entity: individual, by: actor_id, where: { status: [active], volunteer_roles: [civic_service] }";
    const AT: &str = "person: { entity: individual, by: actor_id, where: { status: [active], volunteer_roles: [civic_service] } }";
    let of = |p: &str| format!("person: {{ {p} }}");
    let one =
        "entity: individual, by: actor_id, where: { kind: [tutor], volunteer_roles: [other] }";
    tutoring_with(AUTO, AT, &of(one)).expect("one value and a list, both of options");
    for (from, to, why) in [
        ("individual", "nobody", "unknown entity nobody"),
        (
            "actor_id",
            "kind",
            "person: kind of individual is Text, not Uuid",
        ),
        (
            "{ status: [active], volunteer_roles: [civic_service] }",
            "{}",
            "person: where names no field",
        ),
        (
            "[civic_service]",
            "[]",
            "person: where volunteer_roles gives no value",
        ),
        (
            "civic_service",
            "civic",
            "person: civic is no option of volunteer_roles",
        ),
        (
            "volunteer_roles: [civic_service]",
            "first_name: [Ada]",
            "person: Ada is no option of first_name",
        ),
        (
            "volunteer_roles: [civic_service]",
            "city: [Paris]",
            "person: city of individual is internal",
        ),
    ] {
        refused(AUTO, AT, &of(&WHOLE.replace(from, to)), why);
    }
    // Those another message tells: people the step's own record names, in fields it shows.
    const EXCEPT: &str = "except: [provider_id, beneficiary_id]";
    for (to, why) in [
        (
            "except: [title]",
            "except: title of occurrence is Text, not Uuid",
        ),
        ("except: [nobody_id]", "except: "),
    ] {
        refused(AUTO, EXCEPT, to, why);
    }
}

#[test]
fn message_recipients_resolve_in_the_pack() {
    const TO: &str = "          to: beneficiary_id\n";
    let refuse = |line: &str, needle: &str| refused(AUTO, TO, line, needle);
    let sets = |sets: &str, needle: &str| {
        refuse(&format!("          recipients: [{sets}]\n"), needle);
    };
    refuse("", "names nobody");
    refuse(
        "          to: title\n",
        "title of occurrence is Text, not Uuid",
    );
    refuse(
        "          to: beneficiary_id\n          recipients: [{ field: provider_id }]\n",
        "gives both to and recipients",
    );
    sets(
        "{ field: teacher_id }",
        "occurrence has no field teacher_id",
    );
    sets("{ guardians_of: title }", "title of occurrence is Text");
    sets(
        "{ family_of: { party: title } }",
        "title of occurrence is Text",
    );
    sets(
        "{ family_of: { party: beneficiary_id, except: [title] } }",
        "except: title of occurrence is Text",
    );
    let related = |rest: &str| format!("{{ related: {{ {rest} }} }}");
    sets(
        &related("entity: lesson, by: occurrence_id, party: party_id"),
        "unknown entity lesson",
    );
    sets(
        &related("entity: participation, by: party_id, party: party_id"),
        "party_id of participation does not reference occurrence",
    );
    sets(
        &related("entity: participation, by: occurrence_id, party: role"),
        "role of participation is Text",
    );
    sets(
        &related(
            "entity: participation, by: occurrence_id, party: party_id, where: { attendance_note: [x] }",
        ),
        "attendance_note of participation is internal",
    );
    sets(
        &related("entity: participation, by: occurrence_id, party: party_id, where: { role: [] }"),
        "where role lists no value",
    );
    sets(
        "{ staff: { roles: [headteacher], at: site_id } }",
        "role headteacher is not in access.role_order",
    );
    sets(
        "{ staff: { roles: [], at: site_id } }",
        "staff lists no role",
    );
    sets(
        "{ staff: { roles: [coordinator], roles_key: daily_report.told, at: site_id } }",
        "staff takes roles or roles_key, not both",
    );
    for (key, why) in [
        (
            "daily_report.on",
            "roles_key daily_report.on is no text_list setting",
        ),
        ("nowhere", "roles_key nowhere is no text_list setting"),
        (
            "daily_report.days",
            "role monday is not in access.role_order",
        ),
    ] {
        sets(
            &format!("{{ staff: {{ roles_key: {key}, at: site_id }} }}"),
            why,
        );
    }
    sets(
        "{ staff: { roles: [coordinator], at: provider_id } }",
        "provider_id does not reference an org unit",
    );
    sets(
        "{ through: { on: provider_id, field: referent_id } }",
        "provider_id references no record",
    );
    sets(
        "{ through: { on: engagement_id, field: title } }",
        "title of engagement is Text",
    );
    refused(
        AUTO,
        "          to: author_id\n",
        "          recipients: [{ guardians_of: author_id }]\n",
        "author_id of report_section is internal",
    );
    refused(
        "packs/tutoring/blueprints/occurrence.yaml",
        "to: provider_id",
        "recipients: [{ field: provider_id }]",
        "a timer's step says to, not recipients",
    );
    // `except_actor` needs an act, and an answer that is known when the message is queued.
    refuse(
        "          to: beneficiary_id\n          except_actor: true\n",
        "nobody acts when a time comes",
    );
    refused(
        AUTO,
        "          to: beneficiary_id\n          channel: sms\n",
        "          to: beneficiary_id\n          except_actor: true\n          channel: sms\n",
        "except_actor with a guardian fallback",
    );
    let more = |line: &str, needle: &str| {
        refuse(&format!("          to: beneficiary_id\n{line}"), needle);
    };
    more(
        "          reply_to: { guardians_of: beneficiary_id }\n",
        "reply_to names one person",
    );
    more(
        "          reply_to: { field: title }\n",
        "reply_to: title of occurrence is Text",
    );
    more(
        "          link: { page: page.sessions }\n",
        "has no link variable",
    );
    for link in [
        "{ page: \"evil?x\" }",
        "{ page: page.sessions, arg: \"id=1&x\" }",
    ] {
        more(
            &format!("          link: {link}\n"),
            "is not a page or argument name",
        );
    }
    more(
        "          link: { page: page.sessions, fields: { n: title } }\n",
        "link shows fields: the step needs an address",
    );
    // A step with an address of its own: one email address the record shows, for one person of the record.
    more(
        "          address: title\n",
        "address: title of occurrence is not one email address",
    );
    more(
        "          address: starts_at\n",
        "address: starts_at of occurrence is Timestamp",
    );
    // A template with a link needs its step to say where it goes, and has one.
    for (vars, needle) in [
        ("open: link", "needs the step's link"),
        ("open: link, also: link", "has more than one link"),
    ] {
        const VARS: &str = "variables: { title: text, starts_at: time }";
        let with = format!("variables: {{ title: text, starts_at: time, {vars} }}");
        refused("packs/tutoring/messaging.yaml", VARS, &with, needle);
    }
}

/// A step's `names`: each a label of its record that holds a person's display, on a text variable the payload does not
/// fill, in a pack that says who messages name.
#[test]
fn names_in_a_step_are_checked_at_load() {
    const GIVES: &str = "payload: { title: title, starts_at: starts_at }";
    const WHO: &str =
        "person_names: { entity: individual, unknown: message_name.unknown_person }\n";
    let names = |line: &str, needle: &str| {
        let with = format!("{GIVES}\n          names: {{ {line} }}");
        refused(AUTO, GIVES, &with, needle);
    };
    names(
        "title: provider_label",
        "title is in both payload and names",
    );
    names(
        "who: provider_label",
        "names who is no text variable of template",
    );
    // A place, an id and nothing at all: none is a person's name.
    for label in ["site_label", "provider_id", "nope"] {
        let with =
            format!("payload: {{ starts_at: starts_at }}\n          names: {{ title: {label} }}");
        let needle = format!("names title: {label} is no label of occurrence that names a person");
        refused(AUTO, GIVES, &with, &needle);
    }
    for (line, needle) in [
        (
            "title: help.link",
            "title is in settings and in payload or names",
        ),
        (
            "who: help.link",
            "settings who is no text variable of template",
        ),
    ] {
        let with = format!("{GIVES}\n          settings: {{ {line} }}");
        refused(AUTO, GIVES, &with, needle);
    }
    refused(
        AUTO,
        "settings: { help_link: help.link }",
        "settings: { help_link: messaging.app_url }",
        "messaging.app_url is no text setting with one of the formats code, https, phone, short_line",
    );
    refused(
        "packs/core/config-registry.yaml",
        "    default: \"\"\n    format: https\n",
        "    default: \"\"\n    format: email\n",
        "help.link is no text setting with one of the formats",
    );
    refused(
        "packs/core/config-registry.yaml",
        "    label: config.help.link",
        "    secret: true\n    label: config.help.link",
        "help.link is secret",
    );
    let who = |with: &str, needle: &str| {
        refused("packs/tutoring/messaging.yaml", WHO, with, needle);
    };
    who(
        "person_names: { entity: nobody, unknown: message_name.unknown_person }\n",
        "person_names: unknown entity nobody",
    );
    who(
        "person_names: { entity: individual, unknown: message_name.nope }\n",
        "person_names: message_name.nope has no text",
    );
}

/// Everyone a message reaches learns the reply address, so it never comes from an internal field (a report section's
/// author), though that person may be messaged themselves.
#[test]
fn replies_never_go_to_an_internal_person() {
    const AUTHOR: &str = "          to: author_id\n";
    let e = tutoring_with(
        AUTO,
        AUTHOR,
        &format!("{AUTHOR}          reply_to: {{ field: author_id }}\n"),
    );
    let e = e.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(
        e.contains("author_id of report_section is internal"),
        "an internal person's address: {e}"
    );
}

/// ADR 004 field masks: an automation's run entry is on its record's trail, read by anyone who sees the record. A
/// run that follows an internal field is refused at load; the pack's overdue reminder, keyed by the section's
/// `due_at` (not internal) and reading only its status, loads.
#[test]
fn automations_follow_no_internal_field() {
    const AUTO: &str = "packs/tutoring/automations.yaml";
    let m = tutoring();
    let overdue = m
        .automations
        .automations
        .iter()
        .find(|a| a.id == "report_section_overdue")
        .expect("the overdue reminder loads");
    assert!(
        matches!(&overdue.trigger, Trigger::RelativeTime { field, .. } if field == "due_at"),
        "{:?}",
        overdue.trigger
    );
    let trigger = "    trigger: { relative_time: { entity: report_section, field: due_at, offset: { minutes: 0 } } }\n    when: \"record.status == 'draft'\"\n";
    for (to, needle) in [
        (
            "    trigger: { relative_time: { entity: report_section, field: returned_at, offset: { minutes: 0 } } }\n    when: \"record.status == 'draft'\"\n",
            "relative_time on internal field returned_at",
        ),
        (
            "    trigger: { relative_time: { entity: report_section, field: due_at, offset: { minutes: 0 } } }\n    when: \"record.returned_reason == null\"\n",
            "when reads internal field returned_reason",
        ),
        (
            "    trigger: { record_changed: { entity: report_section, fields: [returned_reason] } }\n",
            "record_changed on internal field returned_reason",
        ),
        (
            "    trigger: { record_changed: { entity: report_section } }\n",
            "record_changed on any field follows the internal ones",
        ),
        (
            "    trigger: { state_entered: { entity: report_section, states: [draft] } }\n",
            "state_entered draft is entered by",
        ),
        (
            "    trigger: { record_changed: { entity: report_section, fields: [status] } }\n",
            "record_changed on status, written by",
        ),
        (
            "    trigger: { record_changed: { entity: report_section, fields: [validated_at] } }\n",
            "record_changed on validated_at, written by reopen",
        ),
        (
            "    trigger: { record_changed: { entity: report_section, fields: [due_at] } }\n    when: \"event.fields.exists(f, f.startsWith('returned'))\"\n",
            "when reads event.fields, which may name internal fields",
        ),
        (
            "    trigger: { record_created: { entity: report_section } }\n    when: \"size(event.fields) > 7\"\n",
            "when reads event.fields, which may name internal fields",
        ),
        (
            "    trigger: { schedule: { at: \"18:00\", for_each: report_section, filter: \"record.returned_reason == 'other'\" } }\n",
            "filter reads internal field returned_reason",
        ),
    ] {
        let e = tutoring_with(AUTO, trigger, to).expect_err(&format!("no refusal: {needle}"));
        assert!(
            e.to_string().contains(needle),
            "{e} does not refuse a run following a hidden field: {needle}"
        );
    }
}

/// Only an `internal` automation's condition reads its record's internal fields, and then it does nothing a reader
/// without them could see; the settings a condition reads are declared and a tenant's.
#[test]
fn an_internal_condition_is_declared_and_runs_no_command() {
    const AUTO: &str = "packs/tutoring/automations.yaml";
    const LOW: &str = "    internal: true\n    settings: { low: report.low_rating_max }\n    when: \"record.rating_overall != null && record.rating_overall <= settings.low\"\n";
    let declared = "    settings: { low: report.low_rating_max }\n";
    let rated =
        "    when: \"record.rating_overall != null && record.rating_overall <= settings.low\"\n";
    let command = format!("{LOW}    actions:\n      - command: {{ name: reopen_for_roster }}\n");
    let hidden = "    internal: true\n    when: ";
    for (from, to, needle) in [
        (
            LOW,
            format!("{declared}{rated}"),
            "when reads internal field rating_overall",
        ),
        (
            LOW,
            format!("{hidden}\"record.status == 'submitted'\"\n"),
            "internal, but its condition reads no internal field",
        ),
        (
            LOW,
            format!("{hidden}\"record['rating_overall'] == 1\"\n"),
            "internal, but its condition reads no internal field",
        ),
        (
            LOW,
            format!(
                "{hidden}\"record.rating_overall == 1 && record['returned_reason'] == null\"\n"
            ),
            "when uses record other than as record.<field>",
        ),
        (
            &format!("{LOW}    actions:\n"),
            command,
            "internal, so it runs no command",
        ),
        (
            LOW,
            format!("    internal: true\n{rated}"),
            "when reads settings.low, which is not declared",
        ),
        (
            LOW,
            format!("    internal: true\n{declared}    when: \"record.rating_overall == 1\"\n"),
            "settings.low is read by no condition",
        ),
        (
            LOW,
            format!(
                "    internal: true\n{declared}    when: \"record.rating_overall <= settings['low']\"\n"
            ),
            "when uses settings other than as settings.<name>",
        ),
        (
            LOW,
            LOW.replace("report.low_rating_max", "report.sections_read_max"),
            "settings.low: report.sections_read_max is no int, bool, text or text_list key of a tenant",
        ),
    ] {
        let e = tutoring_with(AUTO, from, &to).expect_err(&format!("no refusal: {needle}"));
        assert!(e.to_string().contains(needle), "{e} is not: {needle}");
    }
    // Its trigger may follow the hidden fields too: a report sent back sets when and why.
    let hand_in = "{ command_run: { entity: report_section, commands: [hand_in] } }";
    let back = "{ command_run: { entity: report_section, commands: [send_back] } }";
    assert!(
        tutoring_with(AUTO, hand_in, back).is_ok(),
        "an internal trigger"
    );
    // The holder of a record's own address may read nothing of it, so no such message tells a hidden field.
    let contact = "  - { name: contact, type: text, nullable: true, label: field.report_section.returned_at, rules: { format: email, max_len: 254 } }\n";
    let section = "packs/tutoring/blueprints/report_section.yaml";
    let status = "fields:\n";
    let step = "          id: mail_coordinators\n          recipients: [{ staff: { roles: [coordinator], at: site_id } }]\n          except_actor: true\n          once: true\n          channel: email\n";
    let own = "          id: mail_coordinators\n          to: beneficiary_id\n          address: contact\n          channel: email\n";
    let e = tutoring_with_all(&[
        (section, status, &format!("{status}{contact}")),
        (AUTO, step, own),
    ])
    .expect_err("no refusal: an internal step with an address");
    assert!(
        e.to_string().contains("writes to no address of its record"),
        "{e}"
    );
    let digest = "    when: \"record.role in ['coordinator', 'manager']\"\n";
    let e = tutoring_with(AUTO, digest, &format!("    internal: true\n{digest}")).unwrap_err();
    let needle = "internal, but membership has no internal field";
    assert!(e.to_string().contains(needle), "{e}");
    refused(
        "packs/tutoring/blueprints/occurrence.yaml",
        "to: provider_id",
        "to: provider_id\n        once: true",
        "once is for an automation's step",
    );
}

/// A run after a hidden command loads only when all it does is tell people the record itself hides (its author): its
/// entries are then kept from who may not see the command ran. Whoever else it told would learn that it did.
#[test]
fn a_run_after_a_hidden_command_only_tells_people_the_record_hides() {
    const AUTO: &str = "packs/tutoring/automations.yaml";
    let step = "          to: author_id\n          channel: in_app\n          template: message.report.section_asked\n";
    let hidden = "command_run on remind, which may set an internal field";
    for to in [
        step.replace("to: author_id", "to: beneficiary_id"),
        step.replace(
            "to: author_id",
            "recipients: [{ guardians_of: beneficiary_id }]",
        ),
        step.replace("to: author_id", "recipients: [{ field: author_id }]"),
        step.replace(
            "to: author_id",
            "to: author_id\n          reply_to: { field: author_id }",
        ),
    ] {
        refused(AUTO, step, &to, hidden);
    }
    let acts = "    when: \"record.status == 'draft'\"\n    actions:\n      - notify:\n          id: tell_author\n          to: author_id\n          channel: in_app\n          template: message.report.section_asked\n";
    let more = acts.replace(
        "actions:\n",
        "actions:\n      - command: { name: approve }\n",
    );
    refused(AUTO, acts, &more, hidden);
}

/// ... and so is a write a form rule (ADR 033) clears an internal field with, and whatever else it clears.
#[test]
fn a_run_follows_no_write_that_a_form_rule_hides() {
    const AUTO: &str = "packs/tutoring/automations.yaml";
    const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
    const REPORT: &str = "packs/tutoring/blueprints/report.yaml";
    let run = "    trigger: { relative_time: { entity: report_section, field: due_at, offset: { minutes: 0 } } }\n    when: \"record.status == 'draft'\"\n    actions:\n      - notify:\n          id: tell_author\n          to: author_id\n";
    // Told to the pupil: a run that tells its author alone may follow a hidden command.
    let on = |t: &str| {
        format!(
            "    trigger: {{ {t} }}\n    actions:\n      - notify:\n          id: tell_author\n          to: beneficiary_id\n"
        )
    };
    let rule = |field: &str, cel: &str| {
        format!(
            "\nform_rules:\n  - {{ id: a, fields: [{field}], visible: \"{cel}\" }}\nrelations:\n"
        )
    };
    let source = tutoring_sources();
    let section = source.files.iter().find(|(p, _)| *p == SECTION).unwrap().1;
    let list = section
        .lines()
        .find(|l| l.starts_with("  fields: [summary"))
        .unwrap();
    let approve = on("command_run: { entity: report_section, commands: [approve] }");
    let sent = on("record_changed: { entity: report_section, fields: [submitted_at] }");
    let advice = on("record_changed: { entity: report_section, fields: [advice_to_pupil] }");
    let probe = "  probe:\n    label: command.report_section.observe\n    from: [submitted]\n    to: submitted\n    by: [user]\n  observe:\n";
    let sections =
        "\nrelations:\n  sections: { entity: report_section, on: id, to: report_id, many: true }\n";
    let cascade = "\ncascades:\n  - { relation: sections, command: sign, run: probe }\n";
    // A hand-in for the author writes who did it, an internal field: without it, it hides nothing.
    let plain = [(SECTION, "      handed_in_by: actor\n", "")];
    let own = [(SECTION, list, "  fields: [advice_to_pupil]")];
    let child = [
        plain[0],
        (SECTION, "  observe:\n", probe),
        (REPORT, "\nrelations:\n", sections),
        (REPORT, "\ncascades:\n", cascade),
    ];
    const PART: &str = "packs/tutoring/blueprints/participation.yaml";
    let roster = ["take_off", "put_back"].map(|c| {
        format!("  - {{ relation: sections, command: {c}, run: reopen_for_roster, run_as: session_roster }}\n")
    });
    for (edits, trigger, rule, needle) in [
        (
            &[][..],
            &approve,
            rule("homework", "record.status != 'validated'"),
            Some("command_run on approve, which may set an internal field"),
        ),
        (
            &[],
            &approve,
            rule("submitted_at", "record.status != 'validated'"),
            None,
        ),
        // Reopen is hidden already; what a rule clears with it is as hidden.
        (&plain, &sent, String::new(), None),
        (
            &plain,
            &sent,
            rule("submitted_at", "record.status != 'draft'"),
            Some("record_changed on submitted_at, written by"),
        ),
        (&own, &advice, String::new(), None),
        (
            &own,
            &advice,
            rule("returned_reason", "record.advice_to_pupil != 'x'"),
            Some("record_changed on advice_to_pupil, written by an update"),
        ),
        // A related record's rule would refuse the source's write, or clear unseen.
        (
            &child,
            &sent,
            rule("homework", "record.status != 'submitted'"),
            Some("probe sets or checks internal field homework"),
        ),
    ] {
        let mut all = edits.to_vec();
        // The pack's own cascade onto sections may not meet the patched rule.
        for line in &roster {
            all.push((PART, line, ""));
        }
        all.push((PART, "  sections: { entity: report_section, on: occurrence_id, to: occurrence_id, many: true }\n", ""));
        all.push((AUTO, run, trigger));
        if !rule.is_empty() {
            all.push((SECTION, "\nrelations:\n", &rule));
        }
        match (tutoring_with_all(&all), needle) {
            (Ok(_), None) => {}
            (Ok(_), Some(n)) => panic!("FORM HIDDEN WRITE: no refusal: {n}"),
            (Err(e), None) => panic!("a rule that hides nothing is refused: {e}"),
            (Err(e), Some(n)) => {
                assert!(
                    e.to_string().contains(n),
                    "FORM HIDDEN WRITE: no refusal: {n}, but {e}"
                )
            }
        }
    }
}

/// ADR 004 field masks: an update whose list names an internal field is a hidden write, so a run fired by a field
/// that update may write would tell when it happened; a field no hidden write sets fires runs as before.
#[test]
fn record_changed_follows_no_hidden_update() {
    const AUTO: &str = "packs/tutoring/automations.yaml";
    let trigger = "    trigger: { relative_time: { entity: report_section, field: due_at, offset: { minutes: 0 } } }\n    when: \"record.status == 'draft'\"\n";
    let on = |field: &str| {
        format!(
            "    trigger: {{ record_changed: {{ entity: report_section, fields: [{field}] }} }}\n"
        )
    };
    // `due_at` is written by no hidden write: a run on its change loads.
    tutoring_with(AUTO, trigger, &on("due_at")).expect("a field no hidden write sets fires runs");
    // The section's update list names internal fields (the parent view), so an update is a hidden write: a run on a
    // visible field it may write would tell when it happened.
    let e = tutoring_with(AUTO, trigger, &on("message_to_parent"))
        .expect_err("no refusal: record_changed on message_to_parent, written by an update");
    assert!(
        e.to_string().contains(
            "record_changed on message_to_parent, written by an update, which may set an internal field"
        ),
        "{e} does not refuse a run after a hidden update"
    );
}

/// A rederive may follow named fields (`on_set`): they exist, go with a rederive, and none is internal, for the
/// target's new state would tell every reader when a hidden field was set. A derived rule reads the attendance of
/// the participations for the same reason only where no mask hides it.
#[test]
fn a_rederive_follows_only_visible_fields() {
    const PART: &str = "packs/tutoring/blueprints/participation.yaml";
    let line = "  - { relation: occurrence, rederive: true, on_set: [attendance, status] }";
    refused(
        PART,
        line,
        "  - { relation: occurrence, rederive: true, on_set: [mood] }",
        "on_set: no field mood",
    );
    refused(
        PART,
        line,
        "  - { relation: occurrence, fields: [site_id], on_set: [attendance] }",
        "on_set goes with rederive or assign",
    );
    refused(
        PART,
        line,
        "  - { relation: occurrence, rederive: true, on_set: [attendance_note] }",
        "on_set attendance_note is internal",
    );
    let e = tutoring_with_all(&[
        // The other cascades stay, so the line goes whole.
        (PART, &format!("{line}\n"), ""),
        (
            PART,
            "internal: [attendance_note]",
            "internal: [attendance, attendance_note]",
        ),
    ])
    .expect_err("no refusal: a derived rule over a hidden attendance");
    assert!(
        e.to_string().contains("derived rule done"),
        "a derived state reads a hidden attendance: {e}"
    );
}

/// k-session-states: a mark is a text field with options that only the derivation writes and that decides nothing, given
/// by rules over what every reader of the record may see.
#[test]
fn a_mark_is_checked_at_load() {
    const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
    const CLOSED: &str = "      - { value: closed, when: \"";
    let mark = |from: &str, to: &str, needle: &str| refused(OCC, from, to, needle);
    mark(
        "  - field: phase\n",
        "  - field: starts_at\n",
        "mark starts_at: not a nullable text field",
    );
    mark(
        "phase, type: text, nullable: true,",
        "phase, type: text,",
        "mark phase: not a nullable text field",
    );
    mark(
        "- { value: closed,",
        "- { value: shut,",
        "shut is not one of its options",
    );
    mark(
        CLOSED,
        "      - { value: closed, when: starts_at }\n      - { value: closed, when: \"",
        "mark phase: closed:",
    );
    mark(
        "  - { fields: [provider_id, meeting_type], when: \"true\" }",
        "  - { fields: [provider_id, meeting_type], when: \"true\" }\n  - { fields: [title], when: \"record.phase == 'closed'\" }",
        "mark phase: lock reads it",
    );
    mark(
        "\nrules:\n",
        "\nrules:\n  - { require: \"record.phase != 'closed'\", refused: occurrence.ends_before_start }\n",
        "mark phase: a record rule reads it",
    );
    mark(
        "\nupdate: { module_only: true }\n",
        "\nupdate: { module_only: true, fields: [phase] }\n",
        "mark phase: a create, an update or a command sets it",
    );
    mark(
        "      absent_party: \"'beneficiary'\"\n",
        "      absent_party: \"'beneficiary'\"\n      phase: \"'closed'\"\n",
        "mark phase: a create, an update or a command sets it",
    );
    mark(
        CLOSED,
        "      - { value: closed, when: \"related.attendance.exists(p, p.attendance_note != null)\" }\n      - { value: closed, when: \"",
        "mark closed reads internal field",
    );
    mark(
        "  sections: { entity: report_section, on: id, to: occurrence_id, many: true }",
        "  sections: { entity: report_section, on: id, to: occurrence_id, many: true, read: visible }",
        "read by mark closed; record rules only",
    );
    // A module that may be off holds what a mark reads, as long as nothing else reads it.
    let all = "related.sections.all(s, s.status == 'validated')";
    let guard =
        "      - { require: \"record.parent_id == null || related.parent.status == 'archived'\"";
    let asks = format!(
        "      - {{ require: \"{all}\", refused: occurrence.joint_not_archived }}\n{guard}"
    );
    mark(
        guard,
        &asks,
        "occurrence.sections refers to module reporting",
    );
    let rule =
        format!("\nrules:\n  - {{ require: \"{all}\", refused: occurrence.ends_before_start }}\n");
    mark(
        "\nrules:\n",
        &rule,
        "occurrence.sections refers to module reporting",
    );
    mark(
        "        stays: \"kind == 'tutorial' && delivery_mode == 'remote' && status == 'in_progress' && now >= starts_at && !participations.exists(p, p.role == 'provider'",
        "        stays: \"now >= never && !participations.exists(p, p.role == 'provider'",
        "mark provider_alert: missing:",
    );
    refused(
        "packs/tutoring/blueprints/session_feedback.yaml",
        "\nfields:\n",
        "\nmarks:\n  - { field: probe, rules: [{ value: x, when: \"true\" }] }\nfields:\n  - { name: probe, type: text, nullable: true, label: field.common.id }\n",
        "mark probe: the blueprint derives no status",
    );
    refused(
        SECTION,
        "relation: occurrence, rederive: true, marks_only: true,",
        "relation: report, rederive: true, marks_only: true,",
        "marks_only goes with rederive, on an entity with marks",
    );
}

/// k-pair-lifecycle: an assign cascade follows named fields, points a nullable reference an update may set at a record of
/// its own entity, and no hidden field decides or shows what it writes.
#[test]
fn an_assign_cascade_is_checked_at_load() {
    const PAIR: &str = "packs/tutoring/blueprints/engagement.yaml";
    let assign = "    assign: { field: managed_by, from: referent_person, when: \"record.kind == 'staff' && record.status != 'archived'\" }\n";
    let head = "  - relation: provider_person\n    on_set: [referent_id]\n";
    let with = |x: &str| format!("    assign: {{ {x} }}\n");
    for (from, to, needle) in [
        (
            head,
            "  - relation: provider_person\n".into(),
            "assign goes with on_set",
        ),
        (
            head,
            "  - relation: provider_person\n    on_set: [mood]\n".into(),
            "on_set: no field mood",
        ),
        (
            head,
            "  - relation: provider_person\n    on_set: [referent_id]\n    clear: [managed_by]\n"
                .into(),
            "exactly one",
        ),
        (
            assign,
            with("field: managed_by, from: nobody"),
            "no many relation nobody",
        ),
        (
            assign,
            with("field: last_name, from: referent_person"),
            "last_name is not a nullable reference to individual",
        ),
        (
            assign,
            with("field: managed_by, from: referent_roles"),
            "managed_by is not a nullable reference to membership",
        ),
        (
            assign,
            with("field: managed_by, from: referent_person, when: \"record.nope == 1\""),
            "assign: when:",
        ),
        (
            assign,
            with("field: managed_by, from: referent_person, when: \"record.notes != null\""),
            "when reads internal field notes of individual",
        ),
    ] {
        refused(PAIR, from, &to, needle);
    }
}

/// Planning T7: a command's cascade hands its writes only to a declared principal the run command admits, gives it
/// inputs of the declared types, reads a boolean `when`, and clears only what a plain update may empty and no mask
/// hides.
#[test]
fn a_handed_over_cascade_is_checked_at_load() {
    const PAIR: &str = "packs/tutoring/blueprints/engagement.yaml";
    let inputs = "    inputs: { reason: other, detail: pair_ended }\n";
    let when = "    when: \"record.status == 'planned' && record.starts_at > now && record.kind != 'joint'\"\n";
    let release = "    run: release_places\n    inputs: { count: \"1\" }\n    run_as: pair_end\n";
    let person = "{ relation: provider_person, command: end_pair, clear: [managed_by],";
    let person_when =
        "command: end_pair, clear: [managed_by], when: \"record.status != 'archived'\",";
    for (from, to, needle) in [
        (
            "    run_as: pair_end\n",
            "    run_as: nobody\n",
            "run_as nobody is not a declared principal",
        ),
        (
            inputs,
            "    inputs: { reason: whim }\n",
            "input reason: \"whim\" is not one of its options",
        ),
        (
            inputs,
            "    inputs: { why: other }\n",
            "input why is not declared by the command",
        ),
        (
            inputs,
            "",
            "cancel requires input reason that end_pair lacks",
        ),
        (
            when,
            "    when: \"record.nope == 1\"\n",
            "cascade over sessions: when:",
        ),
        (
            when,
            "    when: \"record.title\"\n",
            "cascade over sessions: when:",
        ),
        (
            release,
            "    run: set_places\n    inputs: { slots: \"1\" }\n    run_as: pair_end\n",
            "set_places cannot be run by a flow",
        ),
        // As the caller it would reach a module that can be off.
        (
            release,
            "    run: release_places\n    inputs: { count: \"1\" }\n",
            "refers to module matching",
        ),
        (
            person,
            "{ relation: provider_person, command: end_pair, clear: [last_name],",
            "last_name is not a nullable field an update of individual may set",
        ),
        (
            person,
            "{ relation: provider_person, command: end_pair, clear: [notes],",
            "notes is internal on individual",
        ),
        // The visible field it clears (or leaves) would tell the hidden one, however the condition spells it.
        (
            person_when,
            "command: end_pair, clear: [managed_by], when: \"record.notes != null\",",
            "when reads internal field notes of individual",
        ),
        (
            person_when,
            "command: end_pair, clear: [managed_by], when: \"record.status != 'archived' && has(record.notes)\",",
            "when reads internal field notes of individual",
        ),
        (
            person_when,
            "command: end_pair, clear: [managed_by], when: \"record['notes'] != null\",",
            "cascade over provider_person: when reads internal field",
        ),
        (
            person_when,
            "command: end_pair, clear: [managed_by], when: \"[record].exists(r, r.notes != null)\",",
            "cascade over provider_person: when reads internal field",
        ),
        (
            person,
            "{ relation: provider_person, command: gone, clear: [managed_by],",
            "no command gone",
        ),
        (
            person,
            "{ relation: provider_person, clear: [managed_by],",
            "when goes with command or assign",
        ),
    ] {
        refused(PAIR, from, to, needle);
    }
}

/// ADR 004 field masks: a cascade writes the records its relation links, whose histories other readers see; one that
/// follows a hidden write of the source is refused at load. The pack's own cascades (on occurrences, which hold no
/// internal field) load.
#[test]
fn cascades_follow_no_hidden_write() {
    const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
    assert!(
        tutoring()
            .blueprint("occurrence")
            .is_some_and(|b| !b.cascades.is_empty()),
        "the pack's cascades load"
    );
    let update = "update:\n  fields: [summary, progress, homework, next_steps, subject, rating_overall, rating_attention, rating_engagement, rating_participation, rating_understanding, rating_focus, rating_motivation, rating_autonomy, activities, activities_other, confidential_note, cross_curricular, advice_to_pupil, message_to_pupil, message_to_parent, subject_1_id, subject_2_id, subject_3_id, feeling, feeling_id, activity_ids, comment]\n";
    for (cascade, hidden_update, needle) in [
        (
            "  - { relation: scores, command: send_back, run: x }\n",
            false,
            "cascade over scores: send_back may set an internal field",
        ),
        (
            "  - { relation: scores, fields: [returned_reason] }\n",
            false,
            "cascade over scores: returned_reason is internal",
        ),
        (
            "  - { relation: scores, fields: [validated_at] }\n",
            false,
            "cascade over scores: validated_at is written by reopen",
        ),
        (
            "  - { relation: scores, fields: [message_to_parent] }\n",
            true,
            "cascade over scores: message_to_parent is written by an update",
        ),
        (
            "  - { relation: report, rederive: true }\n",
            false,
            "cascade over report: rederive follows state changes",
        ),
    ] {
        let mut to = update.to_string();
        if hidden_update {
            to = to.replacen("feeling, comment]", "feeling, comment, returned_reason]", 1);
        }
        let added = format!("\ncascades:\n{cascade}");
        let edits = [
            (SECTION, update, to.as_str()),
            (SECTION, "\ncascades:\n", &added),
        ];
        let e = tutoring_with_all(&edits).expect_err(&format!("no refusal: {needle}"));
        assert!(
            e.to_string().contains(needle),
            "{e} does not refuse a cascade following a hidden write: {needle}"
        );
    }
}

/// ADR 004 field masks: a cascade from a blueprint without internal fields (a report, through a probe relation to its
/// sections) may not write a hidden field of its target: a command cascade whose `run` may set one (the report's
/// history would show the inputs it passes and when), a fields cascade onto a field internal there or written there by
/// a hidden write.
#[test]
fn cascades_write_no_hidden_field_of_their_target() {
    const REPORT: &str = "packs/tutoring/blueprints/report.yaml";
    const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
    let src = tutoring_sources();
    let relations = "relations:\n";
    let with = |cascade: &str, section: &[(&str, &str)]| {
        let files: Vec<(&str, String)> = src
            .files
            .iter()
            .map(|(p, t)| {
                let mut t = t.to_string();
                if *p == REPORT {
                    t = t.replacen(
                        relations,
                        "relations:\n  sections: { entity: report_section, on: id, to: report_id, many: true }\n",
                        1,
                    );
                    t = t.replacen("\ncascades:\n", &format!("\ncascades:\n{cascade}"), 1);
                }
                if *p == SECTION {
                    for (from, to) in section {
                        assert!(t.contains(from), "{from:?}");
                        t = t.replacen(from, to, 1);
                    }
                }
                (*p, t)
            })
            .collect();
        Manifest::from_sources(&Sources {
            files: files.iter().map(|(p, t)| (*p, t.as_str())).collect(),
        })
    };
    let internal = "  internal: [author_id, handed_in_by, returned_reason, returned_at, reminded_at, summary, progress, homework, next_steps, subject, rating_overall, rating_attention, rating_engagement, rating_participation, rating_understanding, rating_focus, rating_motivation, rating_autonomy, activities, activities_other, confidential_note, cross_curricular, coordinator_observation, subject_1_id, subject_2_id, subject_3_id, feeling, feeling_id, feeling_label, feeling_code, activity_ids, activity_labels, comment, occurrence_kind, occurrence_mode]\n";
    for (cascade, section, needle) in [
        (
            "  - { relation: sections, command: sign, run: send_back }\n",
            vec![],
            "cascade over sections: send_back sets or checks internal field",
        ),
        (
            "  - { relation: sections, fields: [message_to_pupil] }\n",
            vec![(
                internal,
                "  internal: [author_id, handed_in_by, returned_reason, returned_at, reminded_at, summary, progress, homework, next_steps, subject, rating_overall, rating_attention, rating_engagement, rating_participation, rating_understanding, rating_focus, rating_motivation, rating_autonomy, activities, activities_other, confidential_note, cross_curricular, coordinator_observation, subject_1_id, subject_2_id, subject_3_id, feeling, feeling_id, feeling_label, feeling_code, activity_ids, activity_labels, comment, occurrence_kind, message_to_pupil]\n",
            )],
            "cascade over sections: message_to_pupil is internal on report_section",
        ),
        (
            "  - { relation: sections, fields: [message_to_parent] }\n",
            vec![(
                "update:\n  fields: [summary, progress, homework, next_steps, subject, rating_overall, rating_attention, rating_engagement, rating_participation, rating_understanding, rating_focus, rating_motivation, rating_autonomy, activities, activities_other, confidential_note, cross_curricular, advice_to_pupil, message_to_pupil, message_to_parent, subject_1_id, subject_2_id, subject_3_id, feeling, feeling_id, activity_ids, comment]",
                "update:\n  fields: [summary, progress, homework, next_steps, subject, rating_overall, rating_attention, rating_engagement, rating_participation, rating_understanding, rating_focus, rating_motivation, rating_autonomy, activities, activities_other, confidential_note, cross_curricular, advice_to_pupil, message_to_pupil, message_to_parent, subject_1_id, subject_2_id, subject_3_id, feeling, feeling_id, activity_ids, comment, returned_reason]",
            )],
            "cascade over sections: message_to_parent is written on report_section by an update",
        ),
    ] {
        let e = with(cascade, &section).expect_err(&format!("no refusal: {needle}"));
        assert!(
            e.to_string().contains(needle),
            "{e} does not refuse a cascade writing a hidden field of its target: {needle}"
        );
    }
    // A field visible on both sides and written by no hidden write there: the shape loads past this check.
    let e = with("  - { relation: sections, fields: [due_at] }\n", &[]);
    assert!(
        e.as_ref()
            .map_or_else(|e| !e.to_string().contains("hidden"), |_| true)
            && e.as_ref()
                .err()
                .is_none_or(|e| !e.to_string().contains("internal")),
        "a visible field is refused: {e:?}"
    );
}

/// ADR 004 field masks: what the kernel computes from stored values and shows every reader (a derived state, an
/// instant, a timer's message, a presence) may not read an internal field; nor may a command's `set` copy one into a
/// visible field (a `set` of an internal field may read them: the pack's send_back and reopen load).
#[test]
fn computed_answers_and_set_copies_read_no_internal_field() {
    const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
    let locks = "locks:\n";
    let cases = [
        (
            locks,
            "timers:\n  - { id: probe, field: returned_at, when: \"true\", notify: [] }\nlocks:\n",
            "timer probe is on internal field returned_at",
        ),
        (
            locks,
            "timers:\n  - { id: probe, field: due_at, when: \"returned_reason == null\", notify: [] }\nlocks:\n",
            "timer probe reads internal field returned_reason",
        ),
        (
            locks,
            "instants:\n  - { name: back, field: returned_at, offset_key: occurrence.join_window_minutes }\nlocks:\n",
            "instant back is on internal field returned_at",
        ),
        (
            locks,
            "participants:\n  author: [author_id]\nlocks:\n",
            "participant role author names internal field author_id",
        ),
        (
            locks,
            "derived:\n  applies_in: [submitted]\n  at: [returned_at]\n  rules:\n    - { state: validated, when: \"true\" }\nlocks:\n",
            "derived at returned_at is internal",
        ),
        (
            locks,
            "derived:\n  applies_in: [submitted]\n  at: [due_at]\n  rules:\n    - { state: validated, when: \"returned_reason != null\" }\nlocks:\n",
            "derived rule for validated reads internal field returned_reason",
        ),
        (
            "    set:\n      validated_at: now\n",
            "    set:\n      validated_at: now\n      message_to_parent: record.author_id\n",
            "command approve: set message_to_parent reads internal field author_id",
        ),
    ];
    for (from, to, needle) in cases {
        let e = tutoring_with(SECTION, from, to).expect_err(&format!("no refusal: {needle}"));
        assert!(
            e.to_string().contains(needle),
            "{e} does not refuse a computed answer reading a hidden field: {needle}"
        );
    }
}

/// ADR 004 field masks: a cascade's `run` whose checks read a hidden field of the target fails the source's write by
/// it, so the source's visible history would tell what every child holds (a probe relation from a report to its
/// sections; approve's four-eyes guard reads the author).
#[test]
fn a_cascade_run_checks_no_hidden_field_of_its_target() {
    const REPORT: &str = "packs/tutoring/blueprints/report.yaml";
    let src = tutoring_sources();
    let files: Vec<(&str, String)> = src
        .files
        .iter()
        .map(|(p, t)| {
            let mut t = t.to_string();
            if *p == REPORT {
                t = t.replacen(
                    "relations:\n",
                    "relations:\n  sections: { entity: report_section, on: id, to: report_id, many: true }\n",
                    1,
                );
                t = t.replacen("\ncascades:\n", "\ncascades:\n  - { relation: sections, command: sign, run: approve }\n", 1);
            }
            (*p, t)
        })
        .collect();
    let e = Manifest::from_sources(&Sources {
        files: files.iter().map(|(p, t)| (*p, t.as_str())).collect(),
    })
    .expect_err(
        "no refusal: cascade over sections: approve sets or checks internal field author_id",
    );
    assert!(
        e.to_string()
            .contains("cascade over sections: approve sets or checks internal field author_id"),
        "{e} does not refuse a cascade run checking a hidden field"
    );
}

/// ADR 004 field masks: a relation keyed by an internal field (`on: author_id`) finds the record the hidden value
/// names, so a `set` of a visible field or a timer condition reading through it reads the internal field.
#[test]
fn a_relation_keyed_by_an_internal_field_is_an_internal_read() {
    const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
    let src = tutoring_sources();
    let with = |extra: &[(&str, &str)]| {
        let files: Vec<(&str, String)> = src
            .files
            .iter()
            .map(|(p, t)| {
                let mut t = t.to_string();
                if *p == SECTION {
                    t = t.replacen(
                        "relations:\n",
                        "relations:\n  writer: { entity: report, on: author_id }\n",
                        1,
                    );
                    for (from, to) in extra {
                        assert!(t.contains(from), "{from:?}");
                        t = t.replacen(from, to, 1);
                    }
                }
                (*p, t)
            })
            .collect();
        Manifest::from_sources(&Sources {
            files: files.iter().map(|(p, t)| (*p, t.as_str())).collect(),
        })
    };
    for (extra, needle) in [
        (
            (
                "    set:\n      validated_at: now\n",
                "    set:\n      validated_at: now\n      message_to_parent: related.writer.summary\n",
            ),
            "command approve: set message_to_parent reads internal field author_id",
        ),
        (
            (
                "locks:\n",
                "timers:\n  - { id: probe, field: due_at, when: \"related.writer.status == 'signed'\", notify: [] }\nlocks:\n",
            ),
            "timer probe reads internal field author_id",
        ),
    ] {
        let e = with(&[extra]).expect_err(&format!(
            "no refusal of a read through a hidden key: {needle}"
        ));
        assert!(
            e.to_string().contains(needle),
            "{e} does not refuse a read through a relation keyed by a hidden field: {needle}"
        );
    }
}

/// Field rules (demo lane A2): an int's `min`/`max` and a multi-select (`multiple`: a json list of options) are
/// declared where they fit, and refused elsewhere at load.
#[test]
fn int_ranges_and_multi_selects_fit_their_field_types() {
    const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
    let rating = "  - { name: rating_focus, type: int, nullable: true, label: field.report_section.rating_focus, rules: { min: 1, max: 5 } }\n";
    let activities = "rules: { multiple: true, options: [reading, exercises, discussion, revision, test_prep, lesson] } }\n";
    // The pack itself: ratings 1 to 5 and the activities as a multi-select.
    let b = tutoring().blueprint("report_section").cloned().unwrap();
    let rules = |n: &str| b.fields.iter().find(|f| f.name == n).unwrap().rules.clone();
    assert_eq!(
        (rules("rating_focus").min, rules("rating_focus").max),
        (Some(1), Some(5))
    );
    assert!(rules("activities").multiple);
    for (from, to, needle) in [
        (
            rating,
            "  - { name: rating_focus, type: int, nullable: true, label: field.report_section.rating_focus, rules: { min: 5, max: 1 } }\n",
            "rating_focus: min > max",
        ),
        (
            rating,
            "  - { name: rating_focus, type: text, nullable: true, label: field.report_section.rating_focus, rules: { min: 1, max: 5 } }\n",
            "rating_focus: min and max apply to int and decimal fields only",
        ),
        (
            rating,
            "  - { name: rating_focus, type: int, nullable: true, default: 9, label: field.report_section.rating_focus, rules: { min: 1, max: 5 } }\n",
            "rating_focus: default is outside min and max",
        ),
        (
            activities,
            "rules: { multiple: true, max_count: 6, options: [reading, exercises, discussion, revision, test_prep, lesson] } }\n",
            "activities: max_count is 1 or more, on a multiple field, below the number of its options",
        ),
        (
            activities,
            "rules: { multiple: true, max_count: 0, options: [reading, exercises, discussion, revision, test_prep, lesson] } }\n",
            "activities: max_count is 1 or more, on a multiple field, below the number of its options",
        ),
        (
            rating,
            "  - { name: rating_focus, type: int, nullable: true, label: field.report_section.rating_focus, rules: { max_count: 2 } }\n",
            "rating_focus: max_count is 1 or more, on a multiple field, below the number of its options",
        ),
        (
            activities,
            "default: '[\"reading\", \"lesson\"]', rules: { multiple: true, max_count: 1, options: [reading, exercises, discussion, revision, test_prep, lesson] } }\n",
            "activities: default is not a list of its options, each once",
        ),
        (
            activities,
            "rules: { multiple: true } }\n",
            "activities: multiple needs a json field with options or a ref (not both) and no schema",
        ),
        (
            "  - { name: activities, type: json, nullable: true,",
            "  - { name: activities, type: json, nullable: true, default: '[\"reading\", \"swimming\"]',",
            "activities: default is not a list of its options, each once",
        ),
        (
            "  - { name: activities, type: json, nullable: true,",
            "  - { name: activities, type: json, nullable: true, default: '[\"reading\", \"reading\"]',",
            "activities: default is not a list of its options, each once",
        ),
        (
            "  - { name: activities, type: json,",
            "  - { name: activities, type: text,",
            "activities: multiple needs a json field with options or a ref (not both) and no schema",
        ),
        (
            activities,
            "rules: { options: [exercises, reading] } }\n",
            // Options on a json field without `multiple`: a json field needs its schema then (H9).
            "activities: a json field needs a declared schema (H9)",
        ),
    ] {
        refused(SECTION, from, to, needle);
    }
}

/// `requires` (a command's required fields, declared): only fields of the record, never its id or lifecycle field.
#[test]
fn a_command_requires_fields_of_its_record() {
    const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
    const AT: &str = "    subject_field: author_id\n";
    let with = |line: &str| format!("{AT}    {line}\n");
    for (bad, needle) in [
        (
            "nonsense",
            "requires nonsense, which is not a field it can require",
        ),
        (
            "status",
            "requires status, which is not a field it can require",
        ),
        ("id", "requires id, which is not a field it can require"),
    ] {
        refused(
            SECTION,
            AT,
            &with(&format!("requires: [{bad}, cross_curricular]")),
            needle,
        );
    }
    // Each once, and never a field given with the command.
    refused(
        SECTION,
        AT,
        &with("requires: [cross_curricular, cross_curricular]"),
        "command hand_in: requires cross_curricular twice",
    );
    refused(
        SECTION,
        AT,
        &with("requires: [cross_curricular]\n    fields: [cross_curricular]"),
        "command hand_in: cross_curricular is both required and given with the command",
    );
}

/// Staff who hand a report in for its author are asked for exactly what the author is.
#[test]
fn a_report_handed_in_for_its_author_asks_for_the_same() {
    let b = tutoring().blueprint("report_section").unwrap();
    let asks = |name: &str| {
        let c = &b.commands[name];
        assert!(!c.requires_when.is_empty() && !c.given_by.is_empty());
        // The one guard more: it is for someone else's report.
        let own = c
            .guards
            .iter()
            .position(|g| format!("{g:?}").contains("own_hand_in"));
        assert_eq!(own, (name == "hand_in_for").then_some(0), "{name}");
        let guards = &c.guards[own.map_or(0, |i| i + 1)..];
        format!("{:?} {:?} {guards:?}", c.requires_when, c.given_by)
    };
    assert_eq!(asks("hand_in"), asks("hand_in_for"), "THE SAME FORM");
}

/// `given_by`: a field the command requires, answered for by another that may hold no value and is asked by nothing.
#[test]
fn a_command_takes_another_answer_for_a_field_it_requires() {
    const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
    const GIVEN: &str = "    given_by: &given { activities: activity_ids, feeling: feeling_id, activity_ids: activities_other }\n";
    for (to, e) in [
        (
            "{ progress: activity_ids }",
            "progress is not a field the command requires",
        ),
        (
            "{ activities: feeling }",
            "feeling cannot answer for activities",
        ),
        (
            "{ activities: report_id }",
            "report_id cannot answer for activities",
        ),
        (
            "{ activities: submitted_at }",
            "submitted_at cannot answer for activities",
        ),
        (
            "{ activities: nonsense }",
            "nonsense cannot answer for activities",
        ),
    ] {
        refused(
            SECTION,
            GIVEN,
            &format!("    given_by: &given {to}\n"),
            &format!("command hand_in: given_by: {e}"),
        );
    }
}

/// `requires_when` (G67): a command requires an entry's fields when the record's `when` fields each hold a listed
/// value. Checked at load: a `when` field has declared options and lists only them (null only where the field may
/// hold none), the command neither gives nor sets it; each entry requires fields `requires` could name, once.
#[test]
fn a_command_requires_fields_by_declared_values() {
    const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
    const MEETING: &str = "      - { when: { occurrence_kind: [meeting] }, fields: [subject_1_id, feeling, comment, summary, rating_overall, rating_engagement, next_steps], fields_key: report.required_for_meetings }";
    let b = tutoring().blueprint("report_section").cloned().unwrap();
    let rw = &b.commands["hand_in"].requires_when;
    assert_eq!(rw.len(), 6);
    // Nothing is asked of a session the pupil did not come to, unless the agency lists it.
    let absent = Some("related.occurrence.status == 'beneficiary_absent'");
    assert_eq!(rw[4].only_if.as_deref(), absent);
    assert_eq!(rw[5].only_if.as_deref(), absent);
    assert_eq!(
        tutoring()
            .key("report.required_when_absent")
            .unwrap()
            .default,
        serde_json::json!([])
    );
    assert_eq!(
        rw[0].when_in["occurrence_mode"],
        vec![Some("remote".to_string()), None]
    );
    assert!(rw[0].fields.contains(&"activities".to_string()));
    assert_eq!(rw[1].fields_key.as_deref(), Some("report.required_on_site"));
    // Today's requirements are the defaults of the three settings.
    let default = |k: &str| tutoring().key(k).unwrap().default.clone();
    for k in ["report.required_on_site", "report.required_for_meetings"] {
        assert_eq!(
            default(k),
            serde_json::json!(["subject_1_id", "feeling", "comment"])
        );
    }
    assert_eq!(
        default("report.required_by_video")
            .as_array()
            .unwrap()
            .len(),
        11
    );
    let needle = |e: &str| format!("command hand_in: requires_when: {e}");
    for (to, e) in [
        (
            "      - { when: { role: [provider] }, fields: [subject_1_id, feeling, comment] }",
            "when role: not a field with declared values",
        ),
        (
            "      - { when: { activities: [reading] }, fields: [subject_1_id, comment] }",
            "when activities: not a field with declared values",
        ),
        // A reference is asked only whether it holds one: ids differ per agency.
        (
            "      - { when: { feeling_id: [good, null] }, fields: [subject_1_id, comment] }",
            "when feeling_id: not a field with declared values",
        ),
        (
            "      - { when: { occurrence_mode: [online] }, fields: [subject_1_id, comment] }",
            "when occurrence_mode: online is not one of its options",
        ),
        (
            "      - { when: { occurrence_mode: [] }, fields: [subject_1_id, comment] }",
            "when occurrence_mode: no value listed",
        ),
        (
            "      - { when: {}, fields: [subject_1_id, comment] }",
            "an entry needs a `when` and `fields`",
        ),
        (
            "      - { when: { occurrence_mode: [in_person] }, fields: [] }",
            "an entry needs a `when` and `fields`",
        ),
        (
            "      - { when: { occurrence_mode: [in_person] }, fields: [nonsense] }",
            "nonsense is not a field it can require",
        ),
        (
            "      - { when: { occurrence_mode: [in_person] }, fields: [status] }",
            "status is not a field it can require",
        ),
        (
            "      - { when: { occurrence_mode: [in_person] }, fields: [feeling, feeling] }",
            "feeling is required twice",
        ),
        (
            "      - { when: { occurrence_kind: [meeting] }, fields: [comment], fields_key: report.no_such_key }",
            "report.no_such_key is no text_list key",
        ),
        (
            "      - { when: { occurrence_kind: [meeting] }, fields: [comment], fields_key: report.section_roles }",
            "report.section_roles is no text_list key",
        ),
        (
            "      - { when: { occurrence_kind: [meeting] }, fields: [comment], fields_key: report.required_for_meetings }",
            "report.required_for_meetings does not allow exactly",
        ),
        (
            "      - { when: { occurrence_kind: [meeting] }, fields: [comment], only_if: \"related.occurence.status == 'done'\" }",
            "only_if: ",
        ),
        (
            "      - { when: { occurrence_kind: [meeting] }, fields: [comment], only_if: \"related.occurrence.status\" }",
            "only_if: ",
        ),
        (
            "      - { when: { occurrence_kind: [meeting] }, fields: [comment], only_if: \"inputs == null\" }",
            "only_if reads inputs or instants",
        ),
        (
            "      - { when: { occurrence_kind: [meeting] }, fields: [comment], only_if: \"instants == null\" }",
            "only_if reads inputs or instants",
        ),
    ] {
        refused(SECTION, MEETING, to, &needle(e));
    }
    // Null only on a field that may hold none.
    refused(
        SECTION,
        "type: text, nullable: true, label: field.report_section.occurrence_mode,",
        "type: text, label: field.report_section.occurrence_mode,",
        &needle("when occurrence_mode: null on a field that always holds a value"),
    );
    // Never a field already required, or one the command gives or sets.
    refused(
        SECTION,
        "    subject_field: author_id\n",
        "    subject_field: author_id\n    requires: [feeling]\n",
        &needle("feeling is required twice"),
    );
    refused(
        SECTION,
        "    subject_field: author_id\n",
        "    subject_field: author_id\n    fields: [comment]\n",
        &needle("comment is both required and given with the command"),
    );
    refused(
        SECTION,
        "    set:\n      submitted_at: now\n",
        "    set:\n      submitted_at: now\n      occurrence_mode: \"'remote'\"\n",
        &needle("when occurrence_mode: the command gives or sets it"),
    );
}

/// ADR 004 field masks and `requires` (review of kernel#63): a cascade's `run` that requires an internal field of the
/// target reads it (its refusal fails the source's write), so it is refused at load like a guard reading it (a probe
/// relation from a report to its sections and a probe command requiring the internal summary).
#[test]
fn a_cascade_run_requiring_a_hidden_field_of_its_target_is_refused() {
    const REPORT: &str = "packs/tutoring/blueprints/report.yaml";
    const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
    const MODULE: &str = "packs/tutoring/modules/reporting.yaml";
    let src = tutoring_sources();
    let files: Vec<(&str, String)> = src
        .files
        .iter()
        .map(|(p, t)| {
            let mut t = t.to_string();
            match *p {
                REPORT => {
                    t = t.replacen(
                        "relations:\n",
                        "relations:\n  sections: { entity: report_section, on: id, to: report_id, many: true }\n",
                        1,
                    );
                    t = t.replacen("\ncascades:\n", "\ncascades:\n  - { relation: sections, command: sign, run: probe }\n", 1);
                }
                SECTION => {
                    t = t.replacen(
                        "  observe:\n",
                        "  probe:\n    label: command.report_section.observe\n    from: [submitted]\n    to: submitted\n    by: [user]\n    requires: [summary]\n  observe:\n",
                        1,
                    );
                }
                MODULE => {
                    t = t.replacen("report_section.observe,", "report_section.observe, report_section.probe,", 1);
                }
                _ => {}
            }
            (*p, t)
        })
        .collect();
    let e = Manifest::from_sources(&Sources {
        files: files.iter().map(|(p, t)| (*p, t.as_str())).collect(),
    })
    .expect_err("no refusal: cascade over sections: probe sets or checks internal field summary");
    assert!(
        e.to_string()
            .contains("cascade over sections: probe sets or checks internal field summary"),
        "{e} does not refuse a cascade run requiring a hidden field"
    );
}

/// The same where only the condition of what the run asks (`only_if`) reads the hidden field.
#[test]
fn a_cascade_run_asking_by_a_hidden_field_of_its_target_is_refused() {
    const REPORT: &str = "packs/tutoring/blueprints/report.yaml";
    const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
    let probe = |only_if: &str| {
        format!(
            "  probe:\n    label: command.report_section.observe\n    from: [submitted]\n    to: submitted\n    by: [user]\n    requires_when:\n      - {{ when: {{ occurrence_mode: [remote] }}, fields: [advice_to_pupil], only_if: \"{only_if}\" }}\n  observe:\n"
        )
    };
    for (only_if, hidden) in [
        ("record.summary != null", true),
        ("record.advice_to_pupil != null", false),
    ] {
        let probe = probe(only_if);
        let e = tutoring_edited(
            &[
                (SECTION, "  observe:\n", &probe),
                (SECTION, "comment, occurrence_kind, occurrence_mode]", "comment, occurrence_kind]"),
                (
                    REPORT,
                    "\nrelations:\n",
                    "\nrelations:\n  sections: { entity: report_section, on: id, to: report_id, many: true }\n",
                ),
                (
                    REPORT,
                    "\ncascades:\n",
                    "\ncascades:\n  - { relation: sections, command: sign, run: probe }\n",
                ),
            ],
            &[],
        )
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
        assert_eq!(
            e.contains("probe sets or checks internal field summary"),
            hidden,
            "ONLY IF {only_if}: {e}"
        );
    }
}

/// A family reads a validated report's messages and nothing it cannot see (ADR 004 field masks): the parent screen
/// names no internal field, so no column stays blank, and offers none of the report's forms or score rows; staff
/// keep the whole form.
#[test]
fn the_parent_report_screen_shows_only_what_families_read() {
    let m = tutoring();
    let internal = &m
        .blueprints
        .iter()
        .find(|b| b.entity == "report_section")
        .and_then(|b| b.access.as_ref())
        .expect("report sections declare access")
        .internal;
    let roles = |r: &str| std::collections::BTreeSet::from([r.to_string()]);
    fn walk<'a>(n: &'a ui::ResolvedNode, out: &mut Vec<&'a ui::ResolvedNode>) {
        out.push(n);
        n.children.iter().for_each(|c| walk(c, out));
    }
    let nodes = |r: &str| {
        let p = m
            .screen("route.reports", &Targets::default(), &roles(r))
            .expect("resolves");
        let mut out = Vec::new();
        walk(&p.root, &mut out);
        out.into_iter().cloned().collect::<Vec<_>>()
    };
    let parent = nodes("parent");
    for n in &parent {
        for f in &n.fields {
            assert!(!internal.contains(f), "{}: {f} is internal", n.id);
        }
        assert!(n.block != "form", "{}: a form for a parent", n.id);
    }
    let detail =
        |ns: &[ui::ResolvedNode]| ns.iter().find(|n| n.id == "detail").unwrap().fields.clone();
    for f in ["advice_to_pupil", "message_to_pupil", "message_to_parent"] {
        assert!(
            detail(&parent).contains(&f.to_string()),
            "parent detail lacks {f}"
        );
    }
    assert!(
        !parent.iter().any(|n| n.id == "scores"),
        "score rows for a parent"
    );
    let tutor = nodes("tutor");
    let form = tutor.iter().find(|n| n.id == "write_form").unwrap();
    for f in [
        "subject",
        "rating_overall",
        "activities",
        "message_to_parent",
    ] {
        assert!(form.fields.contains(&f.to_string()), "tutor form lacks {f}");
    }
}

/// A relation narrowed by `where` (a target text field equal to a literal, within its options) and `also` (a target
/// field equal to one of the record's own, of one type), never on an internal field nor on a cascade's relation.
#[test]
fn a_relation_narrows_by_declared_fields_only() {
    const LEARNER: &str = "packs/tutoring/blueprints/learner.yaml";
    let from = "where: { role: learner }, also: { org_unit_id: site_id }";
    assert!(tutoring_with(LEARNER, from, from).is_ok());
    for (to, needle) in [
        (
            "where: { nope: learner }, also: { org_unit_id: site_id }",
            "where nope",
        ),
        (
            "where: { actor_id: learner }, also: { org_unit_id: site_id }",
            "where actor_id",
        ),
        (
            "where: { role: learner }, also: { org_unit_id: first_name }",
            "also org_unit_id: first_name",
        ),
        (
            "where: { role: learner }, also: { org_unit_id: nope }",
            "also org_unit_id: nope",
        ),
    ] {
        refused(LEARNER, from, to, needle);
    }
    // An internal field neither narrows (the target's: participation's staff note) nor is narrowed by (the record's
    // own: a section's author), as for `to` and `on`.
    refused(
        "packs/tutoring/blueprints/occurrence.yaml",
        "  attendance: { entity: participation, on: id, to: occurrence_id, many: true }",
        "  attendance: { entity: participation, on: id, to: occurrence_id, many: true, where: { attendance_note: late } }",
        "where attendance_note",
    );
    refused(
        "packs/tutoring/blueprints/occurrence.yaml",
        "  attendance: { entity: participation, on: id, to: occurrence_id, many: true }",
        "  attendance: { entity: participation, on: id, to: occurrence_id, many: true, also: { attendance_note: title } }",
        "also attendance_note: title",
    );
    refused(
        "packs/tutoring/blueprints/report_section.yaml",
        "  scores: { entity: report_score, on: id, to: section_id, many: true }",
        "  scores: { entity: report_score, on: id, to: section_id, many: true, also: { section_id: author_id } }",
        "also section_id: author_id",
    );
    // A cascade finds its records by `on` alone.
    refused(
        "packs/tutoring/blueprints/occurrence.yaml",
        "  children: { entity: occurrence, on: id, to: parent_id, many: true }",
        "  children: { entity: occurrence, on: id, to: parent_id, many: true, where: { kind: joint } }",
        "a cascade's relation takes no where or also",
    );
}

/// A relation on a list of references reads the records of each of them for record rules on the moment a field is set.
/// Every use that would find the reader again from the related record is refused at load, naming the relation.
#[test]
fn a_relation_on_a_list_is_asked_when_a_field_is_set_only() {
    const M: &str = "packs/tutoring/blueprints/membership.yaml";
    refused(
        M,
        "on_set: [role, scope], settings",
        "settings",
        "relation scope_sheets (on a list): read by a rule that must always hold",
    );
    // However it is asked: how many there are counts too.
    for asked in [
        "related.scope_sheets.size() < 3",
        "size(related.scope_sheets) < 3",
    ] {
        let rule =
            format!("rules:\n  - {{ require: \"{asked}\", refused: site_profile.not_open }}\n");
        let got = tutoring_with(M, "rules:\n", &rule).map_err(|e| e.to_string());
        assert!(
            matches!(&got, Err(e) if e.contains("scope_sheets (on a list): read by a rule")),
            "ASKED HOW MANY: {asked}: {:?}",
            got.err()
        );
    }
    for to in [
        "on: scope, to: org_unit_id",
        "on: scope, to: org_unit_id, many: true, read: visible",
        "on: scope, to: org_unit_id, many: true, read: kernel",
    ] {
        refused(
            M,
            "on: scope, to: org_unit_id, many: true",
            to,
            "relation scope_sheets (on a list): many, read by the caller",
        );
    }
    // A text or a list that names no entity is no key.
    refused(
        M,
        "on: scope, to: org_unit_id",
        "on: role, to: org_unit_id",
        "role is not a Uuid field",
    );
}

/// `read: visible` (lesson ia-3): a relation the writer reads only partly is asked one question, whether a visible
/// row matches. Every other use is refused at load, naming the relation: a negation, a size, a comparison, an
/// `all`/`filter`, a ternary condition, a guard or another expression than a record rule, a cascade.
#[test]
fn a_visible_relation_is_only_asked_whether_a_seen_row_matches() {
    const IND: &str = "packs/tutoring/blueprints/individual.yaml";
    let from = "related.site_memberships_seen.exists(m, ";
    tutoring_with(IND, from, from).expect("the pack's own rule loads");
    for (to, why) in [
        ("!related.site_memberships_seen.exists(m, ", "negated"),
        ("related.site_memberships_seen.all(m, ", "all"),
        (
            "related.site_memberships_seen.filter(m, m.role == 'x').size() > 0 || related.site_memberships_seen.exists(m, ",
            "filter and size",
        ),
        (
            "related.site_memberships_seen.size() == 0 || related.site_memberships_seen.exists(m, ",
            "size",
        ),
        (
            "(related.site_memberships_seen.exists(m, m.role == 'x') ? true : false) || related.site_memberships_seen.exists(m, ",
            "ternary condition",
        ),
        (
            "related.site_memberships_seen.exists(m, m.role == 'x') == false || related.site_memberships_seen.exists(m, ",
            "comparison",
        ),
    ] {
        let e = tutoring_with(IND, from, to).expect_err(why);
        assert!(
            e.to_string()
                .contains("relation site_memberships_seen (read: visible)"),
            "{why}: {e}"
        );
    }
    // Not exists_one ("exactly one visible" is not "exactly one"); never a bare `related` (an index names a relation
    // the check cannot see); a rule reading it has on_set.
    for (to, why) in [
        ("related.site_memberships_seen.exists_one(m, ", "exists_one"),
        (
            "related['site_memberships_seen'].exists(m, ",
            "an index of related",
        ),
    ] {
        let e = tutoring_with(IND, from, to).expect_err(why);
        assert!(
            e.to_string()
                .contains("relation site_memberships_seen (read: visible)"),
            "{why}: {e}"
        );
    }
    let e = tutoring_with(
        IND,
        ", refused: individual.actor_not_member, on_set: [actor_id, site_id, kind] }",
        ", refused: individual.actor_not_member }",
    )
    .expect_err("a rule without on_set");
    assert!(e.to_string().contains("has no on_set"), "{e}");
    // Inside a ternary branch is a positive position.
    tutoring_with(
        IND,
        from,
        "(record.kind == 'x' ? related.site_memberships_seen.exists(m, true) : false) || related.site_memberships_seen.exists(m, ",
    )
    .expect("a ternary branch");
    // A cascade, a command's `set` and a lock are no record rules either.
    const OCC: &str = "packs/tutoring/blueprints/occurrence.yaml";
    let e = tutoring_edited(
        &[
            (
                OCC,
                "  children: { entity: occurrence, on: id, to: parent_id, many: true }\n",
                "  children: { entity: occurrence, on: id, to: parent_id, many: true }\n  children_seen: { entity: occurrence, on: id, to: parent_id, many: true, read: visible }\n",
            ),
            (
                OCC,
                "  - { relation: parent, rederive: true }\n",
                "  - { relation: parent, rederive: true }\n  - { relation: children_seen, fields: [classroom_id], in: [planned] }\n",
            ),
        ],
        &[],
    )
    .expect_err("a cascade's relation");
    assert!(
        e.to_string()
            .contains("relation children_seen (read: visible): a cascade's relation"),
        "{e}"
    );
    // A timer (decided by the system timer) and a derived rule are no record rules.
    let seen_children = (
        OCC,
        "  children: { entity: occurrence, on: id, to: parent_id, many: true }\n",
        "  children: { entity: occurrence, on: id, to: parent_id, many: true }\n  children_seen: { entity: occurrence, on: id, to: parent_id, many: true, read: visible }\n",
    );
    for (edit, why, needle) in [
        (
            (
                OCC,
                "kind != 'joint' && delivery_mode == 'remote' && status in ['planned', 'in_progress'] && !participations",
                "related.children_seen.exists(c, true) && kind != 'joint' && delivery_mode == 'remote' && status in ['planned', 'in_progress'] && !participations",
            ),
            "a timer",
            "relation children_seen (read: visible): read by timer provider_late",
        ),
        (
            (
                OCC,
                "when: \"now >= closes_at\"\n",
                "when: \"now >= closes_at && related.children_seen.exists(c, true)\"\n",
            ),
            "a derived rule",
            "relation children_seen (read: visible): read by derived",
        ),
    ] {
        let e = tutoring_edited(&[seen_children, edit], &[]).expect_err(why);
        assert!(e.to_string().contains(needle), "{why}: {e}");
    }
    // Fail closed: an expression kind the walk does not list is refused (a message literal, an optional field).
    for (to, why) in [
        (
            "google.protobuf.Int64Value{value: 1} == google.protobuf.Int64Value{value: 1} || related.site_memberships_seen.exists(m, ",
            "a message literal",
        ),
        (
            "related.?site_memberships_seen.hasValue() || related.site_memberships_seen.exists(m, ",
            "an optional field",
        ),
    ] {
        let e = tutoring_with(IND, from, to).expect_err(why);
        assert!(
            e.to_string()
                .contains("relation site_memberships_seen (read: visible)"),
            "{why}: {e}"
        );
    }
    // A guard is no record rule.
    const LEARNER: &str = "packs/tutoring/blueprints/learner.yaml";
    let e = tutoring_edited(
        &[
            (
                LEARNER,
                "relations:\n",
                "relations:\n  seen: { entity: membership, on: person_id, to: actor_id, many: true, read: visible }\n",
            ),
            (
                LEARNER,
                "    from: [active]\n    to: archived\n    by: [user]\n",
                "    from: [active]\n    to: archived\n    by: [user]\n    guards:\n      - { require: \"related.seen.exists(m, true)\", refused: engagement.same_referent }\n",
            ),
        ],
        &[],
    )
    .expect_err("a guard reading a visible relation");
    assert!(
        e.to_string()
            .contains("relation seen (read: visible): read by command archive guard"),
        "{e}"
    );
    let seen = (
        LEARNER,
        "relations:\n",
        "relations:\n  seen: { entity: membership, on: person_id, to: actor_id, many: true, read: visible }\n",
    );
    let e = tutoring_edited(
        &[
            seen,
            (
                LEARNER,
                "    by: [user]\n    fields: [group_id]\n",
                "    by: [user]\n    fields: [group_id]\n    set:\n      notes: \"related.seen.exists(m, true) ? 'x' : 'y'\"\n",
            ),
        ],
        &[],
    )
    .expect_err("a set reading a visible relation");
    assert!(
        e.to_string()
            .contains("relation seen (read: visible): read by command assign_group set notes"),
        "{e}"
    );
    let e = tutoring_edited(
        &[
            seen,
            (
                LEARNER,
                "    from: [active]\n    to: archived\n    by: [user]\n",
                "    from: [active]\n    to: archived\n    by: [user]\n    requires_when:\n      - { when: { mode: [remote] }, fields: [group_id], only_if: \"related.seen.exists(m, true)\" }\n",
            ),
        ],
        &[],
    )
    .expect_err("a requirement reading a visible relation");
    assert!(
        e.to_string()
            .contains("relation seen (read: visible): read by command archive requires_when"),
        "{e}"
    );
    // Fail closed in every expression of the blueprint: a message literal in a guard.
    let e = tutoring_edited(
        &[
            seen,
            (
                LEARNER,
                "    from: [active]\n    to: archived\n    by: [user]\n",
                "    from: [active]\n    to: archived\n    by: [user]\n    guards:\n      - { require: \"google.protobuf.Int64Value{value: 1} == google.protobuf.Int64Value{value: 1}\", refused: engagement.same_referent }\n",
            ),
        ],
        &[],
    )
    .expect_err("a message literal in a guard");
    assert!(
        e.to_string().contains("relation seen (read: visible)"),
        "a message literal in a guard: {e}"
    );
    let e = tutoring_edited(
        &[
            seen,
            (
                LEARNER,
                "relations:\n",
                "locks:\n  - { fields: [notes], when: \"related.seen.exists(m, true)\" }\nrelations:\n",
            ),
        ],
        &[],
    )
    .expect_err("a lock reading a visible relation");
    assert!(
        e.to_string()
            .contains("relation seen (read: visible): read by lock"),
        "{e}"
    );
}

/// KD3b, D13 part 2: a count's `where` list may hold `null` (the rows where the field holds no value: a section's
/// unscored rows), only on a field that may hold none; listed values beside it are still declared values.
#[test]
fn a_count_where_null_is_on_a_nullable_field_only() {
    let section = crate::tutoring().blueprint("report_section").unwrap();
    let unscored = section
        .read_model
        .counts
        .iter()
        .find(|c| c.name == "unscored_count")
        .expect("the section's unscored count");
    assert_eq!(unscored.where_in.get("score"), Some(&vec![None]));
    const IND: &str = "packs/tutoring/blueprints/individual.yaml";
    let from = "by: provider_id, on: actor_id, where: { status: [active, paused] }";
    // A nullable field with declared values: null alone, or with values.
    for to in [
        "by: provider_id, on: actor_id, where: { end_kind: [null] }",
        "by: provider_id, on: actor_id, where: { end_kind: [null, completed], status: [active] }",
    ] {
        tutoring_with(IND, from, to).expect(to);
    }
    let e = tutoring_with(
        IND,
        from,
        "by: provider_id, on: actor_id, where: { status: [null] }",
    )
    .expect_err("null on a field that is never null loads");
    assert!(
        e.to_string().contains(
            "count pairs_provided: where status: null on a field of engagement that always holds a value"
        ),
        "{e}"
    );
    let e = tutoring_with(
        IND,
        from,
        "by: provider_id, on: actor_id, where: { end_kind: [null, finished] }",
    )
    .expect_err("an undeclared value beside null loads");
    assert!(
        e.to_string()
            .contains("count pairs_provided: where end_kind: not a field with declared values"),
        "{e}"
    );
}

/// Counts keyed on another field of the record (`on`, a uuid) and narrowed by `where` (a target field with declared
/// values: options or the lifecycle's states, each listed value one of them).
#[test]
fn a_count_keys_on_a_uuid_and_narrows_by_declared_values() {
    const IND: &str = "packs/tutoring/blueprints/individual.yaml";
    let from = "by: provider_id, on: actor_id, where: { status: [active, paused] }";
    tutoring_with(IND, from, from).expect("the pack's own count loads");
    for (to, why) in [
        (
            "by: provider_id, on: actor_id, where: { status: [active, sleeping] }",
            "an undeclared state",
        ),
        (
            "by: provider_id, on: actor_id, where: { title: [x] }",
            "a field without declared values",
        ),
        (
            "by: provider_id, on: actor_id, where: { status: [] }",
            "no value",
        ),
        (
            "by: provider_id, on: first_name, where: { status: [active] }",
            "a text `on`",
        ),
        (
            "by: title, on: actor_id, where: { status: [active] }",
            "a text `by`",
        ),
    ] {
        let e = tutoring_with(IND, from, to).expect_err(why);
        assert!(e.to_string().contains("count pairs_provided"), "{why}: {e}");
    }
    // Never an internal field: a count keyed on one, or narrowed by one, would tell what it holds.
    let e = tutoring_edited(
        &[
            (
                IND,
                "  - { name: notes, type: text,",
                "  - { name: buddy_id, type: uuid, nullable: true, label: field.individual.actor }\n  - { name: notes, type: text,",
            ),
            (IND, "  internal: [email,", "  internal: [buddy_id, email,"),
            (
                IND,
                from,
                "by: provider_id, on: buddy_id, where: { status: [active, paused] }",
            ),
        ],
        &[],
    )
    .expect_err("an internal on");
    assert!(
        e.to_string().contains("count pairs_provided: on buddy_id"),
        "an internal on: {e}"
    );
    let e = tutoring_edited(
        &[
            (
                "packs/tutoring/blueprints/engagement.yaml",
                "    status: { field: status, kind: string }\n",
                "    status: { field: status, kind: string }\n  internal: [end_kind]\n",
            ),
            (
                IND,
                from,
                "by: provider_id, on: actor_id, where: { end_kind: [completed] }",
            ),
        ],
        &[],
    )
    .expect_err("an internal where");
    assert!(
        e.to_string()
            .contains("count pairs_provided: where end_kind"),
        "an internal where: {e}"
    );
    // A multi-select counts the rows that hold one of the values: one of its own.
    let e = tutoring_with(
        IND,
        "  counts:\n",
        "  counts:\n    - { name: followed_remote, entity: individual, by: managed_by, where: { modes: [by_phone] }, label: field.individual.modes }\n",
    )
    .expect_err("a multi-select where");
    assert!(
        e.to_string().contains("count followed_remote: where modes"),
        "a multi-select where: {e}"
    );
    // ... and never "none", which a list says in two ways.
    refused(
        IND,
        "  counts:\n",
        "  counts:\n    - { name: followed_remote, entity: individual, by: managed_by, where: { modes: [remote, null] }, label: field.individual.modes }\n",
        "null on a field of individual that always holds a value, or holds several",
    );
}

/// A count is worked out for every row of a page, so the field it finds its rows by leads an index of the counted
/// table (after the tenant): without one, each row of the page reads the whole table.
#[test]
fn a_count_finds_its_rows_by_an_index() {
    // Known to have none yet: small tables, or counts from before this check.
    const WITHOUT: [&str; 5] = [
        "engagement.report_count",
        "engagement.sessions_done",
        "engagement.sessions_planned",
        "option_value.contact_count",
        "cohort.learner_count",
    ];
    let m = tutoring();
    let mut found = vec![];
    for b in &m.blueprints {
        for c in &b.read_model.counts {
            let (entity, by) = match &c.through {
                Some(t) => (&t.entity, &t.by),
                None => (&c.entity, &c.by),
            };
            let Some(target) = m.blueprint(entity) else {
                continue; // a sum, a ratio or a date: no rows of its own
            };
            let led = |ix: &crate::model::IndexDecl| ix.columns.get(1) == Some(by);
            if by != "id" && !target.indexes.iter().any(led) {
                found.push(format!("{}.{}", b.entity, c.name));
            }
        }
    }
    found.retain(|c| !WITHOUT.contains(&c.as_str()));
    assert!(found.is_empty(), "counts without an index: {found:?}");
}

/// A count through a list (G24): the hop names a uuid `by` and a list of uuids on an entity with access; anything else
/// is refused at load.
#[test]
fn a_count_through_a_list_names_a_uuid_list() {
    const IND: &str = "packs/tutoring/blueprints/individual.yaml";
    const OK: &str = "through: { entity: membership, by: actor_id, list: children }";
    tutoring_with(IND, OK, OK).expect("the pack's children count loads");
    for (to, why) in [
        (
            "through: { entity: membership, by: actor_id, list: role }",
            "a text list",
        ),
        (
            "through: { entity: membership, by: actor_id, list: scope_of }",
            "an unknown list",
        ),
        (
            "through: { entity: membership, by: role, list: children }",
            "a text by",
        ),
        (
            "through: { entity: no_such_entity, by: actor_id, list: children }",
            "an unknown entity",
        ),
    ] {
        let e = tutoring_with(IND, OK, to).expect_err(why);
        assert!(
            e.to_string().contains("count children_count: through"),
            "{why}: {e}"
        );
    }
}

/// An agency may ask of the short form nothing that form refuses, or its author could neither write it nor hand it in.
#[test]
fn the_short_form_asks_only_what_it_holds() {
    let b = tutoring().blueprint("report_section").unwrap();
    let off = (b.locks.iter())
        .find(|l| l.refused.as_deref() == Some("report_section.not_on_form"))
        .unwrap();
    let short = Some("short".to_string());
    let (mut on_short, mut asked) = (0, vec![]);
    for w in &b.commands["hand_in"].requires_when {
        // A meeting is never on the short form.
        let meeting = [Some("meeting".to_string())];
        if w.when_in
            .get("occurrence_kind")
            .is_some_and(|k| *k == meeting)
        {
            continue;
        }
        if w.when_in.get("form").is_none_or(|f| f.contains(&short)) {
            on_short += 1;
            asked.extend(w.fields.iter().filter(|f| off.fields.contains(f)));
        }
    }
    assert!(asked.is_empty(), "ASKED AND REFUSED: {asked:?}");
    assert_eq!(on_short, 2);
}

/// `access.self_view` (G6): the person attribute is a `User` reference, and every field is internal and read by no
/// list sort. A filter or a search may read one: it goes through the reader's mask (owner decision V).
#[test]
fn a_self_view_names_a_person_and_unlisted_internal_fields() {
    const IND: &str = "packs/tutoring/blueprints/individual.yaml";
    const SV: &str = "self_view: { by: actor, fields: [email, phone, address_line, postal_code, city, birth_date, gender, second_contact_name, second_contact_link, second_contact_email, second_contact_phone, time_zone, email_proven_at, phone_proven_at] }";
    tutoring_with(IND, SV, SV).expect("the pack's self view loads");
    let refused = |to: &str, msg: &str, needle: &str| {
        let e = tutoring_with(IND, SV, to).expect_err(msg);
        assert!(
            e.to_string().contains(needle),
            "{e} does not mention {needle}"
        );
    };
    refused(
        "self_view: { by: site, fields: [email] }",
        "a self view by a non-person attribute loads",
        "self_view: by site is not an access attribute of type User",
    );
    refused(
        "self_view: { by: actor, fields: [] }",
        "a self view of no fields loads",
        "self_view: by actor is not an access attribute of type User (or no fields)",
    );
    // `info_meeting_on` is neither internal nor read by a list.
    refused(
        "self_view: { by: actor, fields: [email, info_meeting_on] }",
        "a self view of a field that is not internal loads",
        "self_view: info_meeting_on is not an internal field",
    );
    // A filtered field may be self-viewed (owner decision V, ADR 004): the pack's `department` filter, made internal
    // and self-viewed, loads; its terms match only where the reader reads it unmasked.
    tutoring_with_all(&[
        (IND, "internal: [email,", "internal: [department, email,"),
        (
            IND,
            "self_view: { by: actor, fields: [email,",
            "self_view: { by: actor, fields: [department, email,",
        ),
    ])
    .expect("a self-viewed list filter is refused");
    // A sorted field may not: the pack's `created_at` sort, which nothing else reads, made internal and self-viewed.
    let e = tutoring_with_all(&[
        (IND, "internal: [email,", "internal: [created_at, email,"),
        (
            IND,
            "self_view: { by: actor, fields: [email,",
            "self_view: { by: actor, fields: [created_at, email,",
        ),
    ])
    .expect_err("a self-viewed list sort loads");
    assert!(
        e.to_string()
            .contains("self_view: created_at is not an internal field, or a list sorts it"),
        "{e}"
    );
}

/// `access.guardian_view` (f-guardian-child): held to the same rules as `self_view`, a person attribute and internal
/// fields no list reads.
#[test]
fn a_guardian_view_names_a_person_and_unlisted_internal_fields() {
    const IND: &str = "packs/tutoring/blueprints/individual.yaml";
    const GV: &str = "guardian_view: { by: actor, fields: [email, phone, address_line, postal_code, city, birth_date, gender, email_proven_at, phone_proven_at] }";
    tutoring_with(IND, GV, GV).expect("the pack's guardian view loads");
    for (to, msg, needle) in [
        (
            "guardian_view: { by: site, fields: [email] }",
            "a guardian view by a non-person attribute loads",
            "guardian_view: by site is not an access attribute of type User",
        ),
        (
            "guardian_view: { by: actor, fields: [email, info_meeting_on] }",
            "a guardian view of a field that is not internal loads",
            "guardian_view: info_meeting_on is not an internal field",
        ),
    ] {
        let e = tutoring_with(IND, GV, to).expect_err(msg);
        assert!(
            e.to_string().contains(needle),
            "{e} does not mention {needle}"
        );
    }
}

/// `access.contact_view` (k-read-scopes): internal fields no list reads.
#[test]
fn a_contact_view_names_unlisted_internal_fields() {
    refused(
        "packs/tutoring/blueprints/individual.yaml",
        "contact_view: [email, phone]",
        "contact_view: [email, last_name]",
        "contact_view: last_name is not an internal field",
    );
    refused(
        "packs/tutoring/blueprints/individual.yaml",
        "  search: [first_name, last_name]\n",
        "  search: [first_name, last_name, email]\n",
        "contact_view: email is not an internal field",
    );
    // A person view's internal field may be filtered on (owner decision V); a contact view's may not.
    refused(
        "packs/tutoring/blueprints/individual.yaml",
        "  filter: [kind, site_id,",
        "  filter: [phone, kind, site_id,",
        "contact_view: phone is not an internal field, or a list filters, sorts or searches it",
    );
    // Every role the pack lets read people beyond its site has their contacts, until the agency says otherwise.
    let pack = include_str!("../../../packs/tutoring/config.yaml");
    let list = pack
        .lines()
        .find(|l| l.contains("people.read_scopes:"))
        .unwrap();
    for role in ["coordinator", "remote_coordinator", "referent"] {
        assert!(
            list.contains(&format!("\"{role}:contacts\"")),
            "NOT AS SHIPPED: {role}"
        );
    }
}

/// The tutoring pack with `from` read as `to` in the first file that declares it for its shortened surnames, and `also`.
fn with_shorten(
    from: &str,
    to: &str,
    also: &[(&str, &str, &str)],
) -> Result<Manifest, ManifestError> {
    let src = tutoring_sources();
    let file = [
        "packs/tutoring/blueprints/individual.yaml",
        "packs/tutoring/blueprints/learner.yaml",
        "packs/core/config-registry.yaml",
    ]
    .into_iter()
    .find(|f| src.files.iter().any(|(p, t)| p == f && t.contains(from)))
    .unwrap_or_else(|| panic!("{from:?} is not declared"));
    let mut edits = also.to_vec();
    edits.push((file, from, to));
    tutoring_with_all(&edits)
}

/// A shortened field (`shorten`) is held to its blueprint, its settings and its reason when the pack loads.
#[test]
fn shorten_is_checked() {
    let ok = with_shorten("kind: learner", "kind: learner", &[]).expect("loads");
    assert_eq!(ok.blueprint("individual").unwrap().shorten.len(), 1);
    for (from, to, needle) in [
        (
            "field: last_name, with",
            "field: nosuch, with",
            "unknown field nosuch",
        ),
        (
            "field: last_name, with",
            "field: notes, with",
            "notes is internal",
        ),
        (
            "field: last_name, with",
            "field: kind, with",
            "kind is not a free text field",
        ),
        (
            "with: [first_name]",
            "with: []",
            "with names the other fields",
        ),
        (
            "when: { kind: learner }",
            "when: { kind: pupil }",
            "not a required option list holding pupil",
        ),
        ("by: modes, values", "by: city, values", "city is internal"),
        (
            "by: modes, values",
            "by: subject_ids, values",
            "subject_ids is neither a single choice",
        ),
        (
            "by: modes, values",
            "by: volunteer_roles, values",
            "must allow only options of volunteer_roles",
        ),
        (
            "values: person.surname_short_modes",
            "values: calendar.closed_days",
            "is not a text_list key",
        ),
        (
            "values: person.surname_short_modes",
            "values: occurrence.cancel_reasons_x",
            "undeclared key",
        ),
        (
            "letters: person.surname_letters",
            "letters: edge.nosuch",
            "undeclared key edge.nosuch",
        ),
        (
            "letters: person.surname_letters",
            "letters: series.retro_edit_days",
            "cannot be set per org unit",
        ),
        (
            "letters: person.surname_letters",
            "letters: report.section_due_days",
            "keeps at least one letter",
        ),
        (
            ", mixed: person.surname_mixed",
            "",
            "is a multi-select: name mixed",
        ),
        (
            "mixed: person.surname_mixed",
            "mixed: series.monthly_short_month",
            "must allow full and shorten",
        ),
        (
            "refused: individual.mode_required",
            "refused: individual.archive_open_pair",
            "not a declared 422 reason",
        ),
    ] {
        let r = with_shorten(from, to, &[]);
        let e = r
            .expect_err(&format!("A BAD SHORTEN loads: {needle}"))
            .to_string();
        assert!(e.contains(needle), "{e} does not mention {needle}");
    }
    // The same declaration, over a blueprint or a key it cannot work with. `now` edits the field or command it reads.
    const IND: &str = "packs/tutoring/blueprints/individual.yaml";
    const LEARNER: &str = "packs/tutoring/blueprints/learner.yaml";
    const KIND: &str = "name: kind, type: text,";
    const ARCHIVE: &str = "    from: [active]\n    to: archived\n";
    let same = ("kind: learner", "kind: learner");
    let modes = "    allowed: [in_person, remote]\n";
    let per_target = format!("{modes}    targets: [mode]\n");
    let required = "kind is not a required option list holding learner";
    for (case, (from, to), now, needle) in [
        (
            "AN OPTIONAL WHEN",
            same,
            vec![(IND, KIND, "name: kind, type: text, nullable: true,")],
            required,
        ),
        (
            "A WHEN WITH A DEFAULT",
            same,
            vec![(IND, KIND, "name: kind, type: text, default: learner,")],
            required,
        ),
        (
            "A KEY PER TARGET",
            (modes, per_target.as_str()),
            vec![],
            "person.surname_short_modes cannot be set per org unit or by target",
        ),
        (
            "A KEY OPEN TO ANY MODE",
            (modes, ""),
            vec![],
            "person.surname_short_modes must allow only options of mode",
        ),
        (
            "A FIELD BESIDE ITSELF",
            ("with: [first_name]", "with: [last_name]"),
            vec![],
            "with names the other fields",
        ),
        (
            "A MIXED SINGLE CHOICE",
            ("by: mode,", "by: mode, mixed: person.surname_mixed,"),
            vec![],
            "mode is a single choice",
        ),
        (
            "A COMMAND TAKING THE NAME",
            same,
            vec![(
                LEARNER,
                ARCHIVE,
                "    from: [active]\n    to: archived\n    fields: [last_name]\n",
            )],
            "command archive writes last_name",
        ),
        (
            "A COMMAND SETTING THE NAME",
            same,
            vec![(
                LEARNER,
                ARCHIVE,
                "    from: [active]\n    to: archived\n    set: { last_name: \"'x'\" }\n",
            )],
            "command archive writes last_name",
        ),
    ] {
        let r = with_shorten(from, to, &now);
        let e = r.expect_err(&format!("{case} loads")).to_string();
        assert!(e.contains(needle), "{case}: {e} does not mention {needle}");
    }
}

/// A field stamped from a setting (`create.from_settings`) is one no client writes, from a text setting of the tenant.
#[test]
fn from_settings_is_checked() {
    const REF: &str = "packs/tutoring/blueprints/legacy_ref.yaml";
    for (from, to) in [
        (
            "{ source: legacy.source_name }",
            "{ nosuch: legacy.source_name }",
        ),
        (
            "{ source: legacy.source_name }",
            "{ old_id: legacy.source_name }",
        ),
        (
            "{ source: legacy.source_name }",
            "{ source: legacy.nosuch }",
        ),
        (
            "{ source: legacy.source_name }",
            "{ source: person.surname_letters }",
        ),
        (
            "{ source: legacy.source_name }",
            "{ source: series.closed_day_policy }",
        ),
        (
            "create:\n  fields: [kind,",
            "create:\n  fields: [source, kind,",
        ),
        (
            "update:\n  fields: [kind,",
            "update:\n  fields: [source, kind,",
        ),
    ] {
        let e = tutoring_with(REF, from, to).expect_err(to).to_string();
        assert!(e.contains("create.from_settings"), "{to}: {e}");
    }
    let e = tutoring_with(
        REF,
        "update:\n",
        "update:\n  from_settings: { source: legacy.source_name }\n",
    )
    .expect_err("at update");
    assert!(e.to_string().contains("at create only"), "{e}");
}

/// `access.person_status.erase` (ADR 048): an erase closes the record, and its rules are conditions with a declared code.
#[test]
fn an_erase_puts_a_person_in_a_closed_state() {
    const IND: &str = "packs/tutoring/blueprints/individual.yaml";
    const CODE: &str = "refused: individual.erase_open_session";
    let refused = |from: &str, to: &str, msg: &str, needle: &str| {
        let e = tutoring_with(IND, from, to).expect_err(msg);
        assert!(
            e.to_string().contains(needle),
            "{e} does not mention {needle}"
        );
    };
    refused(
        "      to: archived",
        "      to: active",
        "AN ERASE THAT LEAVES THE ACCESS OPEN LOADS",
        "person_status: erase: active does not take the access away",
    );
    refused(
        CODE,
        "refused: individual.nobody_says_this",
        "AN ERASE REFUSED WITHOUT A DECLARED REASON LOADS",
        "reason individual.nobody_says_this is not declared",
    );
    for (from, to, needle) in [
        (
            "starts: starts_at",
            "starts: title",
            "title is no timestamp",
        ),
        (
            "[provider_id, beneficiary_id, substitute_id]",
            "[title]",
            "title is no uuid field",
        ),
        (
            "[provider_id, beneficiary_id, substitute_id]",
            "[]",
            "by names what holds the person",
        ),
        (
            "where: { status: planned }\n        by",
            "where: { status: plannd }\n        by",
            "status of occurrence is never plannd",
        ),
        (
            "of: occurrence_id, by: party_id",
            "of: role, by: party_id",
            "role is no uuid field",
        ),
        (
            "entity: participation, of",
            "entity: nobody, of",
            "unknown entity nobody",
        ),
    ] {
        refused(
            from,
            to,
            "WHAT IS STILL TO COME NAMES NOTHING AND LOADS",
            needle,
        );
    }
    // What refuses the archive (`open`) is held to the same checks.
    refused(
        "starts: ends_at",
        "starts: title",
        "WHAT REFUSES AN ARCHIVE NAMES NOTHING AND LOADS",
        "title is no timestamp",
    );
    const FREE: &str = "packs/tutoring/blueprints/availability.yaml";
    let e = tutoring_with(FREE, "to: archived\n  stays", "to: gone\n  stays");
    let e = e
        .expect_err("AN ERASE TO A STATE NOBODY DECLARED LOADS")
        .to_string();
    assert!(e.contains("gone is no state"), "{e}");
}

/// `access.person_status` (k-access-end): the person attribute is a `User` reference, the field a text field with
/// options, and each closed value one of them.
#[test]
fn a_person_status_names_a_person_and_options_of_a_status_field() {
    const IND: &str = "packs/tutoring/blueprints/individual.yaml";
    const ROLES: &str = "    roles: { tutor: [tutor], learner: [learner], guardian: [parent], staff: [referent, remote_coordinator, coordinator, manager] }";
    let ps = |by: &str, field: &str, closed: &str, kind: &str, roles: &str| {
        format!(
            "  person_status:\n    by: {by}\n    field: {field}\n    closed: {closed}\n    kind: {kind}\n{roles}"
        )
    };
    let pack = ps("actor", "status", "[suspended, archived]", "kind", ROLES);
    tutoring_with(IND, &pack, &pack).expect("the pack's person status loads");
    let refused = |to: String, msg: &str, needle: &str| {
        let e = tutoring_with(IND, &pack, &to).expect_err(msg);
        assert!(
            e.to_string().contains(needle),
            "{e} does not mention {needle}"
        );
    };
    refused(
        ps("site", "status", "[suspended]", "kind", ROLES),
        "a person status by a non-person attribute loads",
        "person_status: by site is not an access attribute of type User",
    );
    refused(
        ps("actor", "first_name", "[suspended]", "kind", ROLES),
        "a person status on a field without options loads",
        "person_status: first_name is not a text field with options",
    );
    refused(
        ps("actor", "status", "[gone]", "kind", ROLES),
        "a closed value that is not an option loads",
        "person_status: each value it lists must be an option of status",
    );
    refused(
        ps("actor", "status", "[]", "kind", ROLES),
        "a person status closing nothing loads",
        "person_status: each value it lists must be an option of status",
    );
    refused(
        ps("actor", "status", "[suspended]", "first_name", ROLES),
        "a person status whose kind field has no options loads",
        "person_status: kind first_name is not a text field with options",
    );
    refused(
        ps(
            "actor",
            "status",
            "[suspended]",
            "kind",
            &ROLES
                .replace(
                    " staff: [referent, remote_coordinator, coordinator, manager]",
                    "",
                )
                .replace("[parent],", "[parent]"),
        ),
        "a kind that carries no role loads",
        "person_status: the kind staff carries no role",
    );
    refused(
        ps(
            "actor",
            "status",
            "[suspended]",
            "kind",
            &ROLES.replace("staff:", "crew:"),
        ),
        "roles naming no kind loads",
        "person_status: the kind staff carries no role",
    );
    refused(
        ps(
            "actor",
            "status",
            "[suspended]",
            "kind",
            &ROLES.replace("}", ", crew: [tutor] }"),
        ),
        "roles naming a value that is no kind loads",
        "person_status: roles names crew, which is no option of kind",
    );
    let with = |from: &str, to: &str| {
        ps(
            "actor",
            "status",
            "[suspended]",
            "kind",
            &ROLES.replace(from, to),
        )
    };
    refused(
        with("tutor: [tutor]", "tutor: []"),
        "a kind with an empty role list loads",
        "person_status: the kind tutor carries no role",
    );
    refused(
        with("tutor: [tutor]", "tutor: [tutor, tutr]"),
        "a role that is not the agency's loads",
        "person_status: the kind tutor names tutr, which is no role of access.role_order",
    );
    refused(
        with("[referent, remote_coordinator", "[remote_coordinator"),
        "an agency role that no kind carries loads",
        "person_status: the role referent of access.role_order goes with no kind",
    );
}

/// `access.person_rights` (k-tutor-creates-pupil): a right is a bool field the person does not set themself, given by
/// kinds and roles of the blueprint's `person_status`.
#[test]
fn a_person_right_is_a_bool_staff_set_on_a_kind_that_carries_its_roles() {
    const IND: &str = "packs/tutoring/blueprints/individual.yaml";
    let pack = "  person_rights:\n    adds_pupils: { kinds: [tutor], roles: [tutor] }";
    tutoring_with(IND, pack, pack).expect("the pack's person rights load");
    let refused = |to: &str, msg: &str, needle: &str| {
        let e = tutoring_with(IND, pack, to).expect_err(msg);
        assert!(
            e.to_string().contains(needle),
            "{e} does not mention {needle}"
        );
    };
    refused(
        "  person_rights:\n    first_name: { kinds: [tutor], roles: [tutor] }",
        "a person right on a text field loads",
        "person_rights: first_name is not a bool field",
    );
    refused(
        "  person_rights:\n    share_phone: { kinds: [tutor], roles: [tutor] }",
        "a person right the person sets themself loads",
        "person_rights: share_phone is in self_update",
    );
    refused(
        "  person_rights:\n    adds_pupils: { kinds: [pupil], roles: [tutor] }",
        "a person right of an unknown kind loads",
        "person_rights: adds_pupils names pupil, which is no kind of person_status",
    );
    refused(
        "  person_rights:\n    adds_pupils: { kinds: [tutor], roles: [manager] }",
        "a person right given to a role its kind does not carry loads",
        "person_rights: adds_pupils gives manager, which the kind tutor does not carry",
    );
    refused(
        "  person_rights:\n    adds_pupils: { kinds: [], roles: [tutor] }",
        "a person right of no kind loads",
        "person_rights: adds_pupils names no kind or no role",
    );
    let e = tutoring_with(
        IND,
        pack,
        "  person_rights:\n    adds_pupils: { kinds: [tutor], roles: [] }",
    )
    .expect_err("a person right given to no role loads");
    assert!(e.to_string().contains("names no kind or no role"), "{e}");
}

/// `access.same_person` (k-tutor-creates-pupil): text fields, each once.
#[test]
fn a_same_person_names_text_fields_once() {
    const IND: &str = "packs/tutoring/blueprints/individual.yaml";
    let pack = "  same_person: [first_name, last_name]";
    tutoring_with(IND, pack, pack).expect("the pack's same_person loads");
    for (to, needle) in [
        (
            "  same_person: [first_name, adds_pupils]",
            "same_person: adds_pupils is not a text field",
        ),
        (
            "  same_person: [first_name, first_name]",
            "same_person: first_name is named twice",
        ),
    ] {
        let e = tutoring_with(IND, pack, to).expect_err(needle);
        assert!(
            e.to_string().contains(needle),
            "{e} does not mention {needle}"
        );
    }
}

/// Who creates which kind of record (`create.by_role`): a required closed list, with a list of roles for each option.
#[test]
fn create_by_role_is_checked() {
    const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
    for (from, to, needle) in [
        (
            "by_role: { field: kind,",
            "by_role: { field: nosuch,",
            "unknown field nosuch",
        ),
        (
            "by_role: { field: kind,",
            "by_role: { field: gender,",
            "not a required option list",
        ),
        (
            "by_role: { field: kind,",
            "by_role: { field: city,",
            "not a required option list",
        ),
        (
            ", staff: people.create_staff_roles",
            "",
            "no setting for staff",
        ),
        (
            "staff: people.create_staff_roles",
            "staff: people.create_staff_roles, robot: people.create_staff_roles",
            "robot is no option",
        ),
        (
            "staff: people.create_staff_roles",
            "staff: people.nosuch",
            "no text_list key",
        ),
        (
            "staff: people.create_staff_roles",
            "staff: person.surname_letters",
            "no text_list key",
        ),
        (
            "\nupdate:\n",
            "\nupdate:\n  by_role: { field: kind, roles: {} }\n",
            "only a create has it",
        ),
    ] {
        let e = tutoring_with(PERSON, from, to)
            .expect_err(&format!("CREATE BY ROLE: no refusal: {needle}"))
            .to_string();
        assert!(e.contains(needle), "CREATE BY ROLE: {e} lacks {needle}");
    }
    // Hidden from some readers: refused by the check itself (the pack's people show their kind in a summary, which
    // is refused first).
    let m = crate::tutoring();
    let mut b = m.blueprint("individual").unwrap().clone();
    let by = b.create.as_ref().unwrap().by_role.clone().unwrap();
    assert_eq!(by.check(m, &b), Ok(()));
    b.access.as_mut().unwrap().internal.push("kind".into());
    assert_eq!(by.check(m, &b), Err("kind is internal".into()));
}

/// Who does what with which kind (`access.doers`): kinds from fixed option lists, commands people run, fields the
/// blueprint has, and lists whose entries name its kinds.
#[test]
fn doers_are_checked() {
    const MOVE: &str = "    label: command.occurrence.move\n    from: [planned]\n    to: planned\n    by: [user]\n";
    const DOERS: &str = "    create: occurrence.may_plan\n    commands: { move: occurrence.may_move, cancel: occurrence.may_cancel }\n    fields: { starts_at: occurrence.may_move, ends_at: occurrence.may_move }\n";
    const SERIES: &str = "packs/tutoring/blueprints/series.yaml";
    const OF: &str = "    of: [kind, delivery_mode]\n    create:";
    for (path, from, to, needle) in [
        (OCC, OF, "    of: []\n    create:", "names no kind"),
        (
            OCC,
            OF,
            "    of: [nosuch]\n    create:",
            "unknown field nosuch",
        ),
        (
            OCC,
            OF,
            "    of: [title]\n    create:",
            "title is no option list",
        ),
        (
            OCC,
            OF,
            "    of: [meeting_type]\n    create:",
            "meeting_type is no option",
        ),
        (
            OCC,
            "    commands: { move:",
            "    commands: { nosuch:",
            "no command nosuch",
        ),
        (
            OCC,
            "    fields: { starts_at: occ",
            "    fields: { nosuch: occ",
            "unknown field nosuch",
        ),
        (
            OCC,
            "create: occurrence.may_plan",
            "create: occurrence.nosuch",
            "no text_list key",
        ),
        (
            OCC,
            "create: occurrence.may_plan",
            "create: series.frequencies",
            "names no kind of",
        ),
        (
            OCC,
            OF,
            "    of: [delivery_mode, kind]\n    create:",
            "names no kind of",
        ),
        (OCC, DOERS, "", "names no kind or no setting"),
        (
            OCC,
            MOVE,
            &MOVE.replace("[user]", "[flow]"),
            "move is not run by users",
        ),
        (
            OCC,
            MOVE,
            &format!("{MOVE}    roles_key: report.validated_by\n"),
            "or has a roles_key",
        ),
        (
            OCC,
            "only: [manager]",
            "only: [managr]",
            "no list may name managr",
        ),
        (
            OCC,
            "fields: [overridden,",
            "fields: [nosuch,",
            "unknown field nosuch",
        ),
        (
            SERIES,
            "    of: [kind, delivery_mode]",
            "    of: [delivery_mode, kind]",
            "names no kind of",
        ),
        (
            SERIES,
            "only_with: occurrence.may_plan",
            "only_with: occurrence.nosuch",
            "occurrence.nosuch is no text_list key",
        ),
        (
            SERIES,
            "    only: [manager, remote_coordinator]\n",
            "",
            "only_with binds the roles of only",
        ),
        (
            "packs/tutoring/blueprints/participation.yaml",
            "beside: { field: occurrence_id,",
            "beside: { field: party_id,",
            "party_id refers to no record",
        ),
    ] {
        let e = tutoring_with(path, from, to)
            .expect_err(&format!("DOERS: no refusal: {needle}"))
            .to_string();
        assert!(e.contains(needle), "DOERS: {e} lacks {needle}");
    }
    // What says the kind never changes, on a type without variants too, whose loader says nothing of it.
    let (m, mut b) = (
        tutoring(),
        tutoring().blueprint("occurrence").unwrap().clone(),
    );
    let doers = b.access.as_ref().unwrap().doers.clone().unwrap();
    assert_eq!(doers.check(m, &b), Ok(()));
    let run = b.commands.get_mut("move").unwrap();
    run.set.insert("kind".into(), "'meeting'".into());
    let e = doers.check(m, &b);
    assert_eq!(
        e,
        Err("kind may change".into()),
        "DOERS: A COMMAND CHANGES THE KIND"
    );
}

/// A record rule reads only the settings it declares: tenant keys of a type a condition uses, one key per name in the
/// blueprint, and only where the rule is checked as its fields are set.
#[test]
fn rule_settings_are_checked() {
    const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
    const DIGITS: &str = "settings: { postal_digits: person.postal_code_digits }";
    for (from, to, needle) in [
        (
            DIGITS,
            "settings: { postal_digits: person.nosuch }",
            "person.nosuch is no int",
        ),
        (
            DIGITS,
            "settings: { postal_digits: access.role_order }",
            "access.role_order is no int",
        ),
        (
            DIGITS,
            "settings: { postal_digits: tenant.time_zone }",
            "tenant.time_zone is no int",
        ),
        (
            DIGITS,
            "settings: { postal_digits: legacy.source_name }",
            "different types",
        ),
        (
            DIGITS,
            "settings: { digits: person.postal_code_digits }",
            "settings has no field `postal_digits`",
        ),
        (
            "settings: { min_months: person.engagement_min_months }",
            "settings: { min_months: person.engagement_min_months, postal_digits: person.engagement_min_months }",
            "names two keys",
        ),
        (
            "on_set: [postal_code], settings",
            "settings",
            "needs on_set",
        ),
    ] {
        let e = tutoring_with(PERSON, from, to)
            .expect_err(&format!("RULE SETTINGS: no refusal: {needle}"))
            .to_string();
        assert!(e.contains(needle), "RULE SETTINGS: {e} lacks {needle}");
    }
}

/// A command's `set` reads the settings it declares, and only there: a guard's answer shows on the row before anyone
/// runs the command, so it reads none.
#[test]
fn command_settings_are_checked() {
    const CHECK: &str = "packs/tutoring/blueprints/background_check.yaml";
    const MONTHS: &str = "valid_months: background_check.valid_months";
    let guard = "require: \"record.remind_at != null";
    for (from, to, needle) in [
        (MONTHS, "valid_months: background_check.nosuch", "is no int"),
        (
            MONTHS,
            "months: background_check.valid_months",
            "has no field `valid_months`",
        ),
        (
            guard,
            "require: \"settings.remind_days > 0 && record.remind_at != null",
            "settings",
        ),
    ] {
        let e = tutoring_with(CHECK, from, to)
            .expect_err(&format!("COMMAND SETTINGS: no refusal: {needle}"))
            .to_string();
        assert!(e.contains(needle), "COMMAND SETTINGS: {e} lacks {needle}");
    }
}

/// `access.self_update` (G6 self edit): the person attribute is a `User` reference, and every field is one a plain
/// update sets, not an access attribute's field, and internal only if the same person reads it through `self_view`.
/// Its `until` is a field outside it, closing some of its fields, opened by a key that lists only those.
#[test]
fn a_self_update_names_a_person_and_their_own_plain_fields() {
    const IND: &str = "packs/tutoring/blueprints/individual.yaml";
    const SU: &str = "self_update:\n    by: actor\n    fields: [first_name, last_name, phone, time_zone, share_phone, share_email, situation_id, sector_id, employer_id, employer_other, establishment_id, establishment_other, curriculum_id, establishment_department, address_line, postal_code, city, birth_date]\n    module_fields: [rules_accepted_on, contract_signed_on]\n    until: { set: record_validated_on, fields: [situation_id, sector_id, employer_id, employer_other, establishment_id, establishment_other, curriculum_id, establishment_department, address_line, postal_code, city, birth_date], open: person.own_answers }\n  # Sharing a contact is the person's own choice: staff who edit the rest of the record do not make it for them.\n  own_only: [share_phone, share_email]";
    tutoring_with(IND, SU, SU).expect("the pack's self update loads");
    let cases = [
        (
            "self_update: { by: site, fields: [first_name] }",
            "self_update: by site is not an access attribute of type User",
        ),
        (
            "self_update: { by: actor, fields: [] }",
            "self_update: names no field",
        ),
        (
            "self_update: { by: actor, fields: [first_name, nope] }",
            "self_update: nope is not a field a plain update sets",
        ),
        // `kind` and `actor_id` are access attributes' fields: a self edit would change who sees or owns the record.
        (
            "self_update: { by: actor, fields: [kind] }",
            "self_update: kind is an access attribute's field",
        ),
        (
            "self_update: { by: actor, fields: [actor_id] }",
            "self_update: actor_id is an access attribute's field",
        ),
        // `notes` is internal and no self view shows it.
        (
            "self_update: { by: actor, fields: [notes] }",
            "self_update: notes is internal and not in self_view for the same person",
        ),
        // `until` (k-onboarding-own-answers): a field outside the grant closes some of its fields, and the agency's key
        // lists only those.
        (
            "self_update: { by: actor, fields: [city], until: { set: nope, fields: [city] } }",
            "self_update: until.set nope is not a field of the record outside the grant",
        ),
        (
            "self_update: { by: actor, fields: [city, postal_code], until: { set: postal_code, fields: [city] } }",
            "self_update: until.set postal_code is not a field of the record outside the grant",
        ),
        (
            "self_update: { by: actor, fields: [city], until: { set: record_validated_on, fields: [] } }",
            "self_update: until.fields are some of its fields",
        ),
        (
            "self_update: { by: actor, fields: [city], until: { set: record_validated_on, fields: [city, postal_code] } }",
            "self_update: until.fields are some of its fields",
        ),
        (
            "self_update: { by: actor, fields: [city, postal_code], until: { set: record_validated_on, fields: [city, postal_code], open: person.department_roles } }",
            "self_update: until key person.department_roles is not a text_list key that allows only until.fields",
        ),
        (
            "self_update: { by: actor, fields: [city], until: { set: record_validated_on, fields: [city], open: person.own_answers } }",
            "self_update: until key person.own_answers is not a text_list key that allows only until.fields",
        ),
        (
            "self_update: { by: actor, fields: [city], until: { set: record_validated_on, fields: [city], open: person.nosuch } }",
            "self_update: until key person.nosuch is not a text_list key",
        ),
        // A closing field only its person sets would be nobody's once closed.
        (
            "self_update: { by: actor, fields: [share_phone, share_email, city], until: { set: record_validated_on, fields: [share_phone] } }\n  own_only: [share_phone, share_email]",
            "self_update: until field share_phone is own_only",
        ),
        // A field that stays open must not clear one that closes (ADR 033 form rules): it could never be saved then.
        (
            "self_update: { by: actor, fields: [situation_id, curriculum_id, employer_id, employer_other, establishment_department, establishment_id, establishment_other, sector_id], until: { set: record_validated_on, fields: [curriculum_id, employer_id, employer_other, establishment_department, establishment_id, establishment_other, sector_id] } }",
            "a self edit of situation_id would clear curriculum_id, which self_update.until lists",
        ),
    ];
    for (to, needle) in cases {
        match tutoring_with(IND, SU, to) {
            Ok(_) => panic!("self update case {to} loads"),
            Err(e) => assert!(
                e.to_string().contains(needle),
                "self update case {to}: {e} does not mention {needle}"
            ),
        }
    }
}

/// Who reads a record about a person (`access.readers`): the person never changes, every mode has a known name, and the
/// settings hold nothing else.
#[test]
fn readers_are_checked() {
    const NEED: &str = "packs/tutoring/blueprints/special_need.yaml";
    const REGISTRY: &str = "packs/core/config-registry.yaml";
    for (file, from, to, needle) in [
        (NEED, "of: person_id", "of: nosuch", "unknown field nosuch"),
        (
            NEED,
            "of: person_id",
            "of: support_note",
            "not a required reference",
        ),
        (
            NEED,
            "update:\n  fields: [declared",
            "update:\n  fields: [person_id, declared",
            "an update may change person_id",
        ),
        (
            NEED,
            "  readers:\n",
            "  summary: [declared]\n  readers:\n",
            "a record with a summary has none",
        ),
        (NEED, "by: modes", "by: kind", "is not a multiple choice"),
        (
            NEED,
            "unset: remote",
            "unset: nosuch",
            "nosuch is no option",
        ),
        (
            NEED,
            "roles: health.readers",
            "roles: health.nosuch",
            "no text_list key",
        ),
        (
            NEED,
            "lists: health.list_badge",
            "lists: person.surname_letters",
            "no text_list key",
        ),
        (
            REGISTRY,
            "\"remote:manager\"",
            "\"far:manager\", \"remote:manager\"",
            "far:manager is no modes:role",
        ),
    ] {
        let e = tutoring_with(file, from, to)
            .expect_err(&format!("READERS: no refusal: {needle}"))
            .to_string();
        assert!(e.contains(needle), "READERS: {e} lacks {needle}");
    }
}

/// The fields a history keeps (`history`): real ones, each once, that hold a value, and a list of roles.
#[test]
fn a_history_names_real_fields_and_a_list_of_roles() {
    const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
    const HEAD: &str =
        "  roles_key: people.history_roles\n  sign_ins: actor_id\n  fields: [site_id, ";
    for (to, needle) in [
        (
            "  roles_key: people.history_roles\n  sign_ins: actor_id\n  fields: [nickname, site_id, ",
            "unknown field nickname",
        ),
        (
            "  roles_key: people.history_roles\n  sign_ins: actor_id\n  fields: [site_id, site_id, ",
            "site_id twice",
        ),
        (
            "  roles_key: people.history_roles\n  sign_ins: actor_id\n  fields: [id, site_id, ",
            "id has no value to keep",
        ),
        (
            "  roles_key: people.history_roles\n  sign_ins: actor_id\n  fields: [training_certificate, site_id, ",
            "training_certificate has no value to keep",
        ),
        (
            "  roles_key: people.history_roles\n  sign_ins: actor_id\n  fields: [actor_id, site_id, ",
            "actor_id is an id that names no table",
        ),
        (
            "  roles_key: training.remind_days\n  sign_ins: actor_id\n  fields: [site_id, ",
            "not a text_list key",
        ),
        (
            "  roles_key: people.history_rolez\n  sign_ins: actor_id\n  fields: [site_id, ",
            "not a text_list key",
        ),
        (
            "  roles_key: people.history_roles\n  sign_ins: last_name\n  fields: [site_id, ",
            "sign_ins last_name: not an id",
        ),
        (
            "  roles_key: people.history_roles\n  sign_ins: exit_reason_id\n  fields: [site_id, ",
            "sign_ins exit_reason_id: not an id",
        ),
    ] {
        let e = tutoring_with(PERSON, HEAD, to)
            .expect_err(&format!("HISTORY: no refusal: {needle}"))
            .to_string();
        assert!(e.contains(needle), "HISTORY: {e} lacks {needle}");
    }
    // Who reads the record decides who reads its history: a list of readers of its own would not be asked, and a
    // blueprint nobody reads has no reader at all.
    let m = tutoring();
    let person = m.blueprint("individual").unwrap();
    let history = person.history.clone().unwrap();
    assert_eq!(history.check(m, person), Ok(()));
    let need = m.blueprint("special_need").unwrap();
    let readers = need.access.as_ref().unwrap().readers.clone();
    assert!(readers.is_some());
    let mut own = person.clone();
    own.access.as_mut().unwrap().readers = readers;
    assert_eq!(
        history.check(m, &own),
        Err("a blueprint with readers of its own keeps no history".into()),
        "HISTORY: readers of its own"
    );
    let mut nobody = person.clone();
    nobody.access = None;
    assert_eq!(
        history.check(m, &nobody),
        Err("a blueprint nobody reads has no history to show".into()),
        "HISTORY: read by nobody"
    );
}

/// One contact, one person (`unique_contacts`): real fields, a setting that names them all and nothing else, a family
/// that can be read, a declared refusal.
#[test]
fn unique_contacts_are_checked() {
    const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
    const REGISTRY: &str = "packs/core/config-registry.yaml";
    for (file, from, to, needle) in [
        (
            PERSON,
            "fields: { email: email, phone: phone }",
            "fields: { email: email, kind: phone }",
            "kind is not a free text field",
        ),
        (
            PERSON,
            "fields: { email: email, phone: phone }",
            "fields: {}",
            "at least one contact",
        ),
        (
            PERSON,
            "setting: person.unique_contacts",
            "setting: person.surname_letters",
            "no text_list key",
        ),
        (
            PERSON,
            "proven: { email: email_proven_at, phone: phone_proven_at }",
            "proven: { email: email_proven_at }",
            "gives each of fields its timestamp",
        ),
        (
            PERSON,
            "proven: { email: email_proven_at, phone: phone_proven_at }",
            "proven: { email: email_proven_at, phone: share_phone }",
            "proven share_phone: a nullable timestamp",
        ),
        (
            PERSON,
            "update:\n  fields: [site_id, ",
            "update:\n  fields: [email_proven_at, site_id, ",
            "no create, update or command sets",
        ),
        (
            REGISTRY,
            "allowed: [email, phone]",
            "allowed: [email, phone, fax]",
            "does not allow exactly the fields",
        ),
        (
            PERSON,
            "free: { field: status, ",
            "free: { field: city, ",
            "free: city is no text field with options",
        ),
        (
            PERSON,
            "setting: person.contacts_free_when",
            "setting: person.unique_contacts",
            "free: person.unique_contacts is no text_list key of values of status",
        ),
        (
            PERSON,
            "by: actor_id, list: children, where: { role: parent } }\n  refused",
            "by: role, list: children, where: { role: parent } }\n  refused",
            "shared_by",
        ),
        (
            PERSON,
            "refused: individual.contact_taken",
            "refused: individual.name_too_short",
            "is not declared with 409",
        ),
    ] {
        let e = tutoring_with(file, from, to)
            .expect_err(&format!("UNIQUE CONTACTS: no refusal: {needle}"))
            .to_string();
        assert!(e.contains(needle), "UNIQUE CONTACTS: {e} lacks {needle}");
    }
}

/// A sign-up opened at once (`open`, f-self-signup): the record's real create fields, each filled once and of its
/// type, fixed values among its options, and types that are options of the request's `by` field, each with a role.
#[test]
fn a_signup_open_is_checked() {
    const SIGNUP: &str = "packs/tutoring/blueprints/signup.yaml";
    const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
    let fields = "fields: { first_name: first_name, last_name: last_name, email: email, site_id: org_unit_id, modes: track }";
    for (file, from, to, needle) in [
        (
            SIGNUP,
            "  entity: individual\n  actor",
            "  entity: nobody\n  actor",
            "entity: no blueprint nobody",
        ),
        (
            SIGNUP,
            "  run_as: signup_open",
            "  run_as: nobody",
            "run_as: nobody is not a declared principal",
        ),
        (
            SIGNUP,
            "  actor: actor_id",
            "  actor: first_name",
            "actor: first_name is no uuid field",
        ),
        (
            SIGNUP,
            "  by: account_type",
            "  by: name",
            "by: name is not a text field with options",
        ),
        (
            SIGNUP,
            "    parent: { role: parent, set: { kind: guardian } }",
            "    staff: { role: parent, set: { kind: guardian } }",
            "types staff: not an option of account_type",
        ),
        (
            SIGNUP,
            "    parent: { role: parent, set",
            "    parent: { role: \" \", set",
            "types parent: a role",
        ),
        (
            SIGNUP,
            "set: { kind: guardian }",
            "set: { kind: robot }",
            "set kind: robot is not one of its text values",
        ),
        (
            SIGNUP,
            "set: { kind: guardian }",
            "set: { status: active }",
            "types parent: status is set twice",
        ),
        (
            SIGNUP,
            "set: { status: pre_registered }",
            "set: { status: pre_registered, first_name: x }",
            "first_name is set twice",
        ),
        (
            SIGNUP,
            fields,
            "fields: { actor_id: org_unit_id }",
            "actor_id is set twice",
        ),
        (
            SIGNUP,
            fields,
            "fields: { nickname: name }",
            "nickname is not a create field of individual",
        ),
        (
            SIGNUP,
            fields,
            "fields: { first_name: nobody }",
            "fields first_name: nobody is no field of the request",
        ),
        (
            SIGNUP,
            fields,
            "fields: { birth_date: name }",
            "fields birth_date: name is not of its type",
        ),
        // rev8: a type list that opens nothing, a fixed text on a field that is no text, a text into a json field
        // that is no list
        (
            SIGNUP,
            "  types:\n    parent: { role: parent, set: { kind: guardian } }\n    tutor: { role: tutor, set: { kind: tutor } }\n",
            "  types: {}\n",
            "types names at least one type",
        ),
        (
            SIGNUP,
            "set: { status: pre_registered }",
            "set: { status: pre_registered, birth_date: x }",
            "set birth_date: x is not one of its text values",
        ),
        (
            PERSON,
            "label: field.individual.modes, rules: { multiple: true, options: [in_person, remote] }",
            "label: field.individual.modes, rules: { options: [in_person, remote] }",
            "fields modes: track is not of its type",
        ),
        (
            PERSON,
            "create:\n  fields: [site_id, first_name,",
            "create:\n  fields: [site_id,",
            "first_name is not a create field of individual",
        ),
    ] {
        let e = tutoring_with(file, from, to)
            .expect_err(&format!("SIGNUP OPEN: no refusal: {needle}"))
            .to_string();
        assert!(e.contains(needle), "SIGNUP OPEN: {e} lacks {needle}");
    }
}

/// An import's settings (`import`): lists of fields a create takes, compared ones text or date, and a declared 409.
#[test]
fn an_import_is_checked() {
    const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
    const REGISTRY: &str = "packs/core/config-registry.yaml";
    let compared = "allowed: [last_name, first_name, birth_date, email, phone, postal_code, city]";
    for (file, from, to, needle) in [
        (
            PERSON,
            "columns: person.import_columns",
            "columns: person.surname_letters",
            "no text_list key",
        ),
        (
            REGISTRY,
            compared,
            "allowed: [last_name, first_name, birth_date, actor]",
            "which no create takes",
        ),
        (
            REGISTRY,
            compared,
            "allowed: [last_name, first_name, birth_date, certificate_on]",
            "which no create takes",
        ),
        (
            REGISTRY,
            compared,
            "allowed: [last_name, first_name, birth_date, modes]",
            "no text or date field",
        ),
        (
            PERSON,
            "refused: individual.import_duplicate",
            "refused: individual.name_too_short",
            "is not declared with 409",
        ),
    ] {
        let e = tutoring_with(file, from, to)
            .expect_err(&format!("IMPORT: no refusal: {needle}"))
            .to_string();
        assert!(e.contains(needle), "IMPORT: {e} lacks {needle}");
    }
}

/// `access.guardian_update` (f-guardian-child): `self_update`'s checks with `guardian_view` for `self_view`, and a
/// guardian writes only what they read, their child's `guardian_view` fields or its summary.
#[test]
fn a_guardian_update_names_a_person_and_fields_the_guardian_reads() {
    const IND: &str = "packs/tutoring/blueprints/individual.yaml";
    const GU: &str = "guardian_update: { by: actor, fields: [first_name, last_name, email, phone, address_line, postal_code, city, birth_date, gender] }";
    tutoring_with(IND, GU, GU).expect("the pack's guardian update loads");
    let cases = [
        (
            "guardian_update: { by: site, fields: [first_name] }",
            "guardian_update: by site is not an access attribute of type User",
        ),
        (
            "guardian_update: { by: actor, fields: [] }",
            "guardian_update: names no field",
        ),
        // The site, the status and the account are who sees or owns the record (access attributes).
        (
            "guardian_update: { by: actor, fields: [site_id] }",
            "guardian_update: site_id is an access attribute's field",
        ),
        (
            "guardian_update: { by: actor, fields: [actor_id] }",
            "guardian_update: actor_id is an access attribute's field",
        ),
        (
            "guardian_update: { by: actor, fields: [status] }",
            "guardian_update: status is an access attribute's field",
        ),
        (
            "guardian_update: { by: actor, fields: [first_name, nope] }",
            "guardian_update: nope is not a field a plain update sets",
        ),
        // Not internal, but a guardian reads it in neither the summary nor their view: they would write blind.
        (
            "guardian_update: { by: actor, fields: [locale] }",
            "guardian_update: locale is neither in guardian_view nor in summary",
        ),
        // Staff-only: internal and no guardian view shows it.
        (
            "guardian_update: { by: actor, fields: [notes] }",
            "guardian_update: notes is neither in guardian_view nor in summary",
        ),
        // A module-only command writes as the person themself (ADR 032), never as their guardian.
        (
            "guardian_update: { by: actor, fields: [first_name], module_fields: [birth_date] }",
            "guardian_update: module_fields is for self_update only",
        ),
        // `until` closes the person's own answers once staff validate them; the kernel reads it for self_update only.
        (
            "guardian_update: { by: actor, fields: [first_name], until: { set: notes, fields: [first_name] } }",
            "guardian_update: until is for self_update only",
        ),
    ];
    for (to, needle) in cases {
        match tutoring_with(IND, GU, to) {
            Ok(_) => panic!("guardian update case {to} loads"),
            Err(e) => assert!(
                e.to_string().contains(needle),
                "guardian update case {to}: {e} does not mention {needle}"
            ),
        }
    }
}

/// G73: a lookup shows the display of a record it finds by `by`, under the reader's view of that record. It may not
/// find it by an internal field (which row matches would tell what it holds), nor show a timestamp (rendered in SQL,
/// its text form would differ); `on` is a uuid field of the record and never internal (a uuid field added and made
/// internal for that case). All checked at load. An internal field is never in a display at all (`access internal`),
/// so a lookup never shows one.
#[test]
fn a_lookup_matches_and_shows_no_internal_field() {
    const INDIVIDUAL: &str = "packs/tutoring/blueprints/individual.yaml";
    const MEMBERSHIP: &str = "packs/tutoring/blueprints/membership.yaml";
    // Each case names itself, so a mutation fails on its own case's message.
    let refused_as =
        |what: &str, path: &str, from: &str, to: &str, needle: &str| match tutoring_with(
            path, from, to,
        ) {
            Ok(_) => panic!("{what}: loaded"),
            Err(e) => assert!(e.to_string().contains(needle), "{what}: {e}"),
        };
    // By an internal uuid of the target (a report section's author), on a target given a display for the case.
    match tutoring_with_all(&[
        (
            MEMBERSHIP,
            "name: person_label, entity: individual, by: actor_id,",
            "name: person_label, entity: report_section, by: author_id,",
        ),
        (
            "packs/tutoring/blueprints/report_section.yaml",
            "label: entity.report_section\n",
            "label: entity.report_section\ndisplay: \"{status}\"\n",
        ),
    ]) {
        Ok(_) => panic!("a lookup by an internal field: loaded"),
        Err(e) => assert!(
            e.to_string().contains(
                "lookup person_label: report_section.author_id is not a uuid field (or it is internal)"
            ),
            "a lookup by an internal field: {e}"
        ),
    }
    refused_as(
        "a lookup showing a timestamp",
        INDIVIDUAL,
        "display: \"{first_name} {last_name}\"",
        "display: \"{first_name} {created_at}\"",
        "lookup person_label: individual's display field created_at is not a plain field",
    );
    refused_as(
        "a lookup on a field that is no uuid",
        MEMBERSHIP,
        "name: person_label, entity: individual, by: actor_id, on: actor_id,",
        "name: person_label, entity: individual, by: actor_id, on: role,",
        "lookup person_label: on role is not a uuid field of membership",
    );
    // `on` an internal uuid of the record (a field added for the case): each row's label would tell what it holds.
    match tutoring_with_all(&[(
        MEMBERSHIP,
        "  - { name: org_unit_id, type: uuid, label: field.membership.org_unit, ref: org_unit }\n",
        "  - { name: org_unit_id, type: uuid, label: field.membership.org_unit, ref: org_unit }\n  - { name: buddy_id, type: uuid, nullable: true, label: field.membership.actor }\n",
    ), (
        MEMBERSHIP,
        "name: person_label, entity: individual, by: actor_id, on: actor_id,",
        "name: person_label, entity: individual, by: actor_id, on: buddy_id,",
    ), (
        MEMBERSHIP,
        "    actor: { field: actor_id, ref: User }\n",
        "    actor: { field: actor_id, ref: User }\n  internal: [buddy_id]\n",
    )]) {
        Ok(_) => panic!("a lookup on an internal field: loaded"),
        Err(e) => assert!(
            e.to_string().contains("lookup person_label: on buddy_id is not a uuid field of membership (or it is internal)"),
            "a lookup on an internal field: {e}"
        ),
    }
    // G130: `field` shows a field of the target in place of its display: a plain one, never json. An internal one
    // (G-PCW-8) is masked per row by the reader's `view_internal` of the target, and so shown only.
    const PARTICIPATION: &str = "packs/tutoring/blueprints/participation.yaml";
    refused_as(
        "a lookup showing a json field",
        PARTICIPATION,
        "field: starts_at,",
        "field: data,",
        "lookup occurrence_starts_at: field occurrence.data is not a plain field (or it is internal)",
    );
    refused_as(
        "a lookup showing an unknown field",
        PARTICIPATION,
        "field: starts_at,",
        "field: no_such_field,",
        "lookup occurrence_starts_at: field occurrence.no_such_field is not a plain field",
    );
    // An internal field is read under the reader's own view only, never as the kernel.
    refused_as(
        "a lookup showing an internal field read as the kernel",
        MEMBERSHIP,
        "field: email, label:",
        "field: email, read: kernel, label:",
        "lookup person_email: field individual.email is not a plain field (or it is internal)",
    );
    // The pack's membership searches and sorts on person_label: as an internal field it would tell what it holds.
    refused_as(
        "a lookup of an internal field searched",
        MEMBERSHIP,
        "name: person_label, entity: individual, by: actor_id,",
        "name: person_label, entity: individual, by: actor_id, field: email,",
        "list.search: person_label shows an internal field, which is shown only",
    );
    // The list's own line as the pack has it now (other branches extend it), replaced whole.
    let src = tutoring_sources();
    let text = (src.files.iter())
        .find(|(p, _)| *p == MEMBERSHIP)
        .map(|(_, t)| t.to_string())
        .expect("the membership blueprint");
    let line = |key: &str| {
        let at = format!("  {key}: [");
        (text.lines())
            .find(|l| l.starts_with(&at))
            .unwrap_or_else(|| panic!("membership has no list.{key}"))
            .trim_start()
            .to_string()
    };
    for (what, list) in [
        ("sort", "sort: [role, person_email]"),
        ("filter", "filter: [actor_id, person_email]"),
    ] {
        // The pack's own person_email (G-PCW-8), shown only.
        match tutoring_with(MEMBERSHIP, &line(what), list) {
            Ok(_) => panic!("a lookup of an internal field in list.{what}: loaded"),
            Err(e) => assert!(
                e.to_string().contains(&format!(
                    "list.{what}: person_email shows an internal field"
                )),
                "a lookup of an internal field in list.{what}: {e}"
            ),
        }
    }
    // G-PCB-15: a lookup read as the kernel shows the target's display to whoever reads the row: the display only,
    // and only a display the target shows to its least reader (every field in its `access.summary`).
    refused_as(
        "a kernel-read lookup showing a field",
        PARTICIPATION,
        "on: party_id, read: kernel,",
        "on: party_id, read: kernel, field: first_name,",
        "lookup party_label: read: kernel shows the target's display only, never a field",
    );
    refused_as(
        "a kernel-read lookup on a target with no summary",
        PARTICIPATION,
        "entity: occurrence, by: id, on: occurrence_id, label:",
        "entity: occurrence, by: id, on: occurrence_id, read: kernel, label:",
        "lookup occurrence_label: read: kernel needs every field of occurrence's display in its access.summary",
    );
    // `shared_by`: a field its person alone shares, with people the record names, in states the record has.
    const PAIR: &str = "packs/tutoring/blueprints/engagement.yaml";
    const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
    const SHARED: &str = "field: phone, shared_by: share_phone, states: [active], shown_to: [{ field: beneficiary_id, role: learner }, { guardians_of: beneficiary_id, role: parent }], where: { kind: [tutor, staff] },";
    for (what, with, needle) in [
        (
            "a shared field shown to nobody named",
            "field: phone, shared_by: share_phone, states: [active],",
            "shared_by shares a field with the people of shown_to: give both",
        ),
        (
            "a private field shown without its person's word",
            "field: phone, shown_to: [{ field: beneficiary_id, role: learner }],",
            "field individual.phone is not a plain field (or it is internal)",
        ),
        (
            "a field shared by a choice others make",
            "field: phone, shared_by: display_name, states: [active], shown_to: [{ field: beneficiary_id, role: learner }],",
            "shared_by individual.display_name is not a bool field its own person alone sets",
        ),
        (
            "a shared field in no state",
            "field: phone, shared_by: share_phone, shown_to: [{ field: beneficiary_id, role: learner }],",
            "states: one state of engagement or more",
        ),
        (
            "a shared field in a state the record lacks",
            "field: phone, shared_by: share_phone, states: [gone], shown_to: [{ field: beneficiary_id, role: learner }],",
            "states: one state of engagement or more",
        ),
        (
            "states without a share",
            "field: first_name, states: [active],",
            "states goes with shared_by",
        ),
        (
            "rows chosen without a share",
            "field: first_name, where: { kind: [tutor] },",
            "where goes with shared_by",
        ),
        (
            "rows chosen by a field without options",
            "field: phone, shared_by: share_phone, states: [active], shown_to: [{ field: beneficiary_id, role: learner }], where: { last_name: [Doe] },",
            "where last_name: one option or more of a visible field of individual",
        ),
    ] {
        refused_as(what, PAIR, SHARED, with, needle);
    }
    refused_as(
        "a choice staff may make at create",
        PERSON,
        "create:\n  fields: [",
        "create:\n  fields: [share_phone, ",
        "access.own_only share_phone: a self_update field no create and no command sets",
    );
    refused_as(
        "a choice its person may not make",
        PERSON,
        "fields: [first_name, last_name, phone, time_zone, share_phone, share_email,",
        "fields: [first_name, last_name, phone, share_email,",
        "access.own_only share_phone: a self_update field no create and no command sets",
    );
    // `shown_to`: the display only, to people the record itself names by a uuid that no reader has masked.
    const OCCURRENCE: &str = "packs/tutoring/blueprints/occurrence.yaml";
    const SHOWN: &str = "on: beneficiary_id, shown_to: [{ field: provider_id, role: tutor, until: { field: ends_at, key: names.provider_past_days } }, { field: substitute_id, role: tutor, setting: { key: names.substitute_sees, value: beneficiary }, from: { field: starts_at, key: names.substitute_window_hours } }],";
    for (what, with, needle) in [
        (
            "a shown lookup naming a field",
            "on: beneficiary_id, shown_to: [{ field: provider_id, role: tutor }], field: first_name,",
            "shown_to shows the target's display only, never a field",
        ),
        (
            "a lookup shown to a text",
            "on: beneficiary_id, shown_to: [{ guardians_of: title, role: parent }],",
            "shown_to title is not a person of occurrence (or it is internal)",
        ),
        (
            "a lookup shown to a place",
            "on: beneficiary_id, shown_to: [{ field: site_id, role: tutor }],",
            "shown_to site_id is not a person of occurrence (or it is internal)",
        ),
        (
            "a lookup shown to a role nobody holds",
            "on: beneficiary_id, shown_to: [{ field: provider_id, role: teacher }],",
            "shown_to provider_id: no role teacher for it",
        ),
        (
            "a lookup shown to the guardians a role without children has",
            "on: beneficiary_id, shown_to: [{ guardians_of: beneficiary_id, role: tutor }],",
            "shown_to beneficiary_id: no role tutor for it",
        ),
        (
            "a lookup shown to a role alone",
            "on: beneficiary_id, shown_to: [{ role: tutor }],",
            "shown_to gives either field or guardians_of",
        ),
        (
            "a value its setting never lists",
            "on: beneficiary_id, shown_to: [{ field: provider_id, role: tutor, setting: { key: names.substitute_sees, value: guardian } }],",
            "shown_to provider_id: names.substitute_sees is no list setting that may hold guardian",
        ),
        (
            "a list that is no list setting",
            "on: beneficiary_id, shown_to: [{ field: provider_id, role: tutor, setting: { key: names.provider_past_days, value: beneficiary } }],",
            "shown_to provider_id: names.provider_past_days is no list setting that may hold beneficiary",
        ),
        (
            "an edge that is no time",
            "on: beneficiary_id, shown_to: [{ field: provider_id, role: tutor, until: { field: title, key: names.provider_past_days } }],",
            "shown_to provider_id: title is not a visible time of occurrence",
        ),
        (
            "an edge with no number",
            "on: beneficiary_id, shown_to: [{ field: provider_id, role: tutor, from: { field: starts_at, key: names.substitute_sees } }],",
            "shown_to provider_id: names.substitute_sees is no int setting",
        ),
        (
            "a lookup shown to everyone and to one",
            "on: beneficiary_id, read: kernel, shown_to: [{ field: provider_id, role: tutor }],",
            "read: kernel already shows it to every reader: no shown_to",
        ),
    ] {
        let needle = format!("lookup beneficiary_label: {needle}");
        refused_as(what, OCCURRENCE, SHOWN, with, &needle);
    }
    refused_as(
        "a programme's name shown to a person",
        OCCURRENCE,
        "by: id, on: programme_id,",
        "by: id, on: programme_id, shown_to: [{ field: provider_id, role: tutor }],",
        "lookup programme_label: shown_to is for a person's name only",
    );
    // A section's author is masked from its reader: a name shown by it would tell them who wrote it.
    refused_as(
        "a lookup shown to a masked person",
        "packs/tutoring/blueprints/report_section.yaml",
        "\n  lookups:\n",
        "\n  lookups:\n    - { name: about_label, entity: individual, by: actor_id, on: beneficiary_id, \
         shown_to: [{ field: author_id, role: tutor }], label: field.report.author }\n",
        "shown_to author_id is not a person of report_section (or it is internal)",
    );
    // `over` adds the other ends of a series: a day, a zone and a state it has, and only to a limit.
    const OVER: &str = "until: { field: horizon_end, key: names.provider_past_days }, over: { last_day: until_on, zone: time_zone, state: ended }";
    for with in [
        "over: { last_day: until_on, zone: time_zone, state: ended }",
        "until: { field: horizon_end, key: names.provider_past_days }, over: { last_day: starts_at, zone: time_zone, state: ended }",
        "until: { field: horizon_end, key: names.provider_past_days }, over: { last_day: until_on, zone: duration_minutes, state: ended }",
        "until: { field: horizon_end, key: names.provider_past_days }, over: { last_day: until_on, zone: time_zone, state: closed }",
    ] {
        refused_as(
            "another end that does not fit",
            "packs/tutoring/blueprints/series.yaml",
            OVER,
            with,
            "shown_to provider_id: over needs until, a visible date, a visible zone and a state of series",
        );
    }
    for hidden in ["until_on", "time_zone"] {
        refused_as(
            "another end by a masked field",
            "packs/tutoring/blueprints/series.yaml",
            "  entity_type: Series\n",
            &format!("  entity_type: Series\n  internal: [{hidden}]\n"),
            "shown_to provider_id: over needs until, a visible date, a visible zone and a state of series",
        );
    }
    // Nor an edge at a masked time: the name coming or going would tell its reader when it was.
    refused_as(
        "a lookup shown until a masked time",
        "packs/tutoring/blueprints/report_section.yaml",
        "\n  lookups:\n",
        "\n  lookups:\n    - { name: about_label, entity: individual, by: actor_id, on: beneficiary_id, \
         shown_to: [{ field: beneficiary_id, role: learner, until: { field: returned_at, key: names.provider_past_days } }], \
         label: field.report.author }\n",
        "shown_to beneficiary_id: returned_at is not a visible time of report_section",
    );
}

/// ADR 004: the label of an internal reference and the list labels of an internal ref list are internal too, checked at
/// load (they would show what it holds).
#[test]
fn the_names_of_an_internal_reference_are_internal() {
    const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
    let cases = [
        (
            " feeling_label, feeling_code,",
            " feeling_code,",
            "label feeling_label: feeling_id is internal, so the label must be in access.internal too",
        ),
        (
            " activity_labels, comment,",
            " comment,",
            // The pupil's own view names them too, and is checked first; `list_labels_name_a_visible_ref_list` has the
            // list's own refusal.
            "self_view: activity_labels is not an internal field",
        ),
        // Any other read-model column is no field to mask, and nor is the label of a reference everyone reads.
        (
            " activity_labels, comment,",
            " activity_labels, score_count, comment,",
            "access internal: score_count is not a field that can be masked",
        ),
        (
            " activity_labels, comment,",
            " activity_labels, occurrence_title, comment,",
            "access internal: occurrence_title is not a field that can be masked",
        ),
    ];
    for (from, to, needle) in cases {
        match tutoring_with(SECTION, from, to) {
            Ok(_) => panic!("internal names case {to} loads"),
            Err(e) => assert!(
                e.to_string().contains(needle),
                "internal names case {to}: {e}"
            ),
        }
    }
}

/// ADR 004: a view that shows the name of an internal reference to more readers shows the reference too, for a reader
/// told what it holds has read it.
#[test]
fn a_person_view_shows_a_name_only_with_its_reference() {
    const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
    // The pack's own `self_view` of a report, which the one of a case stands in for.
    let own = (tutoring_sources().files.iter())
        .find(|(p, _)| *p == SECTION)
        .and_then(|(_, t)| t.lines().find(|l| l.starts_with("  self_view:")))
        .expect("a report has a view of its pupil")
        .to_string();
    let with = |view: &str, fields: &str| {
        let case = format!("  {view}: {{ by: beneficiary, fields: [{fields}] }}");
        let to = match view {
            "self_view" => case,
            _ => format!("{own}\n{case}"),
        };
        tutoring_with(SECTION, &own, &to)
    };
    for view in ["self_view", "guardian_view"] {
        for (name, of) in [
            ("feeling_label", "feeling_id"),
            ("feeling_code", "feeling_id"),
            ("activity_labels", "activity_ids"),
        ] {
            let e = with(view, name).expect_err("a NAME WITHOUT ITS REFERENCE loads");
            let needle = format!("{view}: {name} names {of}, which is internal and not in it");
            assert!(e.to_string().contains(&needle), "{e}");
        }
        with(view, "activity_ids, activity_labels").expect("a reference and its names load");
        with(view, "feeling_id, feeling_label").expect("a reference and its name load");
    }
    let contacts = |fields: &str| {
        let to = format!("  contact_view: [{fields}]\n  internal: [author_id,");
        tutoring_with(SECTION, "  internal: [author_id,", &to)
    };
    let e = contacts("activity_labels").expect_err("a NAME WITHOUT ITS REFERENCE loads");
    let needle =
        "contact_view: activity_labels names activity_ids, which is internal and not in it";
    assert!(e.to_string().contains(needle), "{e}");
    contacts("activity_ids, activity_labels").expect("a reference and its names load");
}

/// G-PCA-6: list labels name the items of a ref list (G79) of the record, on a target shown as a lookup's is (a display
/// of plain fields); they are a JSON list, so never sorted on. All checked at load.
#[test]
fn list_labels_name_a_visible_ref_list() {
    const IND: &str = "packs/tutoring/blueprints/individual.yaml";
    let cases = [
        (
            IND,
            "of: subject_ids,",
            "of: modes,",
            "list_labels subject_labels: modes is not a ref list",
        ),
        (
            IND,
            "of: subject_ids,",
            "of: site_id,",
            "list_labels subject_labels: site_id is not a ref list",
        ),
        (
            IND,
            "internal: [email,",
            "internal: [subject_ids, email,",
            "list_labels subject_labels: subject_ids is internal, so the labels must be in access.internal too",
        ),
        (
            IND,
            "sort: [last_name,",
            "sort: [subject_labels, last_name,",
            "list.sort: subject_labels is not a usable field",
        ),
    ];
    for (path, from, to, needle) in cases {
        match tutoring_with(path, from, to) {
            Ok(_) => panic!("list labels case {to} loads"),
            Err(e) => assert!(e.to_string().contains(needle), "list labels case {to}: {e}"),
        }
    }
    // A target whose display shows a timestamp (a field added for the case): rendered in SQL, its text would differ.
    const ITEM: &str = "packs/tutoring/blueprints/ref_item.yaml";
    const MEDIA: &str = "packs/tutoring/blueprints/media_item.yaml";
    // The lookups also on ref_item (a person's level, a media item's subject and level) are taken out: their own check
    // would refuse first.
    match tutoring_with_all(&[
        (
            MEDIA,
            "    - { name: subject_label, entity: ref_item, by: id, on: subject_id, label: field.media_item.subject_label }\n    - { name: level_label, entity: ref_item, by: id, on: level_id, label: field.media_item.level_label }\n",
            "    []\n",
        ),
        (
            IND,
            "    - { name: level_label, entity: ref_item, by: id, on: level_id, label: field.individual.level_label }\n",
            "",
        ),
        (
            IND,
            "site_label, level_label, programme_label",
            "site_label, programme_label",
        ),
        (ITEM, "display: \"{label}\"", "display: \"{label} {since}\""),
        (
            ITEM,
            "  - { name: main,",
            "  - { name: since, type: timestamp, nullable: true, label: field.ref_item.label }\n  - { name: main,",
        ),
    ]) {
        Ok(_) => panic!("list labels showing a timestamp: loaded"),
        Err(e) => assert!(
            e.to_string()
                .contains("_labels: ref_item's display field since is not a plain field"),
            "list labels showing a timestamp: {e}"
        ),
    }
    let m = tutoring();
    let b = m.blueprint("individual").unwrap();
    assert_eq!(
        crate::validate::column_type(b, "level_labels"),
        Some(FieldType::Json)
    );
}

/// A partial unique index names literal values of a bool or an options field and a declared 409; a `later` lock
/// covers named date, timestamp or int fields only.
#[test]
fn partial_indexes_and_later_locks_are_checked() {
    const PERIOD: &str = "packs/tutoring/blueprints/period.yaml";
    let index = "unique: true, where: { is_current: \"true\", kind: school_year }, refused: period.current_taken }";
    let lock = "{ fields: [ends_on], when: \"related.series.size() > 0\", refused: period.in_use, later: true }";
    for (from, to, needle) in [
        (
            index,
            "unique: true, where: { is_current: \"yes\", kind: school_year }, refused: period.current_taken }",
            "where is_current",
        ),
        (
            index,
            "unique: true, where: { is_current: \"true\", kind: summer }, refused: period.current_taken }",
            "where kind",
        ),
        (
            index,
            "unique: true, where: { is_current: \"true\", name: x }, refused: period.current_taken }",
            "where name",
        ),
        (
            index,
            "unique: true, where: { is_current: \"true\" } }",
            "names its refused reason",
        ),
        (
            index,
            "where: { is_current: \"true\" }, refused: period.current_taken }",
            "names its refused reason",
        ),
        (
            index,
            "unique: true, where: { is_current: \"true\" }, refused: period.current_kind }",
            "not 409",
        ),
        (
            index,
            "unique: true, refused: period.current_taken }",
            "refused needs where",
        ),
        (
            lock,
            "{ fields: [ends_on, name], when: \"related.series.size() > 0\", later: true }",
            "later needs date",
        ),
        (
            lock,
            "{ when: \"related.series.size() > 0\", later: true }",
            "later names its fields",
        ),
    ] {
        refused(PERIOD, from, to, needle);
    }
}

/// kd2 #11 SHOULD: a partial unique index holds one row per key only where its `where` holds, so a single (not
/// `many`) relation cannot lean on it: periods_one_current is unique on (tenant_id, org_unit_id) for current school
/// years only, and a site has many periods.
#[test]
fn a_partial_unique_index_makes_no_relation_single() {
    const SERIES: &str = "packs/tutoring/blueprints/series.yaml";
    let from = "relations:\n";
    let many = "relations:\n  site_periods: { entity: period, on: site_id, to: org_unit_id, many: true }\n";
    tutoring_with(SERIES, from, many).expect("a many relation onto the periods of a unit loads");
    let one = many.replace(", many: true", "");
    let e = tutoring_with(SERIES, from, &one)
        .expect_err("a single relation onto a partial unique index must be refused");
    assert!(
        e.to_string()
            .contains("relation site_periods: period.org_unit_id is not unique"),
        "a single relation onto a partial unique index must be refused: {e}"
    );
}

/// `ref_covers` (kd2 #19 SHOULD) loads only on a `ref` whose both sides name a unit of the org tree: a uuid access
/// attribute with a closure, on the target (`target`) and on this blueprint (`unit`).
#[test]
fn ref_covers_needs_a_ref_and_two_org_units() {
    const SERIES: &str = "packs/tutoring/blueprints/series.yaml";
    let from = "ref: period, ref_covers: { target: org_unit_id, unit: site_id } }";
    tutoring_with(SERIES, from, from).expect("the pack's ref_covers loads");
    for (to, needle, why) in [
        (
            "ref_covers: { target: org_unit_id, unit: site_id } }",
            "period_id: ref_covers needs a ref",
            "a ref_covers without a ref must be refused",
        ),
        (
            "ref: period, ref_covers: { target: name, unit: site_id } }",
            "period_id: ref_covers target name must name a unit of the org tree on period",
            "a target that is not an org unit must be refused",
        ),
        (
            "ref: period, ref_covers: { target: org_unit_id, unit: title } }",
            "period_id: ref_covers unit title must name a unit of the org tree on series",
            "a unit that is not an org unit must be refused",
        ),
        (
            "ref: period, ref_covers: { target: org_unit_id, unit: provider_id } }",
            "period_id: ref_covers unit provider_id must name a unit of the org tree on series",
            "a unit attribute without a closure must be refused",
        ),
    ] {
        let e = tutoring_with(SERIES, from, to).expect_err(why);
        assert!(e.to_string().contains(needle), "{why}: {e}");
    }
    // Its runtime check reads one uuid: on a list of references (G79) it would not hold for each id (rev1 #102).
    let list = "  - { name: period_ids, type: json, nullable: true, label: field.series.period, ref: period, \
                ref_covers: { target: org_unit_id, unit: site_id }, rules: { multiple: true } }\n";
    let title = "  - { name: title,";
    let e = match tutoring_with(SERIES, title, &format!("{list}{title}")) {
        Ok(_) => panic!("ref_covers on a list of references loaded"),
        Err(e) => e.to_string(),
    };
    assert!(
        e.contains("period_ids: ref_covers is not for a list of references"),
        "ref_covers on a list of references must be refused: {e}"
    );
}

// `tree:` (back office D10): the nodes of a known closure, one blueprint per closure, a parent that is a uuid ref to
// the same entity (and so an access map) and that no plain update or command sets; a closure's node table without
// `tree` keeps its create closed. Each refusal names itself in the panic (one mutation per check: sites.yaml).
#[test]
fn a_tree_parent_is_a_fixed_ref_to_its_own_entity() {
    const OU: &str = "packs/tutoring/blueprints/org_unit.yaml";
    let refuses =
        |what: &str, edits: &[(&str, &str, &str)], needle: &str| match tutoring_with_all(edits) {
            Ok(_) => panic!("tree refusal missing: {what}"),
            Err(e) => assert!(e.to_string().contains(needle), "tree refusal {what}: {e}"),
        };
    let tree = "tree: { closure: org_closure, parent: parent_id }";
    refuses(
        "unknown closure",
        &[(
            OU,
            tree,
            "tree: { closure: site_closure, parent: parent_id }",
        )],
        "tree: unknown closure site_closure",
    );
    refuses(
        "parent not a uuid ref",
        &[(OU, tree, "tree: { closure: org_closure, parent: name }")],
        "tree: name must be a uuid field with `ref: org_unit`",
    );
    refuses(
        "parent without ref",
        &[(
            OU,
            "label: field.org_unit.parent, ref: org_unit }",
            "label: field.org_unit.parent }",
        )],
        "tree: parent_id must be a uuid field with `ref: org_unit`",
    );
    refuses(
        "parent updatable",
        &[(
            OU,
            "update:\n  fields: [name]",
            "update:\n  fields: [name, parent_id]",
        )],
        "tree: `update.fields` must be declared and leave parent_id out",
    );
    refuses(
        "update not closed",
        &[(
            OU,
            "update:\n  fields: [name]",
            "update:\n  module_only: true",
        )],
        "tree: `update.fields` must be declared and leave parent_id out",
    );
    refuses(
        "command sets the parent",
        &[(
            OU,
            tree,
            "tree: { closure: org_closure, parent: parent_id }\ncommands:\n  graft: { label: field.org_unit.parent, from: [], to: x, by: [user], set: { parent_id: \"record.id\" } }",
        )],
        "tree: command graft sets parent_id",
    );
    refuses(
        "a second node blueprint",
        &[(
            "packs/tutoring/blueprints/ref_item.yaml",
            "generic_api: true\n",
            "generic_api: true\ntree: { closure: org_closure, parent: parent_id }\n",
        )],
        "already holds the nodes of org_closure",
    );
    // A tree with no access map: its parent's `ref` to its own entity needs one.
    refuses(
        "no access map",
        &[(
            OU,
            "access:\n  entity_type: OrgUnitRecord\n  attrs:\n    tenant: { field: tenant_id, ref: Tenant }\n    unit: { field: id, ref: OrgUnit, closure: org_closure }\n    # The unit a new unit is created under (create policies read it: the parent is fixed once created).\n    parent: { field: parent_id, ref: OrgUnit, closure: org_closure }\n  # What a label read as the kernel shows (G-PCB-17): the unit's name, which is its display.\n  # A tutor and a pupil read their own school so too. Staff who also tutor filter the schools they read in full.\n  summary: [name]\n  summary_beside: true\n",
            "",
        )],
        "ref org_unit must be a uuid field (or a json list with multiple) to a known entity with access",
    );
    // The closure's node table without `tree`: an open create is refused, a closed one loads.
    refuses(
        "untracked nodes",
        &[(
            OU,
            "tree: { closure: org_closure, parent: parent_id }\n",
            "",
        )],
        "its records are the nodes of org_closure: declare `tree` or keep `create: { fields: [] }`",
    );
    tutoring_with_all(&[
        (
            OU,
            "tree: { closure: org_closure, parent: parent_id }\n",
            "",
        ),
        (
            OU,
            "create:\n  fields: [parent_id, kind, name]",
            "create:\n  fields: []",
        ),
    ])
    .expect("untracked nodes with a closed create load");
}
/// Rules blocks may live in `access/policies.d/<name>.cedar`: the pack's policy text is `policies.cedar` and then
/// each of them in file-name order (whatever order the files are listed in), each on a line of its own.
#[test]
fn policy_blocks_follow_policies_cedar_in_file_name_order() {
    let mut files = tutoring_sources().files;
    // The rows of the grant table come after every block (`tutoring_policies_are_its_policy_files_joined`).
    files.retain(|(p, _)| !p.starts_with("packs/tutoring/access/grants.d/"));
    let base = files
        .iter()
        .find(|(p, _)| *p == "packs/tutoring/access/policies.cedar")
        .unwrap()
        .1;
    let b = "// ---- begin b\npermit (principal in Role::\"manager\", action == Action::\"view\", resource is Inbox);\n// ---- end b";
    let a = "// ---- begin a\npermit (principal in Role::\"manager\", action == Action::\"view\", resource is Settings);\n// ---- end a\n";
    // The pack's own blocks under policies.d take their place in the same order.
    let mut blocks: std::collections::BTreeMap<&str, &str> = files
        .iter()
        .filter(|(p, _)| p.starts_with("packs/tutoring/access/policies.d/"))
        .map(|(p, t)| (*p, *t))
        .collect();
    files.push(("packs/tutoring/access/policies.d/b_second.cedar", b));
    files.push(("packs/tutoring/access/policies.d/a_first.cedar", a));
    blocks.insert("packs/tutoring/access/policies.d/b_second.cedar", b);
    blocks.insert("packs/tutoring/access/policies.d/a_first.cedar", a);
    let m = Manifest::from_sources(&Sources { files }).unwrap();
    let mut want = base.to_string();
    for text in blocks.values() {
        if !want.ends_with('\n') {
            want.push('\n');
        }
        want.push_str(text);
    }
    assert_eq!(m.policies, want);
    assert!(
        m.policies.contains(&format!("{a}{b}")),
        "a_first before b_second"
    );
    // Only `.cedar` files there: anything else is an unknown file, as anywhere in a pack.
    let mut files = tutoring_sources().files;
    files.push(("packs/tutoring/access/policies.d/notes.yaml", "a: b\n"));
    let e = Manifest::from_sources(&Sources { files }).unwrap_err();
    assert!(e.to_string().contains("unknown file"), "{e}");
}

/// Both pack walkers (`build.rs` for the built-in packs, `packs.rs` for external ones) read every file under
/// `access/policies.d/`, whatever its extension, so a misnamed rules block is refused as an unknown file instead of
/// being skipped (a skipped `forbid` would widen access). Elsewhere only `.yaml` and `.cedar` files are read.
#[test]
fn every_file_under_policies_d_reaches_the_loader() {
    use crate::pack_files::is_pack_file;
    for (dir, name) in [
        ("packs/tutoring/access/policies.d", "inbox.ceder"),
        ("packs/tutoring/access/policies.d", "x.cedar.off"),
        ("packs/tutoring/access/policies.d", "notes.txt"),
        ("packs/tutoring/access/policies.d/old", "x.bak"),
        ("access/policies.d", "inbox.ceder"),
        ("packs/tutoring/access/policies.d", "inbox.cedar"),
        ("packs/tutoring/access/policies.d", "block.lock"),
        ("packs/tutoring/access/policies.d", "block.cedar.lock"),
        ("packs/tutoring/access", "policies.cedar"),
        ("packs/tutoring/blueprints", "site.yaml"),
    ] {
        assert!(is_pack_file(dir, name), "{dir}/{name} must be read");
    }
    // A folder named like a locked one under access/ keeps its locks a pack file (rev6 #740).
    for dir in [
        "packs/tutoring/access/policies.d/automations.d",
        "packs/tutoring/access/grants.d/messaging.d",
    ] {
        assert!(
            is_pack_file(dir, "block.lock"),
            "A LOCK UNDER access/ IS SKIPPED: {dir}/block.lock"
        );
    }
    for (dir, name) in [
        ("packs/tutoring/blueprints", "README.md"),
        ("packs/tutoring/access", "notes.txt"),
        ("packs/tutoring/access/policies.d", ".DS_Store"),
    ] {
        assert!(!is_pack_file(dir, name), "{dir}/{name} is not a pack file");
    }
    // And the loader refuses what the walker passes on.
    let mut files = tutoring_sources().files;
    files.push((
        "packs/tutoring/access/policies.d/inbox.ceder",
        "forbid (principal, action, resource);\n",
    ));
    let e = Manifest::from_sources(&Sources { files }).unwrap_err();
    assert!(e.to_string().contains("unknown file"), "{e}");
    // A `.lock` file there too: only automations.d and messaging.d have locks (rev8 #721).
    let mut files = tutoring_sources().files;
    files.push((
        "packs/tutoring/access/policies.d/block.lock",
        "forbid (principal, action, resource);\n",
    ));
    let e = Manifest::from_sources(&Sources { files }).err();
    assert!(
        e.is_some_and(|e| e.to_string().contains("unknown file")),
        "A LOCK FILE IN policies.d IS SKIPPED WITH ITS FORBID"
    );
}

/// The embedded pack's policy text is exactly its policy files joined in that order: moving a rules block from
/// `policies.cedar` into `policies.d/` (or adding one there) changes nothing else.
#[test]
fn tutoring_policies_are_its_policy_files_joined() {
    let files = tutoring_sources().files;
    let base = files
        .iter()
        .find(|(p, _)| *p == "packs/tutoring/access/policies.cedar")
        .unwrap()
        .1;
    let blocks: BTreeMap<String, String> = files
        .iter()
        .filter_map(|(p, t)| {
            p.strip_prefix("packs/tutoring/access/policies.d/")
                .map(|f| (f.to_string(), t.to_string()))
        })
        .collect();
    let joined = join_policies(base.to_string(), &blocks);
    let table = (tutoring().policies.strip_prefix(joined.as_str()))
        .expect("the joined files come first, byte for byte");
    for block in table.split("\n@id(\"").skip(1) {
        assert!(block.starts_with("grant-"), "NOT A TABLE ROW: {block}");
    }
    assert!(table.is_empty() || table.starts_with("\n@id(\"grant-"));
}
/// G106: `value_labels` names known values of an open text field; never beside a closed list, never on another type
/// (a uuid field), and each value an identifier listed once (checked at load), each case named.
#[test]
fn value_labels_name_values_of_an_open_text_field() {
    const MEMBERSHIP: &str = "packs/tutoring/blueprints/membership.yaml";
    const ROLE: &str = "rules: { value_labels: [learner, parent, tutor, referent, remote_coordinator, coordinator, manager] }";
    tutoring_with(MEMBERSHIP, ROLE, ROLE).expect("the pack's role names load");
    let refused_as = |what: &str, to: &str, needle: &str| match tutoring_with(MEMBERSHIP, ROLE, to)
    {
        Ok(_) => panic!("{what}: loaded"),
        Err(e) => assert!(e.to_string().contains(needle), "{what}: {e}"),
    };
    refused_as(
        "value labels beside a closed list",
        "rules: { options: [learner, parent, tutor, referent, remote_coordinator, coordinator, manager], value_labels: [learner] }",
        "role: value_labels is for a text field without options",
    );
    // On a uuid field (with its label present, so only the type refusal can stop it).
    match tutoring_with_all(&[
        (
            MEMBERSHIP,
            "  - { name: org_unit_id, type: uuid, label: field.membership.org_unit, ref: org_unit }\n",
            "  - { name: org_unit_id, type: uuid, label: field.membership.org_unit, rules: { value_labels: [x] } }\n",
        ),
        (
            "packs/tutoring/i18n/en.yaml",
            "field.membership.role: \"Role\"\n",
            "field.membership.role: \"Role\"\noption.membership.org_unit_id.x: \"X\"\n",
        ),
    ]) {
        Ok(_) => panic!("value labels on a uuid field: loaded"),
        Err(e) => assert!(
            e.to_string()
                .contains("org_unit_id: value_labels is for a text field without options"),
            "value labels on a uuid field: {e}"
        ),
    }
    refused_as(
        "a value labelled twice",
        "rules: { value_labels: [learner, learner] }",
        "role: value label learner is not an identifier, or listed twice",
    );
}

/// G68: the report pages read French. Every English label of a report, its sections and its score rows (fields,
/// options, states, commands and their inputs), and the pair's report count, has a French text.
#[test]
fn report_labels_read_french() {
    let m = tutoring();
    let fr = &m.translations["fr"];
    let report = |k: &str| {
        k == "field.engagement.report_count"
            || ["field", "option", "state", "command", "input"]
                .iter()
                .any(|kind| {
                    ["report", "report_section", "report_score"]
                        .iter()
                        .any(|e| k.starts_with(&format!("{kind}.{e}.")))
                })
    };
    let missing: Vec<&String> = m
        .labels
        .keys()
        .filter(|k| report(k) && !fr.contains_key(*k))
        .collect();
    assert!(
        missing.is_empty(),
        "REPORT FRENCH: report labels without a French text: {missing:?}"
    );
}

/// `access.attrs.<name>.through`: another entity's rows, naming this record and a person, on `id` only.
#[test]
fn a_through_attribute_is_checked() {
    const OCC: &str = "packs/tutoring/blueprints/occurrence.yaml";
    const T: &str = "{ field: id, through: { entity: participation, on: occurrence_id, to: party_id, ignore_states: [removed] } }";
    tutoring_with(OCC, T, T).expect("the pack's participants load");
    let needs = "access attr participants: through needs";
    let shape = "through is with no ref, kind or closure";
    for (to, msg, needle) in [
        (
            "{ field: id, through: { entity: nothing, on: occurrence_id, to: party_id } }",
            "an unknown entity loads",
            needs,
        ),
        (
            "{ field: id, through: { entity: participation, on: site_id, to: party_id } }",
            "a field that does not name the record loads",
            needs,
        ),
        (
            "{ field: id, through: { entity: participation, on: occurrence_id, to: role } }",
            "a field that is no person loads",
            needs,
        ),
        (
            "{ field: site_id, through: { entity: participation, on: occurrence_id, to: party_id } }",
            "a field that names no such record loads",
            needs,
        ),
        (
            "{ field: id, ref: User, through: { entity: participation, on: occurrence_id, to: party_id } }",
            "a reference type beside it loads",
            shape,
        ),
        (
            "{ field: id, through: { entity: participation, on: occurrence_id, to: party_id, ignore_states: [gone] } }",
            "an unknown state loads",
            "through ignores unknown state gone",
        ),
    ] {
        let e = tutoring_with(OCC, T, to).expect_err(msg);
        assert!(
            e.to_string().contains(needle),
            "{msg}: {e} does not mention {needle}"
        );
    }
}

/// `access.pairs` (G3): two distinct `User` attributes, a role, and live states of the blueprint's lifecycle.
#[test]
fn a_pairs_declaration_is_checked() {
    const ENG: &str = "packs/tutoring/blueprints/engagement.yaml";
    const P: &str = "pairs: { role: tutor, by: provider, to: beneficiary, states: [active] }";
    tutoring_with(ENG, P, P).expect("the pack's pairs load");
    let refused = |to: &str, msg: &str, needle: &str| {
        let e = tutoring_with(ENG, P, to).expect_err(msg);
        assert!(
            e.to_string().contains(needle),
            "{e} does not mention {needle}"
        );
    };
    let users = "must be two access attributes of type User";
    refused(
        "pairs: { role: tutor, by: site, to: beneficiary, states: [active] }",
        "pairs with a provider that is not a person load",
        users,
    );
    refused(
        "pairs: { role: tutor, by: provider, to: provider, states: [active] }",
        "pairs of one person with themself load",
        users,
    );
    let states = "pairs: needs a role and live states of the blueprint's lifecycle";
    refused(
        "pairs: { role: tutor, by: provider, to: beneficiary, states: [finished] }",
        "pairs in an unknown state load",
        states,
    );
    refused(
        "pairs: { role: tutor, by: provider, to: beneficiary, states: [] }",
        "pairs in no state load",
        states,
    );
}

// G66: a command input's choices follow the record. The pack wiring lands with the occurrence blueprint (lane KD3);
// these patches are that wiring: the key, its label, the pack's remote list and the cancel reason's `choices`.
const REASONS_AT: &str = "  - key: tenant.time_zone\n";
const REASONS_KEY: &str = "  - key: occurrence.cancel_reasons\n    owner: kernel\n    type: text_list\n    default: [provider_unavailable, beneficiary_unavailable, site_closed, other]\n    allowed: [provider_unavailable, beneficiary_unavailable, site_closed, other]\n    scopes: [platform, pack, tenant]\n    targets: [mode]\n    consumers: [kernel]\n    label: config.occurrence.cancel_reasons\n";
const CORE_EN: &str = "packs/core/i18n/en.yaml";
const LABEL_AT: &str = "config.occurrence.organiser_required_for: \"Session kinds and meeting types that need an organiser\"\n";
const PACK_CONFIG: &str = "packs/tutoring/config.yaml";
const CONFIG_AT: &str = "  test_api.roles: [test_admin]\n";
const REMOTE_LIST: &str = "targeted:\n  - { key: occurrence.cancel_reasons, applies_when: { mode: remote }, value: [provider_unavailable, beneficiary_unavailable, other] }\n";
const CANCEL_REASON: &str = "        options: [provider_unavailable, beneficiary_unavailable, site_closed, other]\n        label: input.occurrence.cancel.reason\n";
const CHOICES: &str = "{ setting: occurrence.cancel_reasons, dimension: mode, by: delivery_mode }";

/// The G66 wiring with `key` as the registry entry, `choices` on the cancel reason and `extra` edits after it.
fn choices_with(
    key: &str,
    choices: &str,
    extra: &[(&str, &str, &str)],
) -> Result<Manifest, ManifestError> {
    let reg = format!("{key}{REASONS_AT}");
    let label = format!(
        "{LABEL_AT}config.occurrence.cancel_reasons: \"Cancel reasons offered for a session\"\n"
    );
    let config = format!("{CONFIG_AT}{REMOTE_LIST}");
    let reason = format!("{CANCEL_REASON}        choices: {choices}\n");
    let mut edits: Vec<(&str, &str, &str)> = vec![
        (REGISTRY, REASONS_AT, &reg),
        (CORE_EN, LABEL_AT, &label),
        (PACK_CONFIG, CONFIG_AT, &config),
        (OCC, CANCEL_REASON, &reason),
    ];
    edits.extend_from_slice(extra);
    tutoring_with_all(&edits)
}

fn choices_refused(key: &str, choices: &str, extra: &[(&str, &str, &str)], needle: &str) {
    let e = choices_with(key, choices, extra)
        .expect_err(needle)
        .to_string();
    assert!(e.contains(needle), "{e} does not mention {needle}");
}

/// k-pair-lifecycle: each entry of a list with a `format` has that shape: one that names no record would hide nothing.
#[test]
fn a_list_key_holds_only_entries_of_its_format() {
    let k = crate::tutoring().key("access.hidden_types").unwrap();
    let id = "0b0f3c5e-6d2f-4a51-9c1e-0a4b6f6f2d10";
    assert!(k.accepts(&serde_json::json!([])));
    assert!(k.accepts(&serde_json::json!([format!("coordinator:{id}")])));
    for bad in [
        String::new(),
        id.into(),
        "coordinator:Mentoring".into(),
        format!("coordinator:{id}0"),
        format!("coordnator:{id}"),
        format!("remote_coordinator:{id}"),
        format!("manager:{id}"),
    ] {
        assert!(
            !k.accepts(&serde_json::json!([bad])),
            "AN ENTRY THAT HIDES NOTHING IS TAKEN: {bad}"
        );
    }
}

#[test]
fn input_choices_load_with_a_key_targeted_by_the_records_field() {
    let m = choices_with(REASONS_KEY, CHOICES, &[]).expect("choices load");
    let ch = m.blueprint("occurrence").unwrap().commands["cancel"].inputs[0]
        .choices
        .clone()
        .expect("choices");
    assert_eq!(
        (ch.setting.as_str(), ch.by.as_str()),
        ("occurrence.cancel_reasons", "delivery_mode")
    );
    assert_eq!(ch.dim(), Some(Dimension::Mode));
    // A tenant value is held to `allowed`, each value of the list.
    let k = m.key("occurrence.cancel_reasons").unwrap();
    assert!(k.accepts(&serde_json::json!(["other", "site_closed"])));
    assert!(!k.accepts(&serde_json::json!(["other", "weather"])));
}

#[test]
fn input_choices_are_checked() {
    let bad = |choices: &str, needle: &str| choices_refused(REASONS_KEY, choices, &[], needle);
    bad(
        "{ setting: occurrence.cancel_reasons, dimension: mode, by: nosuch }",
        "choices: unknown field nosuch",
    );
    bad(
        "{ setting: occurrence.cancel_reasons, dimension: mode, by: title }",
        "choices: title is not a text field with options",
    );
    bad(
        "{ setting: occurrence.cancel_reasons, dimension: audience, by: delivery_mode }",
        "choices: audience is not a single-valued dimension",
    );
    bad(
        "{ setting: occurrence.cancel_reasons, dimension: moods, by: delivery_mode }",
        "choices: moods is not a single-valued dimension",
    );
    bad(
        "{ setting: occurrence.cancel_reasons, dimension: kind, by: delivery_mode }",
        "choices: delivery_mode value in_person is not a value of kind",
    );
    bad(
        "{ setting: no.such.key, dimension: mode, by: delivery_mode }",
        "choices: undeclared key no.such.key",
    );
    bad(
        "{ setting: tenant.time_zone, dimension: mode, by: delivery_mode }",
        "choices: tenant.time_zone is not a text_list key",
    );
    bad(
        "{ setting: admin.roles, dimension: mode, by: delivery_mode }",
        "choices: admin.roles is not targeted by mode",
    );
    bad(
        "{ setting: occurrence.cancel_reasons, dimension: mode }",
        "missing field `by`",
    );
    // An input without options (the detail) cannot have choices.
    let detail = "        required_when: \"inputs.reason == 'other'\"\n        label: input.occurrence.cancel.detail\n";
    let wired = format!("{detail}        choices: {CHOICES}\n");
    choices_refused(
        REASONS_KEY,
        CHOICES,
        &[(OCC, detail, &wired)],
        "choices need a text input with options",
    );
}

#[test]
fn input_choices_keys_allow_only_the_inputs_options_and_no_org_unit() {
    let weather = REASONS_KEY.replace(
        "    allowed: [provider_unavailable, beneficiary_unavailable, site_closed, other]",
        "    allowed: [provider_unavailable, beneficiary_unavailable, site_closed, other, weather]",
    );
    choices_refused(
        &weather,
        CHOICES,
        &[],
        "occurrence.cancel_reasons must allow only options of the input",
    );
    let per_unit = REASONS_KEY.replace("tenant]", "tenant, org_unit]");
    choices_refused(
        &per_unit,
        CHOICES,
        &[],
        "occurrence.cancel_reasons cannot be set per org unit",
    );
    // Untargeted (and without the pack's targeted list, which the registry would refuse first).
    let untargeted = REASONS_KEY.replace("    targets: [mode]\n", "");
    choices_refused(
        &untargeted,
        CHOICES,
        &[(PACK_CONFIG, REMOTE_LIST, "")],
        "occurrence.cancel_reasons is not targeted by mode",
    );
}

#[test]
fn input_choices_never_read_an_internal_field() {
    // Checked directly: the pack refuses an internal delivery mode for other reasons first (cascades, variants).
    let m = choices_with(REASONS_KEY, CHOICES, &[]).expect("choices load");
    let mut b = m.blueprint("occurrence").unwrap().clone();
    let input = b.commands["cancel"].inputs[0].clone();
    let ch = input.choices.clone().unwrap();
    assert_eq!(ch.check(&m, &b, &input), Ok(()));
    b.access
        .as_mut()
        .unwrap()
        .internal
        .push("delivery_mode".into());
    assert_eq!(
        ch.check(&m, &b, &input),
        Err("choices: delivery_mode is internal".to_string())
    );
}

/// `create.copy` (G30): `relation.field` of a single `read: kernel` relation, into a field of the parent field's
/// type that is not kernel-owned; never on an update.
#[test]
fn a_create_copy_is_checked() {
    const FB: &str = "packs/tutoring/blueprints/session_feedback.yaml";
    const C: &str = "copy: { site_id: occurrence.site_id, provider_id: occurrence.provider_id, beneficiary_id: occurrence.beneficiary_id }";
    tutoring_with(FB, C, C).expect("the pack's copies load");
    let refused = |to: &str, msg: &str, needle: &str| {
        let e = tutoring_with(FB, C, to).expect_err(msg);
        assert!(
            e.to_string().contains(needle),
            "{e} does not mention {needle}"
        );
    };
    refused(
        "copy: { site_id: site_id }",
        "a copy without a relation loads",
        "create.copy site_id: names relation.field",
    );
    refused(
        "copy: { site_id: session.site_id }",
        "a copy through an unknown relation loads",
        "create.copy site_id: its relation is not a single read: kernel link",
    );
    refused(
        "copy: { site_id: occurrence.starts_at }",
        "a copy of another type loads",
        "create.copy site_id: is not a field of the linked record's type",
    );
    refused(
        "copy: { created_at: occurrence.starts_at }",
        "a copy into a kernel-owned field loads",
        "create.copy created_at: is not a field of the linked record's type",
    );
    // An internal (masked) field of the parent is never copied: the child's readers would see it unmasked. A
    // score's section has internal fields (`cross_curricular`) next to visible ones (`message_to_parent`).
    const SC: &str = "packs/tutoring/blueprints/report_score.yaml";
    const F: &str = "  fields: [section_id, report_id, occurrence_id, participation_id, site_id, author_id, beneficiary_id]\n";
    let copy = |from: &str| format!("{F}  copy: {{ comment: section.{from} }}\n");
    tutoring_with(SC, F, &copy("message_to_parent"))
        .expect("a copy of a visible text field of the section loads");
    let e = tutoring_with(SC, F, &copy("cross_curricular"))
        .expect_err("a copy of an internal field of the section loads");
    assert!(
        e.to_string()
            .contains("create.copy comment: is not a field of the linked record's type"),
        "a copy of an internal field is refused: {e}"
    );
}

const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";

// G61 + G8 (KD3): a label copying one field of its target names a visible field of it, json only as a multi-select of
// a closed set (k-programme-window-site), with that field's own type; a display label stays text.
#[test]
fn a_label_copying_a_field_is_checked() {
    let copy =
        "{ name: occurrence_starts_at, of: occurrence_id, field: starts_at, type: timestamp,";
    let cases = [
        (
            SECTION,
            copy,
            "{ name: occurrence_starts_at, of: occurrence_id, field: nope, type: timestamp,",
            "label occurrence_starts_at: nope is not a visible field of occurrence",
        ),
        (
            SECTION,
            copy,
            "{ name: occurrence_starts_at, of: occurrence_id, field: data, type: json,",
            "label occurrence_starts_at: data is not a visible field of occurrence",
        ),
        // An internal field of the target: the label is masked by the target's view, not its `view_internal`.
        (
            "packs/tutoring/blueprints/report_score.yaml",
            "    - { name: section_status,",
            "    - { name: note_copy, of: participation_id, field: attendance_note, type: text, label: field.report_score.comment }\n    - { name: section_status,",
            "label note_copy: attendance_note is not a visible field of participation",
        ),
        (
            SECTION,
            copy,
            "{ name: occurrence_starts_at, of: occurrence_id, field: starts_at, type: text,",
            "label occurrence_starts_at: type must be starts_at's own type",
        ),
        (
            SECTION,
            copy,
            "{ name: occurrence_starts_at, of: occurrence_id, field: starts_at,",
            "label occurrence_starts_at: type must be starts_at's own type",
        ),
        (
            SECTION,
            "{ name: occurrence_title, of: occurrence_id,",
            "{ name: occurrence_title, of: occurrence_id, type: timestamp,",
            "label occurrence_title: a display label is text",
        ),
        // G-PCB-17: a label read as the kernel shows the target's display only, and only a display within the
        // target's `access.summary` (its least reader's).
        (
            SECTION,
            copy,
            "{ name: occurrence_starts_at, of: occurrence_id, read: kernel, field: starts_at, type: timestamp,",
            "label occurrence_starts_at: read: kernel shows the target's display only, never a field",
        ),
        (
            SECTION,
            "{ name: occurrence_title, of: occurrence_id,",
            "{ name: occurrence_title, of: occurrence_id, read: kernel,",
            "label occurrence_title: read: kernel needs every field of occurrence's display in its access.summary",
        ),
    ];
    for (path, from, to, needle) in cases {
        refused(path, from, to, needle);
    }
    // The copy's column has the copied field's type (filter operators and metadata read it).
    let m = tutoring();
    let b = m.blueprint("report_section").expect("report_section");
    assert_eq!(
        crate::column_type(b, "occurrence_starts_at"),
        Some(crate::model::FieldType::Timestamp),
        "a copied start is a timestamp column"
    );
}

/// A policy reads a stored copy of another record's text (G-PCW-13), never a display nor a copy of another type.
#[test]
fn an_access_attribute_reads_a_copied_text_only() {
    for field in ["occurrence_title", "occurrence_starts_at", "score_count"] {
        refused(
            SECTION,
            "    session_report: { field: session_report, kind: string }\n",
            &format!("    session_report: {{ field: {field}, kind: string }}\n"),
            &format!("access attr session_report: unknown field {field}"),
        );
    }
    // Read as a text: never as a person or a place.
    refused(
        SECTION,
        "    session_report: { field: session_report, kind: string }\n",
        "    session_report: { field: session_report, ref: User }\n",
        "access attr session_report: unknown field session_report",
    );
}

/// Wherever a session's report opens, it is out of sight in each state that says nobody can tell it took place: every
/// variant's own derived status, and the fallback's.
#[test]
fn every_status_that_opens_a_report_may_withhold_it() {
    let b = tutoring().blueprint("occurrence").cloned().unwrap();
    let variants = b.variants.iter().flat_map(|v| &v.list);
    let derived = variants.filter_map(|v| v.derived.as_ref());
    let mut seen = 0;
    for d in derived.chain(&b.derived) {
        let of = |effect: &str| d.on_enter.iter().find(|e| e.effect == effect);
        if of("report.draft").is_none() {
            continue;
        }
        seen += 1;
        let nobody = ["provider_absent", "missed"];
        let ends: Vec<&str> = nobody
            .into_iter()
            .filter(|s| d.rules.iter().any(|r| r.state == *s))
            .collect();
        let states = of("report.withhold").map(|e| e.states.clone());
        assert_eq!(states.unwrap_or_default(), ends, "WITHHOLDS where it opens");
    }
    assert_eq!(seen, 5);
}

/// x-locale-per-person: the pack says where a Party's language is kept, and the load checks it names a known entity,
/// a uuid party field and a text locale field.
#[test]
fn recipient_locale_is_checked_at_load() {
    let rl = tutoring().messaging.recipient_locale.clone();
    assert_eq!(
        rl,
        Some(RecipientLocale {
            entity: "individual".into(),
            party: "actor_id".into(),
            field: "locale".into(),
        })
    );
    let decl = "recipient_locale: { entity: individual, party: actor_id, field: locale }";
    for (to, why) in [
        (
            "recipient_locale: { entity: nobody, party: actor_id, field: locale }",
            "unknown entity nobody",
        ),
        (
            "recipient_locale: { entity: individual, party: first_name, field: locale }",
            "individual.first_name is not a uuid field",
        ),
        (
            "recipient_locale: { entity: individual, party: actor_id, field: birth_date }",
            "individual.birth_date is not a text field",
        ),
        (
            "recipient_locale: { entity: individual, party: actor_id, field: language }",
            "unknown field individual.language",
        ),
    ] {
        let e = match tutoring_with(MSG, decl, to) {
            Ok(_) => panic!("{to}: loaded, want the refusal: {why}"),
            Err(e) => e.to_string(),
        };
        assert!(e.contains(why), "{to}: {e}");
    }
    // Without the declaration, nothing is read: every message reads the pack's default language.
    let m = tutoring_with(MSG, decl, "").unwrap();
    assert_eq!(m.messaging.recipient_locale, None);
}

/// rev1 kmob #114 NIT 2: a language's message date pattern is checked at load.
#[test]
fn a_message_date_pattern_is_checked_at_load() {
    let fr = "packs/tutoring/i18n/fr.yaml";
    let ok = "format.message_date: \"DD/MM/YYYY\"";
    tutoring_with(fr, ok, ok).expect("the pack's date patterns load");
    for bad in ["DD/MM", "%d/%m/%Y", "DD/MM/YYYY h"] {
        let e = tutoring_with(fr, ok, &format!("format.message_date: {bad:?}"))
            .expect_err(&format!("{bad} loaded"));
        assert!(
            e.to_string().contains("format.message_date") && e.to_string().contains("i18n/fr.yaml"),
            "A MALFORMED DATE PATTERN IS REFUSED: {e}"
        );
    }
}

/// k-reader-time-zone: the pack says where a Party's own time zone is kept, checked at load like their language.
#[test]
fn recipient_time_zone_is_checked_at_load() {
    let rz = tutoring().messaging.recipient_time_zone.clone();
    assert_eq!(
        rz,
        Some(RecipientLocale {
            entity: "individual".into(),
            party: "actor_id".into(),
            field: "time_zone".into(),
        })
    );
    let decl = "recipient_time_zone: { entity: individual, party: actor_id, field: time_zone }";
    for (to, why) in [
        (
            "recipient_time_zone: { entity: nobody, party: actor_id, field: time_zone }",
            "recipient_time_zone: unknown entity nobody",
        ),
        (
            "recipient_time_zone: { entity: individual, party: first_name, field: time_zone }",
            "recipient_time_zone: individual.first_name is not a uuid field",
        ),
        (
            "recipient_time_zone: { entity: individual, party: actor_id, field: birth_date }",
            "recipient_time_zone: individual.birth_date is not a text field",
        ),
        (
            "recipient_time_zone: { entity: individual, party: actor_id, field: zone }",
            "recipient_time_zone: unknown field individual.zone",
        ),
    ] {
        let e = match tutoring_with(MSG, decl, to) {
            Ok(_) => panic!("{to}: loaded, want the refusal: {why}"),
            Err(e) => e.to_string(),
        };
        assert!(e.contains(why), "{to}: {e}");
    }
    // Without the declaration, nothing is read: every message reads the agency's time only.
    let m = tutoring_with(MSG, decl, "").unwrap();
    assert_eq!(m.messaging.recipient_time_zone, None);
}

/// x-decimal-field: a decimal declares its scale (0 to 6) and nothing a decimal cannot hold; what reads decimals only
/// in part B (a default, a command input, a label copy) is refused at load. Each refusal names itself in the panic.
#[test]
fn a_decimal_field_is_checked_at_load() {
    const ENG: &str = "packs/tutoring/blueprints/engagement.yaml";
    const AT: &str = "  - { name: status, type: text, label: field.common.status }\n";
    let field = "{ name: hours, type: decimal, nullable: true, label: field.engagement.notes, \
                 rules: { scale: 1, min: 0, max: 40 } }";
    let add = |f: &str| format!("  - {f}\n{AT}");
    let m = tutoring_with(ENG, AT, &add(field)).expect("a decimal field loads");
    let f = m.blueprint("engagement").unwrap().field("hours").unwrap();
    assert_eq!((f.ty, f.rules.scale), (FieldType::Decimal, Some(1)));
    let refuses =
        |what: &str, edits: &[(&str, &str, &str)], needle: &str| match tutoring_with_all(edits) {
            Ok(_) => panic!("decimal refusal missing: {what}"),
            Err(e) => assert!(
                e.to_string().contains(needle),
                "decimal refusal {what}: {e}"
            ),
        };
    let with = |rules: &str| field.replace("rules: { scale: 1, min: 0, max: 40 }", rules);
    refuses(
        "no scale",
        &[(ENG, AT, &add(&with("rules: { min: 0 }")))],
        "hours: a decimal needs rules.scale (0 to 6)",
    );
    refuses(
        "scale over 6",
        &[(ENG, AT, &add(&with("rules: { scale: 7 }")))],
        "hours: scale 7 is over 6",
    );
    refuses(
        "a default",
        &[(
            ENG,
            AT,
            &add(&field.replace("nullable: true,", "nullable: true, default: 1,")),
        )],
        "hours: default does not fit Decimal",
    );
    refuses(
        "a reference",
        &[(
            ENG,
            AT,
            &add(&field.replace("nullable: true,", "nullable: true, ref: org_unit,")),
        )],
        "hours: ref org_unit must be a uuid field",
    );
    refuses(
        "scale on text",
        &[(
            ENG,
            "rules: { min_len: 2, max_len: 120 } }",
            "rules: { min_len: 2, max_len: 120, scale: 2 } }",
        )],
        "title: scale applies to decimal fields only",
    );
    refuses(
        "trim on a number",
        &[(
            ENG,
            AT,
            &add(&field.replace("rules: {", "rules: { trim: true,")),
        )],
        "hours: length, format and options apply to text fields only",
    );
    refuses(
        "a decimal command input",
        &[(
            ENG,
            "      - name: detail\n",
            "      - { name: amount, type: decimal, label: input.engagement.end_pair.end_kind }\n      - name: detail\n",
        )],
        "input amount: a decimal input is not offered yet",
    );
    refuses(
        "a label copying a decimal",
        &[
            (ENG, AT, &add(field)),
            (
                "packs/tutoring/blueprints/occurrence.yaml",
                "read_model:\n  labels:\n",
                "read_model:\n  labels:\n    - { name: pair_hours, of: engagement_id, field: hours, type: decimal, label: field.engagement.notes }\n",
            ),
        ],
        "label pair_hours: hours is not a visible field of engagement",
    );
}

/// G-PCA2-1: a summing count adds two visible timestamps of the counted entity (or, G-PCW-41, one visible whole number),
/// a ratio divides two plain counts of the blueprint, a fill measures a plain count against a count, an age reads a
/// visible date of the record. Each refusal names its case.
#[test]
fn sums_ratios_and_ages_read_only_what_they_may() {
    const INDIVIDUAL: &str = "packs/tutoring/blueprints/individual.yaml";
    let refused_as = |what: &str, from: &str, to: &str, needle: &str| match tutoring_with(
        INDIVIDUAL, from, to,
    ) {
        Ok(_) => panic!("{what}: loaded"),
        Err(e) => assert!(e.to_string().contains(needle), "{what}: {e}"),
    };
    tutoring_with(INDIVIDUAL, "", "")
        .expect("the tutoring pack loads with its sums, ratio, fill and age");
    refused_as(
        "a sum over a field that is no timestamp",
        "minutes_between: [starts_at, ends_at]",
        "minutes_between: [starts_at, status]",
        "count minutes_given: sum: minutes_between must name two visible timestamp fields of occurrence",
    );
    refused_as(
        "sessions still to come by a field that is no date",
        "where: { status: [done] }, label: field.individual.sessions_given",
        "where: { status: [done] }, from_today: title, label: field.individual.sessions_given",
        "count sessions_given: from_today: title is not a visible date or timestamp field of occurrence",
    );
    const HELD: &str =
        "belongs_to: { on: occurrence_id, where: { kind: [tutorial], status: [done, archived] } }";
    for (what, to, needle) in [
        (
            "within a field that is no reference",
            "belongs_to: { on: party_id, where: { status: [done] } }",
            "belongs_to: party_id is not a visible reference of participation",
        ),
        (
            "within nothing said",
            "belongs_to: { on: occurrence_id, where: {} }",
            "or no where",
        ),
        (
            "within a state that is none",
            "belongs_to: { on: occurrence_id, where: { status: [someday] } }",
            "where status: not a field with declared values of occurrence",
        ),
    ] {
        refused_as(what, HELD, to, needle);
    }
    // Why someone left is internal: how many left for one kind of reason would tell it.
    const COUNT: &str = "    - { name: tutorials_attended,";
    refused_as(
        "within an internal reference",
        COUNT,
        &format!(
            "    - {{ name: left_for, entity: individual, by: managed_by, belongs_to: {{ on: exit_reason_id, where: {{ status: [active] }} }}, label: field.individual.tutorials_attended }}\n{COUNT}"
        ),
        "count left_for: belongs_to: exit_reason_id is not a visible reference of individual",
    );
    refused_as(
        "BELONGS TO AND MEETS: ONE WOULD BE LEFT OUT",
        HELD,
        &format!(
            "{HELD}, meets: {{ entity: availability, by: party_id, same: [weekday], holds: [start_minute, end_minute], days: [valid_from, valid_until] }}"
        ),
        "count tutorials_attended: belongs_to and meets together",
    );
    // A birth date is a date, and internal: the count would tell it.
    let count = "by: group_id, label: field.cohort.learner_count";
    match tutoring_with(COHORT, count, &format!("from_today: birth_date, {count}")) {
        Ok(_) => panic!("records still to come by an internal date: loaded"),
        Err(e) => assert!(e.to_string().contains("count learner_count: from_today: birth_date is not a visible date or timestamp field of learner"), "{e}"),
    }
    refused_as(
        "a ratio over a field that is no count",
        "over: attendance_recorded,",
        "over: entered_on,",
        "ratio attendance_rate: of and over must be counts of individual (not sums)",
    );
    refused_as(
        "a ratio over a sum",
        "of: attendance_present,",
        "of: minutes_given,",
        "ratio attendance_rate: of and over must be counts of individual (not sums)",
    );
    // G-PCW-41: a sum of a whole-number field, and a fill of a plain count against a count, over 0 read as at least 1.
    let sum_of = "count places_offered: sum: minutes_between must name two visible timestamp fields of capacity, or of one visible int field, on a count without through";
    refused_as(
        "a sum of a field that is no number",
        "sum: { of: slots }",
        "sum: { of: note }",
        sum_of,
    );
    refused_as(
        "a sum of both a number and a time span",
        "sum: { of: slots }",
        "sum: { of: slots, minutes_between: [starts_at, ends_at] }",
        sum_of,
    );
    refused_as("a sum of nothing", "sum: { of: slots }", "sum: {}", sum_of);
    // A sum of an internal number would tell its reader what the field holds.
    let e = tutoring_with_all(&[(
        "packs/tutoring/blueprints/capacity.yaml",
        "    status: { field: status, kind: string }\n",
        "    status: { field: status, kind: string }\n  internal: [remaining]\n",
    )])
    .expect_err("a sum of an internal number: loaded");
    assert!(
        e.to_string()
            .contains(&sum_of.replace("places_offered", "places_left")),
        "a sum of an internal number: {e}"
    );
    let fill = "fill matching_status: of must be a plain count of individual, over and room counts of it, over_default at least 1";
    refused_as(
        "a fill of a sum",
        "of: pairs_provided, over: places_offered",
        "of: places_offered, over: places_offered",
        fill,
    );
    refused_as(
        "a fill over no count",
        "over: places_offered, room",
        "over: entered_on, room",
        fill,
    );
    refused_as(
        "a fill capped by no count",
        "room: places_left,",
        "room: entered_on,",
        fill,
    );
    refused_as(
        "a fill whose over may read 0",
        "over_default: 1,",
        "over_default: 0,",
        fill,
    );
    refused_as(
        "a fill with a level no language names",
        "field.individual.matching_status.partly,",
        "field.individual.matching_status.half,",
        "field.individual.matching_status.half",
    );
    refused_as(
        "an age of a field that is no date",
        "of: entered_on, unit: months",
        "of: first_name, unit: months",
        "age months_since_entry: first_name is not a visible date field of individual",
    );
}

/// k-metrics-domain: a count over the units a record manages, and one over a span of the agency's calendar.
#[test]
fn a_count_within_units_or_a_span_reads_only_what_it_may() {
    const MEMBERSHIP: &str = "packs/tutoring/blueprints/membership.yaml";
    let (units, days) = (
        "within scope: it must be",
        "must be a visible date or timestamp field",
    );
    for (from, to, wanted) in [
        (
            "within: scope,",
            "within: groups,",
            "within groups: it must be",
        ),
        (
            "within: scope,",
            "within: org_unit_id,",
            "within org_unit_id: it",
        ),
        ("by: org_unit_id, within", "by: sector_id, within", units),
        ("within: scope,", "within: scope, on: org_unit_id,", units),
        (
            "within: scope,",
            "within: scope, through: { entity: membership, by: actor_id, list: children },",
            units,
        ),
        (
            "within: scope,",
            "within: scope, distinct: { of: id, with: [actor_id] },",
            units,
        ),
        ("field: partner_at,", "field: city,", days),
        ("span: this_school_year", "span: this_month", days),
    ] {
        match tutoring_with(MEMBERSHIP, from, to) {
            Ok(_) => panic!("{to}: loaded"),
            Err(e) => assert!(e.to_string().contains(wanted), "{to}: {e}"),
        }
    }
    // An internal field: the count would tell it.
    for (entity, field, wanted) in [
        ("membership", "scope", units),
        ("site_profile", "partner_at", days),
    ] {
        let path = format!("packs/tutoring/blueprints/{entity}.yaml");
        let ty = if entity == "membership" {
            "Membership"
        } else {
            "SiteProfile"
        };
        let ty = format!("  entity_type: {ty}\n");
        match tutoring_with(&path, &ty, &format!("{ty}  internal: [{field}]\n")) {
            Ok(_) => panic!("INTERNAL {field} COUNTED BY: loaded"),
            Err(e) => assert!(
                e.to_string().contains(wanted),
                "INTERNAL {field} COUNTED BY: {e}"
            ),
        }
    }
}

/// k-metrics-domain: a count of the people whose windows meet reads declared, visible fields only.
#[test]
fn a_count_of_windows_that_meet_reads_only_what_it_may() {
    const INDIVIDUAL: &str = "packs/tutoring/blueprints/individual.yaml";
    let (least, meets) = ("at_least: status", "count tutors_free: meets availability");
    for (from, to, wanted) in [
        ("{ remaining: 1 }", "{ status: 1 }", least),
        ("same: [weekday]", "same: [start_minute]", meets),
        ("same: [weekday]", "same: []", meets),
        ("holds: [start_minute,", "holds: [weekday,", meets),
        ("days: [valid_from,", "days: [weekday,", meets),
        (
            "where: { kind: [available], status: [active] }\n        same",
            "where: { kind: [sometimes] }\n        same",
            meets,
        ),
        (
            "at_least: { remaining: 1 }\n",
            "at_least: { remaining: 1 }\n      distinct: { of: id, with: [actor_id] }\n",
            meets,
        ),
        (
            "      meets:\n        entity: availability\n        by: party_id",
            "      meets:\n        entity: availability\n        by: kind",
            meets,
        ),
        (
            "at_least: { remaining: 1 }",
            "at_least: { remaining: 1 }\n      sum: { of: remaining }",
            meets,
        ),
        (
            "by: actor_id, where: { status: [active] } }",
            "by: kind, where: { status: [active] } }",
            meets,
        ),
        (
            "by: actor_id, where: { status: [active] } }",
            "by: actor_id, where: { status: [gone] } }",
            meets,
        ),
        (
            "by: actor_id, where: { status: [active] } }",
            "by: actor_id, where: {} }",
            meets,
        ),
    ] {
        match tutoring_with(INDIVIDUAL, from, to) {
            Ok(_) => panic!("{to}: loaded"),
            Err(e) => assert!(e.to_string().contains(wanted), "{to}: {e}"),
        }
    }
    // An internal field of the windows: the count would tell it.
    let ty = "  entity_type: Availability\n";
    for field in ["party_id", "kind", "weekday", "end_minute", "valid_until"] {
        let path = "packs/tutoring/blueprints/availability.yaml";
        match tutoring_with(path, ty, &format!("{ty}  internal: [{field}]\n")) {
            Ok(_) => panic!("INTERNAL {field} OF A WINDOW: loaded"),
            Err(e) => assert!(
                e.to_string().contains("meets availability"),
                "INTERNAL {field} OF A WINDOW: {e}"
            ),
        }
    }
}

/// G-PCB-19: a distinct count reads a visible uuid of the counted rows and visible uuids of the record, on a plain count.
#[test]
fn a_distinct_count_reads_visible_uuids_only() {
    const D: &str = "distinct: { of: party_id, with: [provider_id, beneficiary_id] }";
    let needle = "count expected_count: distinct: of must be a visible uuid field of participation and with visible uuid fields of occurrence, on a count without through or sum";
    refused(
        OCC,
        D,
        "distinct: { of: role, with: [provider_id] }",
        needle,
    );
    refused(OCC, D, "distinct: { of: party_id, with: [title] }", needle);
    refused(
        OCC,
        D,
        "distinct: { of: party_id }, sum: { minutes_between: [joined_at, left_at] }",
        needle,
    );
}

/// A wait counts the days between a visible date of the record and one of the counted rows, on a plain count; nothing
/// is a percentage of days, nor filled by them.
#[test]
fn a_wait_is_between_two_visible_dates() {
    const D: &str = "days_to_first: { from: entered_on, to: starts_on }";
    let needle = "count days_to_pair: days_to_first: from must be a visible date field of individual and to one of engagement";
    for to in [
        "days_to_first: { from: created_at, to: starts_on }",
        "days_to_first: { from: birth_date, to: starts_on }",
        "days_to_first: { from: entered_on, to: ended_at }",
        "days_to_first: { from: entered_on, to: starts_on }, distinct: { of: beneficiary_id }",
        "days_to_first: { from: entered_on, to: starts_on }, sum: { of: weekly_hours }",
    ] {
        match tutoring_with(INDIVIDUAL, D, to) {
            Ok(_) => panic!("NOT TWO VISIBLE DATES: {to}"),
            Err(e) => assert!(e.to_string().contains("count days_to_pair"), "{to}: {e}"),
        }
    }
    // A count that answers something else would show its number as days: each of these loads without `days_to_first`.
    let line = format!("by: provider_id, on: actor_id, {D}");
    for (part, to) in [
        (
            "through",
            "by: provider_id, on: actor_id, through: { entity: membership, by: actor_id, list: children }",
        ),
        ("within", "by: site_id, within: wish_site_ids"),
        (
            "meets",
            "by: provider_id, on: actor_id, meets: { entity: availability, by: party_id, same: [weekday], holds: [start_minute, end_minute], days: [valid_from, valid_until] }",
        ),
    ] {
        tutoring_with(
            INDIVIDUAL,
            &format!("{line}, label: field.individual.days_to_pair"),
            &format!("{to}, label: field.individual.days_to_pair"),
        )
        .unwrap_or_else(|e| panic!("{part} alone: {e}"));
        match tutoring_with(INDIVIDUAL, &line, &format!("{to}, {D}")) {
            Ok(_) => panic!("DAYS OF ANOTHER COUNT: {part}"),
            Err(e) => assert!(e.to_string().contains(needle), "{part}: {e}"),
        }
    }
    refused(
        "packs/tutoring/blueprints/engagement.yaml",
        "  entity_type: Engagement\n",
        "  entity_type: Engagement\n  internal: [starts_on]\n",
        needle,
    );
    for (from, to) in [
        ("of: attendance_present,", "of: days_to_pair,"),
        ("of: pairs_provided, over", "of: days_to_pair, over"),
        ("over: places_offered", "over: days_to_pair"),
    ] {
        match tutoring_with(INDIVIDUAL, from, to) {
            Ok(_) => panic!("DAYS AS A COUNT {to}: loaded"),
            Err(e) => assert!(e.to_string().contains("must be"), "{to}: {e}"),
        }
    }
}

/// G-PCC-PW1: a lookup filters as it sorts (the kernel renders the list's own lookup under the reader's view of its
/// target); a lookup naming its `field` shows that field, so its target needs no display, while one showing the display
/// still does; list labels (a JSON list of names) never filter.
#[test]
fn a_lookup_filters_and_a_field_lookup_needs_no_display() {
    const UNIT: &str = "packs/tutoring/blueprints/org_unit.yaml";
    const OCC: &str = "packs/tutoring/blueprints/occurrence.yaml";
    tutoring_with(
        "packs/tutoring/blueprints/membership.yaml",
        "filter: [actor_id, org_unit_id, role, annual_goal, partners_this_year, ends_at, staff_closed]",
        "filter: [actor_id, org_unit_id, role, annual_goal, partners_this_year, ends_at, staff_closed, person_label]",
    )
    .expect("G-PCC-PW1: a lookup in list.filter");
    // A text lookup is searched too; a list of labels is not, nor a lookup of another type.
    tutoring_with(UNIT, "search: [name]", "search: [name, site_city]")
        .expect("a text lookup searched");
    for (path, had, name) in [
        (UNIT, "name", "site_rooms"),
        (
            OCC,
            "title, provider_label, beneficiary_label, participants.party_label, guests.first_name, guests.last_name",
            "level_labels",
        ),
    ] {
        refused(
            path,
            &format!("search: [{had}]"),
            &format!("search: [{had}, {name}]"),
            &format!("list.search: {name}"),
        );
    }
    refused(
        UNIT,
        "{ name: site_city, entity: site_profile, by: org_unit_id, field: city,",
        "{ name: site_city, entity: site_profile, by: org_unit_id,",
        "lookup site_city: site_profile declares no display",
    );
    refused(
        OCC,
        "filter: [status, starts_at,",
        "filter: [level_labels, status, starts_at,",
        "list.filter: level_labels",
    );
}

/// G41: `access.summary` names fields, labels or computed columns, never internal ones; a computed column in it reads
/// summary columns only (it is stored, not masked per reader).
#[test]
fn a_summary_reads_summary_columns_only() {
    const IND: &str = "packs/tutoring/blueprints/individual.yaml";
    const DECL: &str = "  summary: [first_name, last_name, display_name, kind, site_id, site_label, level_id, status]";
    refused(
        IND,
        DECL,
        "  summary: [first_name, display_name, kind, site_id, site_label, level_id, status]",
        "summary: computed display_name reads a column outside the summary",
    );
    refused(
        IND,
        DECL,
        "  summary: [first_name, last_name, display_name, notes]",
        "summary: notes is not a field, label or computed column of the blueprint, or is internal",
    );
    refused(
        IND,
        DECL,
        "  summary: [first_name, nowhere]",
        "summary: nowhere is not a field, label or computed column of the blueprint, or is internal",
    );
    tutoring_with(
        IND,
        DECL,
        "  summary: [first_name, last_name, display_name]",
    )
    .expect("a computed column over summary fields");
}

/// G108: a list audience names filterable closed lists only: roles a multi-select, mode a single value, one at least.
#[test]
fn a_list_audience_names_filterable_closed_lists() {
    const MEDIA: &str = "packs/tutoring/blueprints/media_item.yaml";
    const DECL: &str = "  audience: { roles: roles, mode: mode }";
    let why = "list.audience: roles must be a filterable multi-select";
    for bad in [
        "  audience: { roles: mode, mode: mode }",
        "  audience: { roles: roles, mode: roles }",
        "  audience: { roles: name }",
        "  audience: {}",
    ] {
        refused(MEDIA, DECL, bad, why);
    }
    // A field the list does not filter on.
    refused(
        MEDIA,
        "filter: [kind, status, mode, roles,",
        "filter: [kind, status, roles,",
        why,
    );
    tutoring_with(MEDIA, DECL, "  audience: { roles: roles }").expect("roles alone");
    tutoring_with(MEDIA, DECL, "  audience: { mode: mode }").expect("mode alone");
    // On a blueprint read as a summary (G41), its fields are summary fields: a guardian would narrow their children
    // by a hidden value otherwise.
    const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
    const LIST: &str = "  filter: [kind, site_id,";
    let hidden =
        "  audience: { roles: volunteer_roles, mode: support_kind }\n  filter: [kind, site_id,";
    refused(
        PERSON,
        LIST,
        hidden,
        "list.audience: volunteer_roles is not in access.summary",
    );
    refused(
        PERSON,
        LIST,
        "  audience: { mode: support_kind }\n  filter: [kind, site_id,",
        "list.audience: support_kind is not in access.summary",
    );
    tutoring_with(
        PERSON,
        LIST,
        "  audience: { mode: kind }\n  filter: [kind, site_id,",
    )
    .expect("an audience on a summary field");
}

/// `access.values_from`: a multi-select no command sets, and a `text_list` key that allows only its options.
#[test]
fn a_setting_lists_only_options_of_its_field() {
    const PROG: &str = "packs/tutoring/blueprints/programme.yaml";
    const FROM: &str = "values_from: { roles: programme.limit_roles }";
    for to in [
        "values_from: { roles: programme.no_such_key }",
        // Any role: the key allows more than the options.
        "values_from: { roles: admin.roles }",
        "values_from: { delivery: programme.limit_roles }",
    ] {
        refused(PROG, FROM, to, "access.values_from");
    }
    refused(
        PROG,
        "suspend: { label: command.programme.suspend,",
        "suspend: { label: command.programme.suspend, fields: [roles],",
        "access.values_from",
    );
}

/// k-programme-window-site: a policy may follow a multi-select of another record through a label copying it (a
/// programme window and its programme's `roles`): a list of the copy only, of a closed multi-select only, never a
/// copied text read as a list nor the copied list read as text.
#[test]
fn an_access_list_reads_a_copied_multi_select() {
    const AV: &str = "packs/tutoring/blueprints/availability.yaml";
    const ATTR: &str = "    programme_roles: { field: programme_roles, kind: list }";
    const COPY: &str = "of: programme_id, field: roles, type: json,";
    let m = tutoring();
    let av = m.blueprint("availability").unwrap();
    let at = &av.access.as_ref().unwrap().attrs["programme_roles"];
    assert_eq!(
        (at.field.as_str(), at.kind),
        ("programme_roles", Some(crate::model::AttrKind::List)),
        "the shipped pack reads the copied roles as a list"
    );
    // The copy keeps the field's own type (a free json field is refused: a_label_copying_a_field_is_checked).
    refused(
        AV,
        COPY,
        "of: programme_id, field: roles, type: text,",
        "label programme_roles: type must be roles's own type",
    );
    // A copied text is no list; the copied list is no text.
    refused(
        AV,
        ATTR,
        "    programme_roles: { field: programme_label, kind: list }",
        "access attr programme_roles: unknown field programme_label",
    );
    refused(
        AV,
        ATTR,
        "    programme_roles: { field: programme_roles, kind: string }",
        "access attr programme_roles: unknown field programme_roles",
    );
}

/// A policy reads a list of the record (`kind: list`) only from a multi-select with options, whose values it can name.
#[test]
fn an_access_list_reads_a_multi_select_with_options() {
    const MEDIA: &str = "packs/tutoring/blueprints/media_item.yaml";
    const STATUS: &str = "    status: { field: status, kind: string }";
    let with = |field: &str| format!("{STATUS}\n    shown_to: {{ field: {field}, kind: list }}");
    tutoring_with(MEDIA, STATUS, &with("roles")).expect("a multi-select with options");
    let why = "access attr shown_to: kind list needs a multi-select field with options";
    // A text, a single choice.
    for field in ["name", "mode"] {
        refused(MEDIA, STATUS, &with(field), why);
    }
    // A list of references: ids, not values a policy can name.
    const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
    const KIND: &str = "    kind: { field: kind, kind: string }";
    refused(
        PERSON,
        KIND,
        &format!("{KIND}\n    shown_to: {{ field: subject_ids, kind: list }}"),
        why,
    );
}

/// G35: `create.as_caller` names plain uuid fields of the blueprint, at create only.
#[test]
fn as_caller_names_plain_uuid_fields_at_create() {
    const NS: &str = "packs/tutoring/blueprints/notification_setting.yaml";
    for (to, why) in [
        (
            "  as_caller: [session_reminders]",
            "create.as_caller session_reminders",
        ),
        ("  as_caller: [nowhere]", "create.as_caller nowhere"),
    ] {
        refused(NS, "  as_caller: [actor_id]", to, why);
    }
    refused(
        NS,
        "  fields: [session_reminders, session_reminder_hours, report_reminders]\n",
        "  fields: [session_reminders, session_reminder_hours, report_reminders]\n  as_caller: [actor_id]\n",
        "update.as_caller",
    );
    // Written at create, never changed after.
    let create = "  fields: [actor_id, session_reminders, session_reminder_hours, report_reminders]\n  as_caller";
    let gone =
        "  fields: [session_reminders, session_reminder_hours, report_reminders]\n  as_caller";
    refused(NS, create, gone, "create.as_caller actor_id");
    let update = "  fields: [session_reminders, session_reminder_hours, report_reminders]\naccess";
    let changed =
        "  fields: [actor_id, session_reminders, session_reminder_hours, report_reminders]\naccess";
    refused(NS, update, changed, "create.as_caller actor_id");
}

/// `create.not_caller` names uuid fields of the blueprint that nothing changes later, at create only.
#[test]
fn not_caller_names_fixed_uuid_fields_at_create() {
    const VA: &str = "packs/tutoring/blueprints/volunteer_assessment.yaml";
    let is = "  not_caller: [person_id]";
    for (to, why) in [
        ("  not_caller: [kind]", "create.not_caller kind"),
        ("  not_caller: [nowhere]", "create.not_caller nowhere"),
    ] {
        refused(VA, is, to, why);
    }
    let changed = "update:\n  fields: [person_id]\n";
    refused(
        VA,
        "update:\n  fields: []\n",
        changed,
        "create.not_caller person_id",
    );
    let update = "update:\n  fields: []\n  not_caller: [person_id]\n";
    refused(VA, "update:\n  fields: []\n", update, "update.not_caller");
}

/// One-step create (`create.with`): the child is another generic-API entity a client may create, linked by a fixed
/// uuid `ref` to this entity; no nesting, no update-time children.
#[test]
fn a_create_with_child_is_a_fixed_ref_of_a_creatable_entity() {
    const UNIT: &str = "packs/tutoring/blueprints/org_unit.yaml";
    const DECL: &str = "    - { entity: site_profile, by: org_unit_id }";
    // A link written at create only, but no ref (city, taken out of the profile's update fields); and a ref a later
    // update could move (org_unit_id, put into them).
    const SITE: &str = "packs/tutoring/blueprints/site_profile.yaml";
    const UPD: &str = "update:\n  fields: [category, code, registry_code, address_line1, address_line2, postal_code, city,";
    for (link, upd, needle) in [
        (
            "city",
            UPD.replace(" city,", ""),
            "create.with site_profile: city must be a uuid ref to org_unit",
        ),
        (
            "org_unit_id",
            UPD.replace("[category,", "[org_unit_id, category,"),
            "create.with site_profile: org_unit_id must be a uuid ref",
        ),
    ] {
        let decl = format!("    - {{ entity: site_profile, by: {link} }}");
        let e = tutoring_with_all(&[(UNIT, DECL, &decl), (SITE, UPD, &upd)])
            .expect_err(&format!("no refusal: {needle}"));
        assert!(
            e.to_string().contains(needle),
            "{e} does not mention {needle}"
        );
    }
    refused(
        UNIT,
        DECL,
        "    - { entity: no_such_thing, by: org_unit_id }",
        "create.with no_such_thing: no such entity",
    );
    refused(
        UNIT,
        DECL,
        "    - { entity: org_unit, by: parent_id }",
        "create.with org_unit: both entities must be on the generic API, and the child another entity",
    );
    refused(
        UNIT,
        DECL,
        "    - { entity: site_profile, by: org_unit_id }\n    - { entity: site_profile, by: org_unit_id }",
        "create.with site_profile: no nesting, no repeat",
    );
    refused(
        UNIT,
        "update:\n  fields: [name]",
        "update:\n  fields: [name]\n  with:\n    - { entity: site_profile, by: org_unit_id }",
        "update.with: children are created at create only",
    );
}

/// The connection kinds (ADR 037): the shipped list, and a kind declared twice or without a label is refused.
#[test]
fn connection_kinds_are_a_checked_closed_list() {
    let ids: Vec<&str> = tutoring()
        .connection_kinds
        .iter()
        .map(|k| k.id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "email", "sms", "push", "calendar", "video", "crm", "training", "content", "ai"
        ]
    );
    let with = |from: &str, to: &str| {
        let owned: Vec<(String, String)> = tutoring_sources()
            .files
            .iter()
            .map(|(p, t)| {
                let t = if *p == crate::connections::PATH {
                    assert!(t.contains(from), "fixture moved: {from}");
                    t.replacen(from, to, 1)
                } else {
                    t.to_string()
                };
                (p.to_string(), t)
            })
            .collect();
        Manifest::from_sources(&Sources {
            files: owned
                .iter()
                .map(|(p, t)| (p.as_str(), t.as_str()))
                .collect(),
        })
    };
    let e = with("{ id: sms,", "{ id: email,").unwrap_err();
    assert!(
        e.to_string().contains("declared twice"),
        "A KIND DECLARED TWICE WAS ACCEPTED: {e}"
    );
    let e = with(
        "label: connection.kind.ai",
        "label: connection.kind.nowhere",
    )
    .unwrap_err();
    assert!(e.to_string().contains("no English text"), "{e}");
}

/// The AI features (c-ai-port): the shipped list carries no personal data, and a feature declared twice is refused.
#[test]
fn ai_features_are_a_checked_closed_list() {
    let shipped = &tutoring().ai_features;
    let declared: Vec<(&str, bool)> = shipped
        .iter()
        .map(|f| (f.id.as_str(), f.personal_data))
        .collect();
    // f-ai-assistant: the session assistant is told no person, so it is declared without personal data too
    assert_eq!(
        declared,
        [("help_chat", false), ("session_assistant", false)]
    );
    let key = tutoring().registry.iter().find(|k| k.key == "ai.features");
    let ids: Vec<&str> = shipped.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(
        key.unwrap().allowed,
        ids,
        "A TENANT MAY SWITCH ON WHAT IS NOT AN AI FEATURE"
    );
    let twice = "  - { id: help_chat, personal_data: true, label: ai.feature.help_chat }\n";
    let nameless = "  - { id: other, personal_data: true, label: ai.feature.nowhere }\n";
    for (line, why) in [(twice, "declared twice"), (nameless, "no English text")] {
        let owned: Vec<(String, String)> = tutoring_sources()
            .files
            .iter()
            .map(|(p, t)| {
                let more = if *p == crate::ai_features::PATH {
                    line
                } else {
                    ""
                };
                (p.to_string(), format!("{t}{more}"))
            })
            .collect();
        let files = owned.iter().map(|(p, t)| (p.as_str(), t.as_str()));
        let e = Manifest::from_sources(&Sources {
            files: files.collect(),
        })
        .unwrap_err();
        assert!(
            e.to_string().contains(why),
            "A BAD AI FEATURE LIST WAS ACCEPTED: {e}"
        );
    }
}

/// Who may be enrolled is the pack's file, and the modes that get a group are its own.
#[test]
fn the_training_file_names_choices_of_its_entity() {
    let path = "packs/tutoring/training.yaml";
    let m = crate::tutoring();
    let groups = m.registry.iter().find(|d| d.key == "training.groups");
    let takes = |v: &str| groups.unwrap().accepts(&serde_json::json!([v]));
    assert!(takes("remote=group-1"));
    assert!(
        !takes("abroad=group-1"),
        "A MODE THE PACK LACKS GOT A GROUP"
    );
    let steps = m
        .registry
        .iter()
        .find(|d| d.key == "training.steps")
        .unwrap();
    assert!(steps.accepts(&serde_json::json!(["remote_tutor/validation"])));
    for bad in ["validation", "remote_tutor/rules", "nobody/validation"] {
        assert!(
            !steps.accepts(&serde_json::json!([bad])),
            "A STEP THE PACK LACKS WAITS: {bad}"
        );
    }
    for (from, to, why) in [
        ("training/1", "training/2", "format"),
        ("entity: individual", "entity: nobody", "not found"),
        ("values: [tutor]", "values: [stranger]", "options of kind"),
        ("values: [archived]", "values: []", "options of status"),
        ("field: kind", "field: email", "not a choice"),
        ("group_by: modes", "group_by: kind", "not a choice"),
        ("email: email", "email: birth_date", "not a Text field"),
        (
            "since: training_since",
            "since: birth_date",
            "no module-only command",
        ),
        (
            "certificate: training_certificate",
            "certificate: notes",
            "not a File field",
        ),
        (
            "settled: record_validated_on",
            "settled: email",
            "not a Date field",
        ),
        (
            "done: trained_on",
            "done: birth_date",
            "no module-only command",
        ),
    ] {
        let e = tutoring_with(path, from, to).expect_err(why);
        assert!(e.to_string().contains(why), "{why}: {e}");
    }
}

#[test]
fn a_calendar_file_that_does_not_fit_the_pack_is_refused() {
    let path = "packs/tutoring/calendar.yaml";
    let c = crate::tutoring()
        .calendar
        .as_ref()
        .expect("a calendar file");
    assert_eq!(c.kinds["tutorial"], ["learner", "tutor"]);
    for (from, to, needle) in [
        (
            "format: calendar/1",
            "format: calendar/2",
            "format calendar/2",
        ),
        (
            "entity: occurrence\nstarts",
            "entity: nothing\nstarts",
            "entity nothing not found",
        ),
        (
            "starts: starts_at",
            "starts: ends_at",
            "starts, ends: not the times",
        ),
        (
            "ends: ends_at",
            "ends: original_start",
            "starts, ends: not the times",
        ),
        (
            "title: title",
            "title: absence_reason",
            "absence_reason is not what occurrence shows",
        ),
        (
            "[classroom_id, site_id]",
            "[cancel_reason_id]",
            "cancel_reason_id is no place",
        ),
        (
            "[classroom_id, site_id]",
            "[provider_id]",
            "provider_id is no place",
        ),
        (
            "off: [cancelled, archived]",
            "off: [cancelled, archived, gone]",
            "off: not states",
        ),
        ("off: [cancelled, archived]", "off: []", "off: not states"),
        (
            "off: [cancelled, archived]",
            "off: [cancelled]",
            "off: archived takes nobody's time",
        ),
        (
            "by: [provider_id, substitute_id, beneficiary_id]",
            "by: []",
            "who: by names",
        ),
        ("by: [provider_id,", "by: [series_id,", "who: by names"),
        (
            "entity: participation,",
            "entity: nothing,",
            "who: entity nothing not found",
        ),
        (
            "person: party_id",
            "person: booked_by",
            "who: joined is not the roster",
        ),
        (
            "of: occurrence_id",
            "of: party_id",
            "who: joined is not the roster",
        ),
        (
            "states: [active]",
            "states: []",
            "who: joined is not the roster",
        ),
        (
            "states: [active]",
            "states: [active, gone]",
            "who: joined is not the roster",
        ),
        (
            "kind: kind\n",
            "kind: meeting_type\n",
            "kind: meeting_type is not the kind of occurrence",
        ),
        (
            "  joint: [learner, tutor]\n",
            "",
            "kinds: nobody decided about joint",
        ),
        (
            "  joint: [",
            "  joint: []\n  joint: [",
            "joint is there twice",
        ),
        (
            "  joint: [",
            "  joint: []\n  other: [",
            "kinds: other is no option",
        ),
        (
            "  joint: [learner,",
            "  joint: [nobody,",
            "kinds: nobody is not a role",
        ),
    ] {
        refused(path, from, to, needle);
    }
}

/// Someone else as the place, a reason as the kind: refused also where the pack gives each what its line asks for, a
/// reference the overlap rule guards and a required choice.
#[test]
fn a_calendar_file_never_names_a_person_or_a_reason() {
    let path = "packs/tutoring/calendar.yaml";
    let with = |edits: &[(&str, &str, &str)], loaded: &str| {
        let e = tutoring_with_all(edits).map(|_| ());
        e.expect_err(loaded).to_string()
    };
    for f in ["provider_id", "beneficiary_id"] {
        let field = format!("  - {{ name: {f}, type: uuid, ");
        let names = format!("  - {{ name: {f}, type: uuid, ref: individual, ");
        let place = format!("[{f}]");
        let e = with(
            &[
                (OCC, &field, &names),
                (path, "[classroom_id, site_id]", &place),
            ],
            "A PERSON WAS TAKEN AS THE PLACE",
        );
        assert!(e.contains(&format!("{f} is no place")), "{e}");
    }
    let id = "  - { name: id, type: uuid, label: field.common.id }\n";
    let why = "  - { name: absence_why, type: text, default: none, label: field.common.status, rules: { options: [none, illness, family] } }\n";
    let joint = "option.occurrence.kind.joint:";
    let word = |o: &str| format!("option.occurrence.absence_why.{o}: \"{o}\"\n");
    let words = ["none", "illness", "family"].map(word).concat() + joint;
    let text = crate::tutoring_sources();
    let (_, text) = text.files.iter().find(|(p, _)| *p == path).unwrap();
    let (_, kinds) = text.split_once("kind: kind\n").unwrap();
    let e = with(
        &[
            (OCC, id, &format!("{id}{why}")),
            ("packs/tutoring/i18n/en.yaml", joint, &words),
            ("packs/tutoring/i18n/fr.yaml", joint, &words),
            (path, "kind: kind\n", "kind: absence_why\n"),
            (
                path,
                kinds,
                "kinds:\n  none: [learner]\n  illness: [learner]\n  family: [learner]\n",
            ),
        ],
        "A REASON WAS TAKEN AS THE KIND",
    );
    assert!(e.contains("absence_why is not the kind"), "{e}");
}

#[test]
fn the_crm_list_is_closed_and_says_what_is_sensitive() {
    let path = "packs/tutoring/crm.yaml";
    let m = crate::tutoring();
    let key = |k: &str| m.registry.iter().find(|d| d.key == k).unwrap();
    let list = |v: &[&str]| serde_json::json!(v);
    assert!(key("crm.fields").accepts(&list(&["email"])));
    for (k, v) in [
        ("crm.fields", "birth_date"),
        ("crm.fields", "notes"),
        ("crm.sensitive_fields", "email"),
    ] {
        assert!(!key(k).accepts(&list(&[v])), "{k} TOOK {v}");
    }
    let names = key("crm.names");
    assert!(names.accepts(&list(&["email=mail", "birth_date=born"])));
    for bad in [
        &["email"][..],
        &["email="],
        &["email=a b"],
        &["email=a=b"],
        &["notes=x"],
        &["email=a", "email=b"],
        &["email=a", "phone=a"],
    ] {
        assert!(!names.accepts(&list(bad)), "{bad:?}");
    }
    assert!(!names.accepts(&list(&[&format!("email={}", "x".repeat(101))])));
    let email = "{ name: email, sensitive: false }";
    for (to, needle) in [
        ("{ name: email }", "missing field `sensitive`"),
        ("{ name: nobody, sensitive: false }", "not found"),
        ("{ name: phone, sensitive: false }", "listed twice"),
        ("{ name: level_id, sensitive: false }", "not a plain value"),
    ] {
        refused(path, email, to, needle);
    }
    let registry = "packs/core/config-registry.yaml";
    let decl = "    confirm: true\n    scopes: [tenant]";
    refused(
        registry,
        decl,
        "    confirm: true\n    scopes: [pack, tenant]",
        "a confirmed key is empty and set by the tenant only",
    );
}

#[test]
fn the_learning_content_names_a_class_with_a_code() {
    let path = "packs/tutoring/content.yaml";
    let m = crate::tutoring();
    let of = m.content.as_ref().unwrap();
    assert_eq!(of.tables(&m.blueprints), Some(("individuals", "ref_items")));
    let why = "not a reference to a record with a text";
    for (from, to) in [
        ("entity: individual", "entity: nobody"),
        ("class: level_id", "class: last_name"),
        ("class: level_id", "class: level_ids"),
        ("code: code", "code: description"),
        ("code: code", "code: main"),
    ] {
        refused(path, from, to, why);
    }
    refused(path, "content/1", "content/2", "format content/2");
    let pages = m.registry.iter().find(|d| d.key == "content.pages");
    let takes = |v: &[&str]| pages.unwrap().accepts(&serde_json::json!(v));
    assert!(
        takes(&["c6=/six", "c6b=/six"]),
        "TWO CLASSES CANNOT SHARE A PAGE"
    );
    assert!(!takes(&["c6=/six", "c6=/five"]), "ONE CLASS HAS TWO PAGES");
    refused(
        "packs/core/config-registry.yaml",
        "    pairs: true\n    shared_names: true\n    # The longest page, in bytes.\n    max: 200",
        "    shared_names: true",
        "shared_names is for pairs",
    );
}

#[test]
fn a_confirmed_key_starts_empty() {
    let registry = "packs/core/config-registry.yaml";
    let refusal = |from: &str, to: &str| {
        tutoring_with(registry, from, to)
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    let decl = "    default: []\n    pack_choices: true\n    confirm: true";
    let r = refusal(decl, "    default: [birth_date]\n    confirm: true");
    assert!(
        r.is_err_and(|e| e.contains("a confirmed key is empty and set by the tenant only")),
        "A DEFAULT HELD A VALUE NOBODY CONFIRMED"
    );
    for decl in ["confirm", "pairs"] {
        let r = refusal(
            "    type: bool\n    default: false\n    scopes: [tenant]",
            &format!("    type: bool\n    default: false\n    {decl}: true\n    scopes: [tenant]"),
        );
        assert!(r.is_err(), "{decl} on a bool");
    }
}

#[test]
fn only_plain_values_may_leave() {
    let individual = "packs/tutoring/blueprints/individual.yaml";
    let crm = "packs/tutoring/crm.yaml";
    let field = "  - { name: profile_flags, type: json,";
    let with = |decl: &str| {
        let r = tutoring_with_all(&[
            (individual, field, &format!("  - {decl}\n{field}")),
            (
                crm,
                "  - { name: email, sensitive: false }",
                "  - { name: extra, sensitive: false }",
            ),
        ]);
        r.map(|_| ()).map_err(|e| e.to_string())
    };
    let refused = |r: Result<(), String>| r.is_err_and(|e| e.contains("extra: not a plain value"));
    assert!(
        with("{ name: extra, type: text, nullable: true, label: field.individual.notes }").is_ok()
    );
    let file = "{ name: extra, type: file, nullable: true, label: field.individual.notes, file: { types: [pdf] } }";
    assert!(refused(with(file)), "A FILE MAY LEAVE");
    let json = "{ name: extra, type: json, nullable: true, schema: report_body, label: field.individual.notes }";
    assert!(refused(with(json)), "FREE JSON MAY LEAVE");
}

/// Without a kind nobody could say whether a person may be in the CRM, so an optional field cannot be the kind.
#[test]
fn a_person_in_the_crm_list_always_has_a_kind() {
    let r = tutoring_with("packs/tutoring/crm.yaml", "kind: kind", "kind: gender");
    assert!(
        r.is_err_and(|e| e
            .to_string()
            .contains("gender: not a required choice of individual")),
        "A PERSON WITHOUT A KIND MAY LEAVE"
    );
}

const PARTNER: &str = "packs/tutoring/blueprints/partner.yaml";
const PARTNER_NOTES: &str = "  - { name: notes, type: text, nullable: true, label: field.partner.notes, rules: { max_len: 4000 } }\n";

/// The partner blueprint with one more field after `notes`.
fn partner_with_field(field: &str) -> Result<Manifest, ManifestError> {
    tutoring_with(
        PARTNER,
        PARTNER_NOTES,
        &format!("{PARTNER_NOTES}  - {field}\n"),
    )
}

#[test]
fn a_file_field_declares_its_types_and_size_and_holds_nothing_before_its_upload() {
    let charter = "{ name: charter, type: file, nullable: true, label: field.partner.notes, file: { max_mb: 10, types: [pdf] } }";
    let m = partner_with_field(charter).expect("a file field loads");
    let fd = m
        .blueprint("partner")
        .and_then(|b| b.field("charter"))
        .expect("field");
    assert_eq!(fd.ty, FieldType::File);
    assert_eq!(
        fd.file,
        Some(FileDecl {
            max_mb: Some(10),
            types: vec![FileKind::Pdf],
            stamp: None,
            once: false,
            reads: None,
        })
    );
    // Listed as an update field: an upload is an update of the field (ADR 031).
    let upd = "update:\n  fields: [agreement,";
    tutoring_with_all(&[
        (
            PARTNER,
            PARTNER_NOTES,
            &format!("{PARTNER_NOTES}  - {charter}\n"),
        ),
        (PARTNER, upd, "update:\n  fields: [charter, agreement,"),
    ])
    .expect("a file field may be an update field");
    for (field, needle) in [
        (
            "{ name: charter, type: file, nullable: true, label: field.partner.notes }",
            "charter: a file field declares its file types",
        ),
        (
            "{ name: charter, type: file, nullable: true, label: field.partner.notes, file: { types: [] } }",
            "charter: a file field takes at least one file type",
        ),
        (
            "{ name: charter, type: file, nullable: true, label: field.partner.notes, file: { max_mb: 0, types: [pdf] } }",
            "charter: file.max_mb is between 1 and 64",
        ),
        (
            "{ name: charter, type: file, nullable: true, label: field.partner.notes, file: { max_mb: 65, types: [pdf] } }",
            "charter: file.max_mb is between 1 and 64",
        ),
        (
            "{ name: charter, type: file, label: field.partner.notes, file: { types: [pdf] } }",
            "charter: a file field is nullable",
        ),
        (
            "{ name: charter, type: file, nullable: true, label: field.partner.notes, ref: ref_item, file: { types: [pdf] } }",
            "charter: a file field takes no default, ref or rules",
        ),
        (
            "{ name: charter, type: file, nullable: true, label: field.partner.notes, rules: { max_len: 9 }, file: { types: [pdf] } }",
            "charter: a file field takes no default, ref or rules",
        ),
        (
            "{ name: charter, type: text, nullable: true, label: field.partner.notes, file: { types: [pdf] } }",
            "charter: only file fields take a file declaration",
        ),
        // An active type is not in the kernel's list at all.
        (
            "{ name: charter, type: file, nullable: true, label: field.partner.notes, file: { types: [svg] } }",
            "unknown variant `svg`",
        ),
    ] {
        let e = partner_with_field(field).expect_err(needle);
        assert!(
            e.to_string().contains(needle),
            "{e} does not mention {needle}"
        );
    }
    // Not a create field: the record exists before its file.
    let e = tutoring_with_all(&[
        (
            PARTNER,
            PARTNER_NOTES,
            &format!("{PARTNER_NOTES}  - {charter}\n"),
        ),
        (
            PARTNER,
            "create:\n  fields: [kind,",
            "create:\n  fields: [charter, kind,",
        ),
    ])
    .expect_err("a file field in create");
    assert!(
        e.to_string()
            .contains("create: charter is a file, uploaded once the record exists"),
        "{e}"
    );
}

/// A file's upload time is the kernel's alone, one per file, and a command empties file fields only (ADR 031), never
/// one written once.
/// The date read in a file (`file.reads`) goes to a date the record is made with, from a PDF, after real words.
#[test]
fn a_date_read_in_a_file_is_checked_at_load() {
    const CHECK: &str = "packs/tutoring/blueprints/background_check.yaml";
    let made = "a pdf fills in a date its record is made with";
    let word = "at least one word, of three letters or more";
    for (from, to, why) in [
        ("into: issued_on", "into: document", made),
        ("into: issued_on", "into: decided_at", made),
        ("into: issued_on", "into: nonsense", made),
        ("document, issued_on, sworn]\n", "document, sworn]\n", made),
        ("types: [pdf, jpeg, png]", "types: [jpeg, png]", made),
        (
            "after: [délivr, établi le, établie le, issue]",
            "after: []",
            word,
        ),
        (
            "after: [délivr, établi le, établie le, issue]",
            "after: [issue, of]",
            word,
        ),
    ] {
        let e = tutoring_with(CHECK, from, to).expect_err(why).to_string();
        assert!(e.contains(why), "NOT REFUSED {to}: {e}");
    }
}

#[test]
fn a_file_stamp_and_what_a_command_clears_are_checked_at_load() {
    const CHECK: &str = "packs/tutoring/blueprints/background_check.yaml";
    let load = |from: &str, to: &str| {
        tutoring_with(CHECK, from, to)
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    let stamp = "stamp: document_file_at";
    load(stamp, stamp).expect("the pack's own");
    let alone = "a nullable timestamp of this file alone";
    let second = "  - { name: copy_file, type: file, nullable: true, label: field.common.status, file: { types: [pdf], stamp: document_file_at } }\n";
    let update = "update:\n  fields: [document_file]";
    for (from, to, why) in [
        (stamp, "stamp: nonsense", alone),
        (stamp, "stamp: issued_on", alone),
        (stamp, "stamp: decided_at", alone),
        ("indexes:\n", &format!("{second}indexes:\n"), alone),
        (
            update,
            "update:\n  fields: [document_file, document_file_at]",
            alone,
        ),
        (
            "clears_files: [document_file]",
            "clears_files: [document]",
            "a file field that is not internal",
        ),
        (
            "clears_files: [document_file]",
            "clears_files: [nonsense]",
            "a file field that is not internal",
        ),
        // A file written once is never cleared, by any command.
        (
            "stamp: document_file_at, reads",
            "stamp: document_file_at, once: true, reads",
            "clears_files document_file: a file written once is never cleared",
        ),
    ] {
        let e = load(from, to).expect_err(why);
        assert!(e.contains(why), "{to}: {e}");
    }
}

/// A place no one gave and the most there may be (`goes_last`, `at_most`): what a load refuses.
#[test]
fn a_last_place_and_a_most_are_checked_at_load() {
    const MEDIA: &str = "packs/tutoring/blueprints/media_item.yaml";
    let load = |from: &str, to: &str| {
        tutoring_with(MEDIA, from, to)
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    let last = "{ field: sort_order, within: [kind] }";
    let most = "{ when: { kind: background, status: active }, setting: media.backgrounds_max, refused: media_item.too_many_backgrounds }";
    load(last, "{ field: sort_order }").expect("one group");
    let number =
        "type: int, default: 0, label: field.media_item.sort_order, rules: { min: 0, max: 100000 }";
    let when = "kind: background, status: active";
    let (setting, refused) = ("media.backgrounds_max", "media_item.too_many_backgrounds }");
    let everyone = "is not a required text field everyone reads";
    for (from, to, why) in [
        (last, "{ field: nonsense }", "unknown field nonsense"),
        (
            last,
            "{ field: name }",
            "name is not a whole number everyone reads",
        ),
        (
            number,
            &format!("nullable: true, {number}"),
            "sort_order is not a whole number everyone reads",
        ),
        (
            "  attrs:\n    tenant:",
            "  internal: [sort_order]\n  attrs:\n    tenant:",
            "sort_order is not a whole number everyone reads",
        ),
        (
            last,
            "{ field: sort_order, within: [nonsense] }",
            "unknown field nonsense",
        ),
        (last, "{ field: sort_order, within: [mode] }", everyone),
        (
            number,
            "type: int, default: 0, label: field.media_item.sort_order, rules: { min: 0 }",
            "declares no min and max",
        ),
        (
            number,
            "type: int, label: field.media_item.sort_order, rules: { min: 0, max: 100000 }",
            "has no default",
        ),
        (
            last,
            "{ field: sort_order }\n  - { field: sort_order, within: [kind] }",
            "sort_order is placed twice",
        ),
        (
            "label: field.media_item.kind,",
            "default: background, label: field.media_item.kind,",
            "within: kind has a default",
        ),
        (
            "goes_last:\n",
            "form_rules:\n  - { id: a, fields: [sort_order], required: \"true\" }\ngoes_last:\n",
            "sort_order is in the form rule a",
        ),
        (most, &most.replace(when, ""), "names no field"),
        (
            most,
            &most.replace(when, "nonsense: x"),
            "unknown field nonsense",
        ),
        (most, &most.replace(when, "mode: remote"), everyone),
        (
            most,
            &most.replace(when, "kind: sound"),
            "sound is no value kind may hold",
        ),
        (
            most,
            &most.replace(when, "name: Sky"),
            "Sky is no value name may hold",
        ),
        (
            most,
            &most.replace(when, "status: gone"),
            "gone is no value status may hold",
        ),
        (
            most,
            &most.replace(setting, "media.nonsense"),
            "undeclared key media.nonsense",
        ),
        (
            most,
            &most.replace(setting, "site.department_table"),
            "site.department_table is not an int key of the tenant",
        ),
        (
            most,
            // A site may hold its own number of this one, which nothing would read.
            &most.replace(setting, "series.retro_edit_days"),
            "series.retro_edit_days is not an int key of the tenant",
        ),
        (
            most,
            &most.replace(refused, "media_item.nonsense }"),
            "is not a declared 409 reason",
        ),
        (
            most,
            &most.replace(refused, "media_item.url }"),
            "is not a declared 409 reason",
        ),
    ] {
        let e = load(from, to).expect_err(&format!("{to} {why}"));
        assert!(e.contains(why), "{to}: {e}");
    }
}

/// Form rules (ADR 033): what a load refuses. Each case is one rule put in place of a good one.
#[test]
fn form_rules_are_checked_at_load() {
    const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
    let load = |rules: &str| {
        let to = format!("form_rules:\n{rules}relations:\n");
        tutoring_with(PERSON, "relations:\n", &to)
    };
    let good = "  - { id: a, fields: [support_kind], visible: \"record.kind == 'learner'\" }\n";
    let m = load(good).expect("a good rule loads");
    let rules = &m.blueprint("individual").unwrap().form_rules;
    let form = &crate::form_rules::resolve(rules, &Default::default()).unwrap()["support_kind"];
    assert_eq!(form.visible.as_deref(), Some("record.kind == 'learner'"));
    assert_eq!(form.when_hidden, crate::form_rules::WhenHidden::Clear);

    load(&good.replace(
        "record.kind ==",
        "related.manager != null && record.kind ==",
    ))
    .expect("a related record compared with null");

    let long = format!("record.kind == 'learner'{}", " ".repeat(500));
    let rule =
        |id: &str, f: &str, rest: &str| format!("  - {{ id: {id}, fields: [{f}], {rest} }}\n");
    let shown = |cel: &str| rule("a", "support_kind", &format!("visible: \"{cel}\""));
    let many: String = (0..101)
        .map(|i| rule(&format!("r{i}"), "city", "required: \"true\""))
        .collect();
    let cases: Vec<(String, &str)> = vec![
        (shown("record.nonsense == 1"), "nonsense"),
        (
            shown("record.kind == 'pupil'"),
            "pupil is not a value of kind",
        ),
        (
            shown("record.programme_id == 'x'"),
            "programme_id holds an id",
        ),
        (
            shown("related.manager.last_name == 'x'"),
            "a label, not a code",
        ),
        (
            shown("related.manager.email == null"),
            "reads internal field manager.email",
        ),
        (
            shown("related.manager == related.manager"),
            "reads manager whole",
        ),
        (
            shown("related.site_memberships_seen.size() > 0"),
            "site_memberships_seen",
        ),
        (shown("record.modes.exists(m, m == 'remote')"), "are usable"),
        (
            shown("[related.manager.last_name] == ['X']"),
            "a list holds literals only",
        ),
        (shown("record == null"), "reads record whole"),
        (shown("record.kind.startsWith('l')"), "are usable"),
        (shown("(record.hours_target + 1) > 2"), "a comparison takes"),
        (
            shown("(record.kind == 'learner' && true) == false"),
            "a comparison takes",
        ),
        (
            shown("size(record.kind) > 1"),
            "counts a list field or a list setting only",
        ),
        (
            shown("record.notes == null"),
            "follows internal field notes",
        ),
        (shown("actor == 'x'"), "actor"),
        (shown(&long), "longer than 500"),
        (shown("record.support_kind == null"), "depends on itself"),
        (
            shown("record.locale == null")
                + &rule("b", "locale", "visible: \"record.support_kind == null\""),
            "depends on itself",
        ),
        (
            rule("a", "nonsense", "required: \"true\""),
            "not a field a form asks",
        ),
        (
            rule("a", "id", "required: \"true\""),
            "not a field a form asks",
        ),
        (
            rule("a", "last_name", "visible: \"true\""),
            "always required",
        ),
        (
            rule("a", "city", "when_hidden: keep"),
            "names a field and one of",
        ),
        (
            rule("a", "city", "required: \"true\", when_hidden: keep"),
            "goes with visible",
        ),
        (good.repeat(2), "declared twice"),
        (rule("A b", "city", "required: \"true\""), "an id is"),
        (many, "more than 100 rules"),
        (
            rule("a", "city", "required: \"true\"") + &rule("b", "city", "required: \"false\""),
            "both apply",
        ),
        (
            rule("a", "locale", "visible: \"true\", when_hidden: keep")
                + &rule("b", "locale", "visible: \"true\", when_hidden: refuse"),
            "says the same when_hidden",
        ),
        (
            rule(
                "a",
                "locale",
                "applies_when: { platform: mobile }, required: \"true\"",
            ),
            "the client's word",
        ),
        (
            rule(
                "a",
                "locale",
                "applies_when: { audience: [nobody] }, required: \"true\"",
            ),
            "is not a role declared",
        ),
        (
            rule(
                "a",
                "locale",
                "applies_when: { audience: [tutor] }, visible: \"false\"",
            ),
            "hidden by role",
        ),
        (
            rule("a", "notes", "visible: \"record.first_name != 'x'\""),
            "a self edit of first_name would clear notes",
        ),
    ];
    for (rules, needle) in cases {
        let e = load(&rules).expect_err(&format!("FORM LOAD: no refusal: {needle}"));
        assert!(
            e.to_string().contains(needle),
            "{e} does not mention {needle}"
        );
    }
}

/// Form rules (ADR 033) that read a tenant's settings: which keys a form may be told, and under which names.
#[test]
fn form_rules_read_only_settings_a_form_may_know() {
    const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
    const REGISTRY: &str = "packs/core/config-registry.yaml";
    const LABEL: &str = "    label: config.report.section_due_days\n";
    const CANCEL: &str = "        required_when: \"inputs.reason == 'other'\"\n        label: input.occurrence.cancel.detail\n";
    const OCCURRENCE: &str = "packs/tutoring/blueprints/occurrence.yaml";
    let rule = |id: &str, settings: &str, cel: &str| {
        format!(
            "  - {{ id: {id}, fields: [city], settings: {{ {settings} }}, required: \"{cel}\" }}\n"
        )
    };
    let load = |rules: &str, more: &[(&str, &str, &str)]| {
        let to = format!("\nform_rules:\n{rules}relations:\n");
        let mut edits = vec![(PERSON, "\nrelations:\n", to.as_str())];
        edits.extend(more);
        tutoring_with_all(&edits)
    };
    const DAYS: &str = "days: report.section_due_days";
    const OVER: &str = "record.engagement_months > settings.days";
    load(&rule("a", DAYS, OVER), &[]).expect("a tenant's number is read");
    load(
        &rule(
            "a",
            "kinds: report.section_roles",
            "record.kind in settings.kinds",
        ),
        &[],
    )
    .expect("a tenant's list is read");
    let kinds = "kinds: report.section_roles";
    load(&rule("a", kinds, "size(settings.kinds) == 0"), &[]).expect("a tenant's list is counted");
    let twice = format!(
        "        label: input.occurrence.cancel.detail\n    form_rules:\n      - {{ id: a, fields: [detail], settings: {{ {DAYS} }}, required: \"settings.{{}} > 1\" }}\n"
    );
    let input = twice.replace("{}", "days");
    load("", &[(OCCURRENCE, CANCEL, &input)]).expect("a rule of an input reads a setting");
    let unread = twice.replace("{}", "other");
    let targeted = format!("    targets: [mode]\n{LABEL}");
    for (rules, more, needle) in [
        (
            rule("a", "days: no.such_key", OVER),
            vec![],
            "no declared key",
        ),
        (
            rule("a", DAYS, OVER),
            vec![(
                REGISTRY,
                LABEL,
                "    secret: true\n    label: config.report.section_due_days\n",
            )],
            "is secret",
        ),
        (
            rule("a", "days: forms.rules_max", OVER),
            vec![],
            "forms.rules_max is not one value a tenant sets",
        ),
        (
            rule("a", "days: series.retro_edit_days", OVER),
            vec![],
            "series.retro_edit_days is not one value a tenant sets",
        ),
        (
            rule("a", DAYS, OVER),
            vec![(REGISTRY, LABEL, targeted.as_str())],
            "report.section_due_days is not one value a tenant sets",
        ),
        (
            rule(
                "a",
                "days: tenant.time_zone",
                "record.city == settings.days",
            ),
            vec![],
            "is no int, bool, text or text_list",
        ),
        (
            rule("a", DAYS, OVER) + &rule("b", "days: matching.group_size_min", OVER),
            vec![],
            "names two keys",
        ),
        (
            rule("a", DAYS, "record.kind == 'learner'"),
            vec![],
            "read by no condition",
        ),
        (rule("a", "", OVER), vec![], "days"),
        (
            rule(
                "a",
                "source: legacy.source_name",
                "size(settings.source) == 0",
            ),
            vec![],
            "size() counts a list field or a list setting only",
        ),
        (
            rule("a", DAYS, "settings == null || settings.days > 1"),
            vec![],
            "reads settings whole",
        ),
        (
            String::new(),
            vec![(OCCURRENCE, CANCEL, unread.as_str())],
            "read by no condition",
        ),
    ] {
        let e = load(&rules, &more).expect_err(&format!("FORM SETTING LOAD: no refusal: {needle}"));
        assert!(
            e.to_string().contains(needle),
            "{e} does not mention {needle}"
        );
    }
}

/// Form rules (ADR 033): refusals that need another blueprint text than the pack's own.
#[test]
fn form_rules_follow_what_the_blueprint_says() {
    const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
    const SESSION: &str = "packs/tutoring/blueprints/occurrence.yaml";
    const FEEDBACK: &str = "packs/tutoring/blueprints/session_feedback.yaml";
    let rule = |field: &str, cel: &str| {
        format!("form_rules:\n  - {{ id: a, fields: [{field}], visible: \"{cel}\" }}\nrelations:\n")
    };
    let course = rule("support_kind", "related.course != null")
        + "  course: { entity: programme, on: programme_id }\n";
    let session = rule("message_to_provider", "related.occurrence != null");
    let programme = rule("programme_id", "record.kind == 'learner'");
    let mode = rule("delivery_mode", "record.title != 'x'");
    let shared = rule(
        "share_phone",
        "record.kind == 'learner'\", when_hidden: \"clear",
    );
    let load = |path: &str, rules: &str, from: &str, to: &str| {
        tutoring_with_all(&[
            (path, "\nrelations:\n", &format!("\n{rules}")),
            (path, from, to),
        ])
    };
    load(PERSON, &course, "", "").expect("the programme is no internal field");
    load(PERSON, &programme, "", "").expect("the programme changes by an update");
    for (path, rules, from, to, needle) in [
        // The refusal would tell what the caller cannot see.
        (
            FEEDBACK,
            &session,
            "",
            "",
            "relation occurrence is not a single record",
        ),
        // Whether the relation finds a record tells whether the field it follows is set.
        (
            PERSON,
            &course,
            "internal: [email,",
            "internal: [programme_id, email,",
            "follows internal field programme_id",
        ),
        (SESSION, &mode, "", "", "delivery_mode is fixed at creation"),
        (
            PERSON,
            &programme,
            "support_kind, programme_id, time_zone]\n# The onboarding step dates",
            "support_kind, time_zone]\n# The onboarding step dates",
            "programme_id never changes after creation",
        ),
        (
            PERSON,
            &shared,
            "",
            "",
            "share_phone is its own person's to change",
        ),
    ] {
        let e = load(path, rules, from, to).expect_err(&format!("FORM LOAD: no refusal: {needle}"));
        assert!(
            e.to_string().contains(needle),
            "{e} does not mention {needle}"
        );
    }
}

/// A write that clears a field also decides the fields that follow the cleared one: field masks count on it.
#[test]
fn a_write_touches_what_follows_a_cleared_field() {
    use crate::form_rules::{FormRule, touched};
    let rules = |policy: &str| -> Vec<FormRule> {
        serde_yaml_ng::from_str(&format!(
            "- {{ id: a, fields: [b], visible: \"record.a == 1\", when_hidden: {policy} }}\n\
             - {{ id: b, fields: [c], required: \"record.b == 1\" }}\n\
             - {{ id: c, fields: [d], required: \"record.x == 1\" }}\n"
        ))
        .unwrap()
    };
    let of = |policy| {
        let t = touched(&rules(policy), &Default::default(), &["a"].into());
        t.into_iter().collect::<Vec<_>>()
    };
    assert_eq!(
        of("clear"),
        ["b", "c"],
        "FORM TOUCHED: the chain is counted"
    );
    assert_eq!(of("keep"), ["b"], "a kept value does not change");
}

/// A file comes by its own upload, never by a record write (ADR 031): a rule on it could only clear or ask for what
/// a write cannot hold. A rule may follow whether one is there.
#[test]
fn a_form_rule_covers_no_file_field() {
    let load = |rule: &str| {
        let field = "{ name: rule_scan, type: file, nullable: true, label: field.partner.notes, file: { types: [pdf] } }";
        tutoring_with_all(&[
            (
                PARTNER,
                PARTNER_NOTES,
                &format!("{PARTNER_NOTES}  - {field}\n"),
            ),
            (
                PARTNER,
                "\nrelations:",
                &format!("\nform_rules:\n  - {{ id: a, {rule} }}\nrelations:"),
            ),
        ])
    };
    for rule in [
        "fields: [rule_scan], visible: \"record.notes != null\"",
        "fields: [rule_scan], required: \"true\"",
    ] {
        let e = load(rule).expect_err(&format!("FORM LOAD FILE: {rule}"));
        assert!(
            e.to_string()
                .contains("rule_scan is not a field a form asks"),
            "FORM LOAD FILE: {e}"
        );
    }
    load("fields: [notes], visible: \"record.rule_scan != null\"").expect("follows a file");
    for cel in [
        "record.rule_scan.name == 'x.pdf'",
        "record.rule_scan.nope == 1",
        "record.rule_scan == true",
        "record.rule_scan > 3",
        "record.rule_scan in ['x']",
        "record.rule_scan",
        "record.rule_scan == record.notes",
    ] {
        let e = load(&format!("fields: [notes], visible: \"{cel}\""))
            .expect_err(&format!("FORM LOAD FILE READ: {cel}"));
        assert!(
            e.to_string().contains("rule_scan is a file"),
            "FORM LOAD FILE READ: {e}"
        );
    }
}
const INDIVIDUAL: &str = "packs/tutoring/blueprints/individual.yaml";

/// A command that moves no state (k-command-no-lifecycle): only a module's, on a blueprint without a lifecycle,
/// writing its fields or `set`. The person's onboarding step dates are written only through it (ADR 032).
#[test]
fn a_command_without_a_state_is_a_modules_on_a_blueprint_without_a_lifecycle() {
    let m = tutoring();
    let b = m.blueprint("individual").expect("individual");
    let step = &b.commands["onboarding_step"];
    assert_eq!((step.to.as_deref(), step.from.len()), (None, 0));
    assert!(step.module_only);
    // The step dates are the command's, never a generic create's or update's.
    let generic = |l: Option<&Vec<String>>| {
        l.into_iter()
            .flatten()
            .any(|f| f.ends_with("_on") && step.fields.contains(f))
    };
    assert!(
        !generic(b.create.as_ref().and_then(|c| c.fields.as_ref())),
        "a step date is a create field"
    );
    assert!(
        !generic(b.update.as_ref().and_then(|u| u.fields.as_ref())),
        "a step date is an update field"
    );

    let cmd = "    module_only: true\n";
    refused(
        INDIVIDUAL,
        cmd,
        "",
        "command onboarding_step: a command without `to` is module_only",
    );
    let from = "    by: [user]\n    module_only: true\n";
    refused(
        INDIVIDUAL,
        from,
        "    by: [user]\n    from: [active]\n    module_only: true\n",
        "command onboarding_step: `from` needs `to`",
    );
    let fields = "    fields: [info_meeting_on, rules_accepted_on, record_validated_on, contract_signed_on, certificate_on]\n";
    refused(
        INDIVIDUAL,
        fields,
        "",
        "command onboarding_step: a command without `to` writes `fields` or `set`",
    );
    refused(
        INDIVIDUAL,
        "    by: [user]\n    module_only",
        "    by: []\n    module_only",
        "command onboarding_step: no cause",
    );
    // A blueprint with a lifecycle moves a state with every command.
    refused(
        "packs/tutoring/blueprints/availability.yaml",
        "from: [active], to: archived, by: [user] }",
        "from: [active], to: archived, by: [user] }\n  stamp: { label: command.availability.archive, by: [user], module_only: true, fields: [kind] }",
        "command stamp: on a blueprint with a lifecycle, a command gives `from` and `to`",
    );
}

/// f-app-language: `member_of` names a `text_list` key, on a `text` key, and the declared default is one of the
/// list while the list is set.
#[test]
fn member_of_names_a_text_list_and_the_default_is_a_member() {
    const REG: &str = "packs/core/config-registry.yaml";
    refused(
        REG,
        "    member_of: tenant.languages\n",
        "    member_of: tenant.default_language\n",
        "member_of names a text_list key, on a text key",
    );
    refused(
        REG,
        "    member_of: tenant.languages\n",
        "    member_of: tenant.no_such_key\n",
        "member_of names a text_list key, on a text key",
    );
    refused(
        REG,
        "  - key: tenant.languages\n    owner: kernel\n    type: text_list\n    default: []\n",
        "  - key: tenant.languages\n    owner: kernel\n    type: text_list\n    default: [fr]\n",
        "tenant.default_language: \"en\" is not one of tenant.languages",
    );
    refused(
        REG,
        "    member_of: tenant.languages\n    scopes: [platform, pack, tenant]\n",
        "    member_of: tenant.languages\n    scopes: [platform, pack, tenant, org_unit]\n",
        "tenant.default_language: member_of is for keys an org unit does not set",
    );
}

/// RULE-SES-036: `below` names another `int` key of the same unit and scopes, none set by an org unit, and the
/// defaults keep the key strictly below it (a second reminder goes after the first).
#[test]
fn below_names_an_int_key_of_the_same_unit_and_the_defaults_keep_the_order() {
    const REG: &str = "packs/core/config-registry.yaml";
    const BELOW: &str = "    below: reminder.signup_first_minutes\n";
    refused(
        REG,
        BELOW,
        "    below: reminder.no_such_key\n",
        "reminder.signup_second_minutes: below names another int key",
    );
    refused(
        REG,
        BELOW,
        "    below: reminder.signup_second_minutes\n",
        "reminder.signup_second_minutes: below names another int key",
    );
    refused(
        REG,
        BELOW,
        "    below: tenant.default_language\n",
        "reminder.signup_second_minutes: below names an int key of the same unit, on an int key",
    );
    refused(
        REG,
        BELOW,
        "    below: series.max_occurrences\n",
        "reminder.signup_second_minutes: below names an int key of the same unit, on an int key",
    );
    // other scopes than the first's, then both set by an org unit: the kernel would never check them there
    const SCOPED: &str = "    scopes: [platform, pack, tenant]\n";
    const UNIT: &str = "    scopes: [platform, pack, tenant, org_unit]\n";
    let second = |s: &str| format!("    below: reminder.signup_first_minutes\n{s}");
    let first = |s: &str| {
        format!(
            "    max: 20160\n{s}    consumers: [kernel]\n    label: config.reminder.signup_first_minutes"
        )
    };
    let scopes = "reminder.signup_second_minutes: below is for two keys of the same scopes, none set by an org unit";
    refused(REG, &second(SCOPED), &second(UNIT), scopes);
    let e = tutoring_with_all(&[
        (REG, &second(SCOPED), &second(UNIT)),
        (REG, &first(SCOPED), &first(UNIT)),
    ])
    .expect_err("no refusal: both keys set by an org unit");
    assert!(
        e.to_string().contains(scopes),
        "{e} does not mention {scopes}"
    );
    // the defaults in the wrong order: the second reminder would go before the first
    refused(
        REG,
        "    unit: minutes\n    default: 60\n    min: 5\n    max: 1440\n    below:",
        "    unit: minutes\n    default: 1440\n    min: 5\n    max: 1440\n    below:",
        "reminder.signup_second_minutes: 1440 is not below reminder.signup_first_minutes (1440)",
    );
}

/// G-PCL-30: a duration says its unit. Only an `int` key declares one, and a key named for a unit declares that one:
/// a missing or a different unit is refused at load.
#[test]
fn a_duration_key_declares_the_unit_its_name_says() {
    const REG: &str = "packs/core/config-registry.yaml";
    const JUSTIFY: &str = "  - key: occurrence.justify_window_minutes\n    owner: mod-occurrences\n    type: int\n    unit: minutes\n";
    refused(
        REG,
        JUSTIFY,
        "  - key: occurrence.justify_window_minutes\n    owner: mod-occurrences\n    type: int\n",
        "occurrence.justify_window_minutes: config.unit_missing: a key named for minutes declares `unit: minutes`",
    );
    refused(
        REG,
        JUSTIFY,
        "  - key: occurrence.justify_window_minutes\n    owner: mod-occurrences\n    type: int\n    unit: hours\n",
        "occurrence.justify_window_minutes: config.unit_missing: a key named for minutes declares `unit: minutes`",
    );
    refused(
        REG,
        "    member_of: tenant.languages\n",
        "    member_of: tenant.languages\n    unit: days\n",
        "tenant.default_language: config.unit_not_int: a unit is for an int key",
    );
    // a name may end in `.hours` as well as `_hours` (rev9 #258)
    refused(
        REG,
        "  - key: video.rating.hours\n    owner: mod-occurrences\n    type: int\n    unit: hours\n",
        "  - key: video.rating.hours\n    owner: mod-occurrences\n    type: int\n",
        "video.rating.hours: config.unit_missing: a key named for hours declares `unit: hours`",
    );
}

/// Form rules on a command's inputs (ADR 033): what a load refuses, besides what it refuses on a field.
#[test]
fn form_rules_of_a_command_are_checked_at_load() {
    const OCCURRENCE: &str = "packs/tutoring/blueprints/occurrence.yaml";
    const LABEL: &str = "        label: input.occurrence.cancel.detail\n";
    let load = |rule: &str, detail: &str| {
        let from = format!("        required_when: \"inputs.reason == 'other'\"\n{LABEL}");
        let to = format!("{detail}{LABEL}    form_rules:\n      - {{ id: a, {rule} }}\n");
        tutoring_with(OCCURRENCE, &from, &to)
    };
    let on = |cel: &str| format!("fields: [detail], visible: \"{cel}\"");
    load(
        &on("inputs.reason == 'other' && record.status == 'planned'"),
        "",
    )
    .expect("a good rule loads");
    for (rule, detail, needle) in [
        (on("inputs.nothing == 'x'"), "", "nothing"),
        (on("inputs == null"), "", "reads inputs whole"),
        (
            on("inputs.reason == 'weather'"),
            "",
            "weather is not a value of reason",
        ),
        (on("inputs.detail == 'x'"), "", "depends on itself"),
        (on("record.status == 'x'"), "", "x is not a value of status"),
        (
            "fields: [other], required: \"true\"".into(),
            "",
            "no input of the command",
        ),
        (
            "fields: [detail], read_only: \"true\"".into(),
            "",
            "one of visible, required",
        ),
        (on("true") + ", read_only: \"true\"", "", "never read-only"),
        (on("true") + ", when_hidden: keep", "", "nothing is stored"),
        (on("true"), "        required: true\n", "say it in a rule"),
        (
            on("true") + ", applies_when: { platform: mobile }",
            "",
            "the client's word",
        ),
    ] {
        let e = load(&rule, detail).expect_err(&format!("FORM INPUT LOAD: no refusal: {needle}"));
        assert!(
            e.to_string().contains(needle),
            "{e} does not mention {needle}"
        );
    }
    // An internal field decides no input: the form would tell what it holds.
    const SECTION: &str = "packs/tutoring/blueprints/report_section.yaml";
    const PAIR: &str = "packs/tutoring/blueprints/engagement.yaml";
    // A rule stands instead of the input's own condition.
    const SAID: &str = ", required_when: \"inputs.reason == 'other'\"";
    let person = "\nrelations:\n  person: { entity: individual, on: provider_id }\n";
    for (path, at, cel, ok, needle) in [
        (
            SECTION,
            "  send_back:\n",
            "record.summary == null",
            "record.occurrence_id != null",
            "reads internal field summary",
        ),
        (
            PAIR,
            "  end_pair:\n",
            "related.person.notes == null",
            "related.person.status == 'active'",
            "reads internal field person.notes",
        ),
    ] {
        let load = |cel: &str| {
            let rule = format!("{at}    form_rules:\n      - {{ id: a, {} }}\n", on(cel));
            tutoring_with_all(&[
                (SECTION, SAID, ""),
                (
                    PAIR,
                    "        required_when: \"inputs.end_kind == 'other'\"\n",
                    "",
                ),
                (path, at, &rule),
                (PAIR, "\nrelations:\n", person),
            ])
        };
        load(ok).expect("no internal field");
        let e = load(cel).expect_err(&format!("FORM INPUT LOAD: no refusal: {needle}"));
        assert!(
            e.to_string().contains(needle),
            "{e} does not mention {needle}"
        );
    }
}

/// G-PCW-18: a related set names only what a filter may ask of the reader's child rows: plain filterable fields,
/// never internal (which rows match would tell what they hold), never a reference; its link and `where` are checked
/// as a count's.
#[test]
fn a_related_set_names_plain_visible_fields_only() {
    const OU: &str = "packs/tutoring/blueprints/org_unit.yaml";
    let at = "  sort: [name, ";
    let set = |fields: &str| {
        format!(
            "  related:\n    - {{ name: people, entity: individual, by: site_id, fields: [{fields}] }}\n{at}"
        )
    };
    tutoring_with(OU, at, &set("kind, status")).expect("plain filterable fields load");
    for (fields, why) in [
        ("kind, city", "field city: internal on individual"),
        (
            "managed_by",
            "field managed_by: not a filterable plain field of individual",
        ),
        (
            "first_name",
            "field first_name: not a filterable plain field of individual",
        ),
    ] {
        refused(OU, at, &set(fields), why);
    }
    refused(OU, at, &set(""), "list.related people: names no field");
    let by = format!(
        "  related:\n    - {{ name: people, entity: individual, by: managed_by, fields: [kind] }}\n{at}"
    );
    refused(
        OU,
        at,
        &by,
        "list.related people: by managed_by: not a ref to org_unit",
    );
    let wh = format!(
        "  related:\n    - {{ name: people, entity: individual, by: site_id, where: {{ kind: [dragon] }}, fields: [kind] }}\n{at}"
    );
    refused(OU, at, &wh, "list.related people: where kind:");
}

/// k-search-related: a list searches its related rows by what their own list searches, and by nothing else. An entity some
/// read as a summary only does not, or their search would be refused whole.
#[test]
fn a_search_through_a_related_set_names_what_its_own_list_searches() {
    const SESSION: &str = "packs/tutoring/blueprints/occurrence.yaml";
    const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
    let at = "guests.last_name]";
    for (path, why) in [
        (
            "guests.phone",
            "phone is not in the list.search of event_guest",
        ),
        (
            "guests.first_name.x",
            "first_name.x is not in the list.search",
        ),
        (
            "participants.note",
            "note is not in the list.search of participation",
        ),
        ("nobody.first_name", "no list.related nobody"),
    ] {
        let to = format!("guests.last_name, {path}]");
        refused(SESSION, at, &to, &format!("list.search {path}: {why}"));
    }
    let search = "  search: [first_name, last_name";
    let to = format!("{search}, availability.weekday");
    refused(
        PERSON,
        search,
        &to,
        "some read this entity as a summary only",
    );
}

/// The roles a session names its people by are options of the participation's `role`: each has its words in both
/// languages (the load asks a label of every option).
#[test]
fn every_role_on_a_session_has_its_words() {
    let m = tutoring();
    let session = m.blueprint("occurrence").unwrap();
    let organisers = &session.conflicts.as_ref().unwrap().roster;
    let named = session
        .participants
        .keys()
        .chain(&organisers.as_ref().unwrap().values);
    let role = m.blueprint("participation").unwrap().field("role").unwrap();
    for r in named {
        assert!(
            role.rules.options.contains(r),
            "a role on a session prints as its code: {r}"
        );
    }
}
/// `self_update.module_fields` (ADR 032): a field the person changes themself through a module-only command alone. It
/// is in such a command's fields and in no create, update, edge or plain self-edit list, under the same limits as
/// `fields` (not an access attribute's field, not internal outside `self_view`); no other person view takes it.
#[test]
fn a_self_update_module_field_is_a_module_only_commands_alone() {
    const IND: &str = "packs/tutoring/blueprints/individual.yaml";
    const SU: &str = "self_update:\n    by: actor\n    fields: [first_name, last_name, phone, time_zone, share_phone, share_email, situation_id, sector_id, employer_id, employer_other, establishment_id, establishment_other, curriculum_id, establishment_department, address_line, postal_code, city, birth_date]\n    module_fields: [rules_accepted_on, contract_signed_on]\n    until: { set: record_validated_on, fields: [situation_id, sector_id, employer_id, employer_other, establishment_id, establishment_other, curriculum_id, establishment_department, address_line, postal_code, city, birth_date], open: person.own_answers }";
    const CMD: &str = "    fields: [info_meeting_on, rules_accepted_on, record_validated_on, contract_signed_on, certificate_on]";
    const CREATE: &str = "  fields: [site_id, first_name, last_name, kind, actor_id, status,";
    const UPDATE: &str = "  fields: [site_id, first_name, last_name, kind, status, actor_id,";
    let su = |m: &str| {
        format!(
            "self_update: {{ by: actor, fields: [first_name, last_name, phone, time_zone, share_phone, share_email], module_fields: [{m}] }}"
        )
    };
    let cmd = |x: &str| CMD.replace("certificate_on]", &format!("certificate_on, {x}]"));
    let (phone, nope, actor, notes) = (su("phone"), su("nope"), su("actor_id"), su("notes"));
    let (cmd_phone, cmd_actor, cmd_notes) = (cmd("phone"), cmd("actor_id"), cmd("notes"));
    let in_create = CREATE.replace("[site_id,", "[rules_accepted_on, site_id,");
    let in_update = UPDATE.replace("[site_id,", "[rules_accepted_on, site_id,");
    let plain_too = SU.replace(
        "birth_date]\n    module",
        "birth_date, rules_accepted_on]\n    module",
    );
    let also = "self_update: module field rules_accepted_on is also set through the edge";
    type Edits<'a> = Vec<(&'a str, &'a str, &'a str)>;
    let cases: [(Edits, &str); 8] = [
        (
            vec![(IND, SU, &nope)],
            "self_update: module field nope is not a field a module-only command sets",
        ),
        (
            vec![(IND, SU, &phone)],
            "self_update: module field phone is not a field a module-only command sets",
        ),
        (
            vec![(IND, CMD, &cmd_phone), (IND, SU, &phone)],
            "self_update: module field phone is also set through the edge",
        ),
        (vec![(IND, CREATE, &in_create)], also),
        (vec![(IND, UPDATE, &in_update)], also),
        (
            vec![(IND, SU, &plain_too)],
            "self_update: rules_accepted_on is not a field a plain update sets",
        ),
        (
            vec![
                (IND, CMD, &cmd_actor),
                (IND, "kind, actor_id, status,", "kind, status,"),
                (
                    IND,
                    "kind, status, actor_id, gender,",
                    "kind, status, gender,",
                ),
                (IND, SU, &actor),
            ],
            "self_update: actor_id is an access attribute's field",
        ),
        (
            vec![
                (IND, CMD, &cmd_notes),
                (
                    IND,
                    "hours_target, notes, level_id",
                    "hours_target, level_id",
                ),
                (IND, SU, &notes),
            ],
            "self_update: notes is internal and not in self_view for the same person",
        ),
    ];
    // On a blueprint with a lifecycle an ordinary command may write the field too: learner's assign_group sets
    // group_id, so a module field group_id would be set through the generic command route.
    const LRN: &str = "packs/tutoring/blueprints/learner.yaml";
    const ROSTER: &str = "packs/tutoring/modules/roster.yaml";
    const INTERNAL: &str = "  internal: [email, birth_date, notes]\n";
    const REACTIVATE: &str = "  reactivate:\n";
    let lrn_su = format!(
        "{INTERNAL}  self_update: {{ by: person, fields: [first_name], module_fields: [group_id] }}\n"
    );
    let lrn_cmd = format!(
        "  set_group:\n    label: command.learner.assign_group\n    from: [active]\n    to: active\n    by: [user]\n    module_only: true\n    fields: [group_id]\n{REACTIVATE}"
    );
    // An ordinary command's `set` writes the field too, with the pack author's value.
    const ASSIGN: &str = "    by: [user]\n    fields: [group_id]\n";
    let lrn_cases: [(Edits, &str); 3] = [
        (
            vec![
                (LRN, INTERNAL, &lrn_su),
                (LRN, REACTIVATE, &lrn_cmd),
                (
                    ROSTER,
                    "learner.assign_group,",
                    "learner.assign_group, learner.set_group,",
                ),
            ],
            "self_update: module field group_id is also set by an ordinary command",
        ),
        (
            vec![(LRN, INTERNAL, &lrn_su)],
            "self_update: module field group_id is not a field a module-only command sets",
        ),
        (
            vec![
                (LRN, INTERNAL, &lrn_su),
                (LRN, REACTIVATE, &lrn_cmd),
                (
                    LRN,
                    ASSIGN,
                    "    by: [user]\n    set: { group_id: \"null\" }\n",
                ),
                (
                    ROSTER,
                    "learner.assign_group,",
                    "learner.assign_group, learner.set_group,",
                ),
            ],
            "self_update: module field group_id is also set by an ordinary command's `set`",
        ),
    ];
    for (edits, needle) in cases.into_iter().chain(lrn_cases) {
        match tutoring_with_all(&edits) {
            Ok(_) => panic!("module field case {needle} loads"),
            Err(e) => assert!(
                e.to_string().contains(needle),
                "module field case: {e} does not mention {needle}"
            ),
        }
    }
    let sv = "self_view: { by: actor, fields: [email, phone, address_line, postal_code, city, birth_date, gender, second_contact_name, second_contact_link, second_contact_email, second_contact_phone, time_zone, email_proven_at, phone_proven_at] }";
    let with = sv.replace("] }", "], module_fields: [email] }");
    let e = tutoring_with_all(&[(IND, sv, &with)]).expect_err("a self_view with module_fields");
    assert!(
        e.to_string()
            .contains("self_view: module_fields and until are for self_update only"),
        "{e}"
    );
    // `until` (k-onboarding-own-answers) closes a grant: a view has none.
    let with = sv.replace(
        "] }",
        "], until: { set: record_validated_on, fields: [email] } }",
    );
    let e = tutoring_with_all(&[(IND, sv, &with)]).expect_err("a self_view with until");
    assert!(
        e.to_string()
            .contains("self_view: module_fields and until are for self_update only"),
        "a self_view with until: {e}"
    );
    tutoring_with_all(&[]).expect("the pack, with its module field, loads");
}

/// A calling code or a prefix written another way would refuse every SMS, later and to everyone: refused when set.
#[test]
fn a_number_setting_has_its_format() {
    let m = tutoring();
    let takes = |key: &str, v: serde_json::Value| {
        let d = m.registry.iter().find(|d| d.key == key).expect(key);
        d.accepts(&v)
    };
    for (v, ok) in [("33", true), ("", true), ("+33", false), ("0033", false)] {
        assert_eq!(takes("sms.country_code", v.into()), ok, "{v}");
    }
    assert!(takes(
        "sms.allowed_prefixes",
        serde_json::json!(["+336", "+44"])
    ));
    for bad in ["336", "+", "", "+33 6", "06"] {
        assert!(
            !takes("sms.allowed_prefixes", serde_json::json!(["+336", bad])),
            "A PREFIX THAT MATCHES NO NUMBER WAS TAKEN: {bad:?}"
        );
    }
}

/// A field stamped from a setting (`create.from_settings`) may hold a closed list: exactly the values the setting allows.
#[test]
fn a_stamped_field_holds_what_its_setting_allows() {
    const FEEDBACK: &str = "packs/tutoring/blueprints/session_feedback.yaml";
    const OPTIONS: &str = "label: field.session_feedback.form, rules: { options: [full, short] }";
    let form = tutoring().blueprint("session_feedback").unwrap();
    let stamps = &form.create.as_ref().unwrap().from_settings;
    assert_eq!(stamps["form"], "feedback.form");
    for (from, to) in [
        (
            OPTIONS,
            "label: field.session_feedback.form, rules: { options: [full] }",
        ),
        (
            OPTIONS,
            "label: field.session_feedback.form, rules: { max_len: 9 }",
        ),
        ("{ form: feedback.form }", "{ form: tenant.week_starts_on }"),
        (
            "{ form: feedback.form }",
            "{ form: report.period_batch_max }",
        ),
    ] {
        refused(
            FEEDBACK,
            from,
            to,
            "create.from_settings form: a nullable text field",
        );
    }
}

/// A step's `address` belongs to the one person its record names: no set of people, no guardian, and nobody through an
/// address the record keeps internal.
#[test]
fn a_records_own_address_reaches_its_one_person() {
    let step = |entity: &str, more: &str| {
        format!(
            "automations:\n  - id: told\n    version: 1\n    label: automation.report_nudge\n    run_as: reminders\n    \
             trigger: {{ record_created: {{ entity: {entity} }} }}\n    actions:\n      - notify:\n          id: tell\n{more}          \
             address: email\n          channel: email\n          template: message.report.write_now\n          \
             purpose: session_updates\n          payload: {{ title: email }}\n"
        )
    };
    let load = |entity: &str, more: &str| {
        let auto = step(entity, more);
        let e = tutoring_with(AUTO, "automations:\n", &auto).err();
        e.map(|e| e.to_string()).unwrap_or_default()
    };
    for one in ["to: actor_id", "recipients: [{ field: actor_id }]"] {
        assert_eq!(load("invitation", &format!("          {one}\n")), "");
    }
    for many in [
        "          recipients: [{ guardians_of: actor_id }]\n",
        "          recipients: [{ field: actor_id }, { guardians_of: actor_id }]\n",
        "          to: actor_id\n          fallback: guardian\n",
    ] {
        let e = load("invitation", many);
        assert!(
            e.contains("address: reaches the one person of a field"),
            "somebody else gets the message: {many} {e}"
        );
    }
    // Its address goes to an email provider only, and the states it waits in are the record's own.
    let sms =
        step("invitation", "          to: actor_id\n").replace("channel: email", "channel: sms");
    let e = tutoring_with(AUTO, "automations:\n", &sms)
        .expect_err("an address goes to the sms provider")
        .to_string();
    assert!(
        e.contains("address: an email address on the channel sms"),
        "{e}"
    );
    let waits = |s: &str| {
        load(
            "invitation",
            &format!("          to: actor_id\n          while_in: [{s}]\n"),
        )
    };
    assert_eq!(waits("open"), "");
    let until = |f: &str| {
        load(
            "invitation",
            &format!("          to: actor_id\n          until: {f}\n"),
        )
    };
    assert_eq!(until("expires_at"), "");
    let e = until("round");
    assert!(
        e.contains("until: round of invitation is Int"),
        "it ends at no time: {e}"
    );
    let e = waits("opened");
    assert!(
        e.contains("while_in: opened is no state of invitation"),
        "a state nobody has: {e}"
    );
    let bare = step(
        "invitation",
        "          to: actor_id\n          while_in: [open]\n",
    )
    .replace("          address: email\n", "");
    let e = tutoring_with(AUTO, "automations:\n", &bare).map(|_| ());
    assert_eq!(e.map_err(|e| e.to_string()), Ok(()), "any step may end");
    // The link's extra arguments: distinct names, each a number the record always shows.
    for (link, why) in [
        ("{ page: page.x, agency: id }", "gives one argument twice"),
        (
            "{ page: page.x, fields: { \"n&x\": expires_at } }",
            "is not a page or argument name",
        ),
        (
            "{ page: page.x, fields: { n: email } }",
            "email of invitation is Text",
        ),
    ] {
        let e = load(
            "invitation",
            &format!("          to: actor_id\n          link: {link}\n"),
        );
        assert!(e.contains(why), "a wrong link loads: {link} {e}");
    }
    // A number is not enough: an internal one leaves in no mail, and one that may be empty shows nothing.
    let inv = "packs/tutoring/blueprints/invitation.yaml";
    let field = "fields:\n  - { name: id, type: uuid, label: field.common.id }\n";
    let int = |more: &str| {
        format!("{field}  - {{ name: seen, type: int, {more}label: field.common.id }}\n")
    };
    let access = "access:\n  entity_type: Invitation\n";
    let hidden = format!("{access}  internal: [seen]\n");
    let auto = step(
        "invitation",
        "          to: actor_id\n          link: { page: page.x, fields: { n: seen } }\n",
    );
    for (seen, rights, why) in [
        (
            int("default: 0, "),
            hidden.as_str(),
            "link: seen of invitation is internal",
        ),
        (
            int("nullable: true, "),
            access,
            "link: seen of invitation may be empty",
        ),
        // Neither: only the template is missing its link.
        (int("default: 0, "), access, "has no link variable"),
    ] {
        let edits = [
            (AUTO, "automations:\n", auto.as_str()),
            (inv, field, &seen),
            (inv, access, rights),
        ];
        let e = tutoring_with_all(&edits).err().map(|e| e.to_string());
        let e = e.unwrap_or_default();
        assert!(
            e.contains(why),
            "a link shows it all the same, not {why:?}: {e}"
        );
    }
    let e = load("individual", "          to: actor_id\n");
    assert!(
        e.contains("address: email of individual is internal"),
        "an internal address is used: {e}"
    );
}
/// A lock lets through only commands of its blueprint (`except`), and holds for every other writer.
#[test]
fn a_lock_lets_through_the_commands_it_names() {
    const FEEDBACK: &str = "packs/tutoring/blueprints/session_feedback.yaml";
    let lock = &tutoring().blueprint("session_feedback").unwrap().locks[0];
    assert!(!lock.binds(Some("correct")));
    assert!(lock.binds(Some("complete")), "ANOTHER COMMAND IS HELD");
    assert!(lock.binds(None), "AN EDIT IS HELD");
    refused(
        FEEDBACK,
        "except: [correct]",
        "except: [corect]",
        "except names no command corect",
    );
}

/// ADR 047: a command's checks are those its entity's module provides, each once; a check is named after its module
/// and runs as a principal the pack declares.
#[test]
fn a_command_check_is_its_modules_and_declared() {
    const SCHED: &str = "packs/tutoring/modules/scheduling.yaml";
    const DECL: &str = "    - { name: scheduling.closed_day, principal: calendar }\n";
    const USE: &str = "    checks: [scheduling.closed_day]\n";
    refused(
        OCC,
        USE,
        "    checks: [scheduling.nowhere]\n",
        "check scheduling.nowhere is not provided",
    );
    refused(
        OCC,
        USE,
        "    checks: [scheduling.closed_day, scheduling.closed_day]\n",
        "or repeated",
    );
    refused(
        SCHED,
        DECL,
        "    - { name: scheduling.closed_day, principal: nobody }\n",
        "MANIFEST CHECK PRINCIPAL: principal nobody is not declared",
    );
    refused(
        SCHED,
        DECL,
        &format!("{DECL}    - {{ name: closed_day, principal: calendar }}\n"),
        "a name `scheduling.<check>`",
    );
    // Declared by another module: off with scheduling's entity's module, it would never run.
    let foreign = tutoring_with(
        "packs/tutoring/modules/matching.yaml",
        "provides:\n",
        "provides:\n  checks:\n    - { name: matching.closed_day, principal: calendar }\n",
    );
    assert!(foreign.is_ok(), "{foreign:?}");
    let src = tutoring_sources();
    let mut owned: Vec<(String, String)> = src
        .files
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    for (path, from, to) in [
        (
            "packs/tutoring/modules/matching.yaml",
            "provides:\n",
            "provides:\n  checks:\n    - { name: matching.closed_day, principal: calendar }\n",
        ),
        (OCC, USE, "    checks: [matching.closed_day]\n"),
    ] {
        let f = owned.iter_mut().find(|(p, _)| p == path).unwrap();
        f.1 = f.1.replacen(from, to, 1);
    }
    let e = Manifest::from_sources(&Sources {
        files: owned
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .expect_err("MANIFEST CHECK FOREIGN: a check of another module is taken");
    assert!(
        e.to_string()
            .contains("not provided by the module of occurrence"),
        "{e}"
    );
    assert_eq!(occ_move().checks, vec!["scheduling.closed_day".to_string()]);
}

/// Following fields (ADR 046, decisions 5 to 8): what a load accepts and refuses. A learner's address is their
/// guardian's while they live together; each case changes one thing.
#[test]
fn follows_are_checked_at_load() {
    const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
    const LINK: &str = "  - { name: guardian_id, type: uuid, nullable: true, label: field.individual.club_id, ref: individual }\n  - { name: with_guardian, type: bool, label: field.individual.club_id, default: false }\n  - { name: billing_city, type: text, nullable: true, label: field.individual.city, rules: { max_len: 200 } }\n  - { name: old_code, type: text, nullable: true, label: field.individual.city, rules: { max_len: 20 } }\nindexes:\n  - { name: individuals_tenant_guardian, columns: [tenant_id, guardian_id] }\n";
    const HOME: &str = "  - { id: home, from: guardian, when: { kind: learner }, source: { kind: guardian }, while: \"record.with_guardian == true\", fields: { address_line: address_line, postal_code: postal_code, city: city } }\n";
    const BILLING: &str = "  - { id: billing, fields: { billing_city: address_line } }\n";
    let load = |follows: &str, more: &[(&str, &str)]| {
        let follows = format!(
            "follows:\n{follows}relations:\n  guardian: {{ entity: individual, on: guardian_id }}\n"
        );
        let mut edits = vec![
            (PERSON, "indexes:\n", LINK),
            (PERSON, "\nrelations:\n", ""),
            (
                PERSON,
                "second_contact_phone, partner_id, club_id",
                "second_contact_phone, guardian_id, with_guardian, billing_city, old_code, partner_id, club_id",
            ),
        ];
        let relations = format!("\n{follows}");
        edits[1].2 = &relations;
        edits.extend(more.iter().map(|(a, b)| (PERSON, *a, *b)));
        tutoring_with_all(&edits)
    };
    let internal = [("internal: [email,", "internal: [billing_city, email,")];
    let m = load(HOME, &[]).expect("a home address follows");
    let e = &m.blueprint("individual").unwrap().follows[0];
    assert_eq!(e.holds.as_deref(), Some("record.with_guardian == true"));
    let own = BILLING.replace("address_line", "city");
    load(&own, &internal).expect("a start value from the record's own field");

    let home = |a: &str, b: &str| {
        assert!(HOME.contains(a), "{a}");
        HOME.replacen(a, b, 1)
    };
    let fields = |f: &str| {
        home(
            "address_line: address_line, postal_code: postal_code, city: city",
            f,
        )
    };
    let holds = |cel: &str| home("record.with_guardian == true", cel);
    let two = |other: &str| format!("{HOME}{other}");
    let listed = [(
        "ref: partner, ref_where: { kind: sport_club } }",
        "ref: partner, ref_where: { kind: sport_club }, source: { depends: [{ on: locale, match: kind }] } }",
    )];
    let none: &[(&str, &str)] = &[];
    type Case<'a> = (String, &'a [(&'a str, &'a str)], &'a str);
    let cases: Vec<Case> = vec![
        (two(HOME), none, "home: declared twice"),
        (home("id: home", "id: Home"), none, "an id is lowercase"),
        (two(&home("id: home", "id: b")), none, "already follows"),
        (fields(""), none, "names no field"),
        // The link.
        (
            home("from: guardian", "from: nobody"),
            none,
            "no relation nobody",
        ),
        (
            home("from: guardian", "from: guardian_people"),
            none,
            "not one record named by a reference",
        ),
        (
            home("from: guardian", "from: manager"),
            none,
            "needs an index on [tenant_id, managed_by]",
        ),
        (
            home("from: guardian, when: { kind: learner }, ", ""),
            none,
            "source goes with from",
        ),
        // Who follows whom: never both.
        (
            home("when: { kind: learner }, ", ""),
            none,
            "could follow and be followed",
        ),
        (
            home("source: { kind: guardian }, ", ""),
            none,
            "could follow and be followed",
        ),
        (
            home("kind: guardian", "kind: learner"),
            none,
            "could follow and be followed",
        ),
        (
            home("{ kind: learner }", "{ kind: pupil }"),
            none,
            "pupil is not an option of kind",
        ),
        (
            home(
                "{ kind: learner }",
                "{ kind: learner, support_kind: individual }",
            ),
            none,
            "one field and its value",
        ),
        (
            home("{ kind: learner }", "{ city: Paris }"),
            none,
            "city is not a field with options",
        ),
        (home("{ kind: learner }", "{ gender: x }"), none, "gender"),
        (
            two(BILLING),
            &internal,
            "address_line follows, and billing follows it",
        ),
        (
            format!("{BILLING}{HOME}"),
            &internal,
            "address_line follows, and billing follows it",
        ),
        (
            BILLING.replace("address_line", "billing_city"),
            &internal,
            "would follow itself",
        ),
        // The condition.
        (holds("related.guardian != null"), none, "related"),
        (holds("now > now"), none, "now"),
        (holds("today == '2026-01-01'"), none, "today"),
        (holds("record.city == 'Paris'"), none, "city follows itself"),
        (holds("size(record.last_name)"), none, "bool"),
        // What a copy may be.
        (fields("id: city"), none, "id is not a plain field"),
        (
            fields("site_id: city"),
            none,
            "site_id is not a plain field",
        ),
        (
            fields("nonsense: city"),
            none,
            "nonsense is not a plain field",
        ),
        (
            fields("city: nonsense"),
            none,
            "nonsense is not a plain field",
        ),
        (
            fields("subject_ids: subject_ids"),
            none,
            "subject_ids is not a plain field",
        ),
        (fields("status: status"), none, "status"),
        (fields("kind: kind"), none, "kind decides access"),
        (
            fields("share_phone: with_guardian"),
            none,
            "only some may set it",
        ),
        (fields("email: email"), none, "email may have to be unique"),
        (
            fields("last_name: last_name"),
            none,
            "written, or handed on, by a rule",
        ),
        (
            fields("email_proven_at: birth_date"),
            none,
            "email_proven_at",
        ),
        (
            fields("city: email_proven_at"),
            none,
            "is written by no one",
        ),
        (fields("birth_date: birth_date"), none, "record rule"),
        (fields("postal_code: old_code"), none, "record rule"),
        (
            fields("city: address_line"),
            none,
            "does not take every value",
        ),
        (fields("city: pupils_wanted"), none, "of another type"),
        (fields("first_name: city"), none, "first_name"),
        (
            fields("department: city"),
            none,
            "department decides access",
        ),
        (
            fields("billing_city: city"),
            none,
            "would show the internal field city",
        ),
        (
            fields("locale: locale"),
            &listed,
            "the list of club_id depends on locale",
        ),
    ];
    for (follows, more, part) in cases {
        let e = load(&follows, more)
            .expect_err(&format!("{follows} loaded"))
            .to_string();
        assert!(e.contains("follows: ") && e.contains(part), "{part}: {e}");
    }
    let locks = "\nlocks:\n  - { fields: [city], when: \"record.first_name == 'x'\" }\n";
    let form = "\nform_rules:\n  - { id: a, fields: [city], required: \"true\" }\nlist:";
    let unique = [(
        "  - { name: individuals_actor, columns",
        "  - { name: individuals_city, columns: [tenant_id, city], unique: true }\n  - { name: individuals_actor, columns",
    )];
    let copied = [(
        "  by_role: { field: kind",
        "  from_settings: { city: legacy.source_name }\n  by_role: { field: kind",
    )];
    // A rule of another record that reads the copy could refuse the source's own write.
    let asked = "\nrules:\n  - { require: \"related.guardian == null || related.guardian.city != 'x'\", refused: individual.exit_before_entry }\n";
    for (more, part) in [
        (&[("\nrules:\n", asked)][..], "a record rule of individual"),
        (&[("\nlocks:\n", locks)], "city can be locked"),
        (&[("\nlist:", form)], "the form rule a"),
        (&unique, "city may have to be unique"),
        (&copied, "city"),
    ] {
        let e = load(HOME, more).expect_err(part).to_string();
        assert!(e.contains(part), "{part}: {e}");
    }
    // The source's write sets a visible copy and an internal one together: nothing may fire on the visible one.
    let mixed = load(&fields("city: city, old_code: old_code"), &[]).expect("a mixed entry");
    let mut b = mixed.blueprint("individual").unwrap().clone();
    b.update.as_mut().unwrap().fields = Some(vec!["hours_target".into()]);
    let writer = |n: &str| crate::validate::hidden_writer(&b, n);
    assert_eq!(
        writer("old_code").as_deref(),
        Some("follows home"),
        "FOLLOW LOAD MIXED"
    );
    assert_eq!(writer("hours_target"), None);
    // Coming back empties the exit reason, which some readers do not see: the status then moves in a hidden write.
    b.update.as_mut().unwrap().fields = Some(vec!["status".into()]);
    b.form_rules.clear();
    b.commands = Default::default();
    let writer = |n: &str| crate::validate::hidden_writer(&b, n);
    assert_eq!(
        writer("status").as_deref(),
        Some("an update"),
        "CLEARS: A HIDDEN WRITE UNSEEN"
    );
    // A state moves by itself.
    const PAIR: &str = "packs/tutoring/blueprints/engagement.yaml";
    let pair = |rest: &str| {
        let to = format!("\nfollows:\n  - {{ id: a, {rest} }}\nrules:\n");
        tutoring_with(PAIR, "\nrules:\n", &to).map(|_| ())
    };
    let notes = "fields: { notes: title }";
    pair(notes).expect("notes start as the title");
    let e = pair(&format!("while: \"record.status == 'active'\", {notes}"));
    let e = e.expect_err("a state").to_string();
    assert!(e.contains("status changes by itself"), "{e}");
}

/// Every refusal of `follows` on its own (ADR 046, decisions 5 to 8): one accepted declaration, one thing changed.
#[test]
fn each_refusal_of_a_follow_stands_alone() {
    const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
    fn y<T: serde::de::DeserializeOwned>(s: &str) -> T {
        serde_yaml_ng::from_str(s).unwrap()
    }
    // `billing_city` follows the guardian's `city`; no field is internal until a case says so.
    let m = tutoring_with_all(&[
        (PERSON, "indexes:\n", "  - { name: guardian_id, type: uuid, nullable: true, label: field.individual.club_id, ref: individual }\n  - { name: with_guardian, type: bool, label: field.individual.club_id, default: false }\n  - { name: billing_city, type: text, nullable: true, label: field.individual.city, rules: { max_len: 200 } }\nindexes:\n  - { name: individuals_tenant_guardian, columns: [tenant_id, guardian_id] }\n"),
        (PERSON, "\nrelations:\n", "\nfollows:\n  - { id: home, from: guardian, when: { kind: learner }, source: { kind: guardian }, while: \"record.with_guardian == true\", fields: { billing_city: address_line } }\nrelations:\n  guardian: { entity: individual, on: guardian_id }\n"),
        (PERSON, "second_contact_phone, partner_id, club_id", "second_contact_phone, guardian_id, with_guardian, billing_city, partner_id, club_id"),
        (PERSON, "internal: [email,", "internal: [billing_city, email,"),
    ])
    .expect("the declaration every case changes");
    let at = |m: &Manifest, e: &str| m.blueprints.iter().position(|b| b.entity == e).unwrap();
    let person = at(&m, "individual");
    let check = |change: &dyn Fn(&mut Blueprint)| {
        let mut m = m.clone();
        let b = &mut m.blueprints[person];
        b.access.as_mut().unwrap().internal.clear();
        b.follows[0].fields = y("{ billing_city: city }");
        change(b);
        crate::follows::check(&m, &m.blueprints[person])
    };
    check(&|_| {}).expect("nothing changed");
    fn field<'a>(b: &'a mut Blueprint, f: &str) -> &'a mut Field {
        b.fields.iter_mut().find(|x| x.name == f).unwrap()
    }
    fn link(b: &mut Blueprint) -> &mut RelationDecl {
        b.relations.get_mut("guardian").unwrap()
    }
    fn internal(b: &mut Blueprint, f: &str) {
        b.access.as_mut().unwrap().internal.push(f.into());
    }
    fn rule(b: &mut Blueprint, require: &str) {
        b.rules.push(RuleDecl {
            require: require.into(),
            when: None,
            refused: "a.rule".into(),
            on_set: vec![],
            also_on: Default::default(),
            settings: Default::default(),
        });
    }
    fn same_name(b: &mut Blueprint) {
        b.follows[0].fields = y("{ city: city }");
    }
    let state: Lifecycle = m
        .blueprint("engagement")
        .unwrap()
        .lifecycle
        .clone()
        .unwrap();
    let clash = m
        .blueprint("occurrence")
        .unwrap()
        .conflicts
        .clone()
        .unwrap();
    type Case<'a> = (&'a str, &'a str, &'a dyn Fn(&mut Blueprint));
    let cases: &[Case] = &[
        // Masking walls (ADR 004): what the condition and the two sides read is served to every form.
        (
            "while internal",
            "billing_city is shown to every reader, with_guardian is internal",
            &|b| internal(b, "with_guardian"),
        ),
        ("when internal", "when: kind is internal", &|b| {
            internal(b, "kind")
        }),
        ("source internal", "source: kind is internal", &|b| {
            b.follows[0].when.clear();
            internal(b, "kind");
        }),
        ("source value", "source: pupil is not an option", &|b| {
            b.follows[0].source = y("{ kind: pupil }")
        }),
        // One record, by its id, through a reference to that entity.
        ("many", "not one record", &|b| link(b).many = true),
        ("through", "not one record", &|b| {
            link(b).through = Some(y("{ entity: guardianship, by: a, list: b }"))
        }),
        ("not by id", "not one record", &|b| {
            link(b).to = "actor_id".into()
        }),
        ("some of them", "not one record", &|b| {
            link(b).where_eq = y("{ kind: guardian }")
        }),
        ("also", "not one record", &|b| {
            link(b).also = y("{ site_id: site_id }")
        }),
        ("another entity", "not one record", &|b| {
            link(b).entity = "partner".into()
        }),
        // The source.
        (
            "source the kernel stamps",
            "city of individual is written by no one",
            &|b| {
                for f in ["city", "billing_city"] {
                    field(b, f).ty = FieldType::Timestamp;
                }
                field(b, "city").default = Some("now".into());
            },
        ),
        (
            "source a state",
            "city of individual is written by no one",
            &|b| {
                b.lifecycle = Some(state.clone());
                b.lifecycle.as_mut().unwrap().field = "city".into();
            },
        ),
        // A plain field.
        ("an id", "id is not a plain field", &|b| {
            field(b, "id").ty = FieldType::Text;
            b.follows[0].fields = y("{ billing_city: id }");
        }),
        ("a reference", "billing_city is not a plain field", &|b| {
            field(b, "billing_city").ref_to = Some("partner".into())
        }),
        ("a list", "billing_city is not a plain field", &|b| {
            field(b, "billing_city").ty = FieldType::Json
        }),
        // Decision 8: what else decides the copy.
        ("status of a person", "billing_city decides access", &|b| {
            b.access
                .as_mut()
                .unwrap()
                .person_status
                .as_mut()
                .unwrap()
                .field = "billing_city".into()
        }),
        ("kind of a person", "billing_city decides access", &|b| {
            b.access
                .as_mut()
                .unwrap()
                .person_status
                .as_mut()
                .unwrap()
                .kind = "billing_city".into()
        }),
        ("set by some", "billing_city decides access", &|b| {
            b.access.as_mut().unwrap().set_by = y("{ billing_city: manager }")
        }),
        (
            "copy a state",
            "billing_city is the kernel's to write",
            &|b| {
                b.lifecycle = Some(state.clone());
                b.lifecycle.as_mut().unwrap().field = "billing_city".into();
            },
        ),
        (
            "copy the kernel stamps",
            "billing_city is the kernel's to write",
            &|b| {
                field(b, "billing_city").ty = FieldType::Timestamp;
                field(b, "billing_city").default = Some("now".into());
            },
        ),
        (
            "a kernel column",
            "version is the kernel's to write",
            &|b| {
                field(b, "billing_city").name = "version".into();
                b.follows[0].fields = y("{ version: city }");
            },
        ),
        ("a variant's field", "billing_city never changes", &|b| {
            b.variants = Some(y("{ by: { kind: billing_city }, list: [] }"))
        }),
        ("a fixed field", "billing_city never changes", &|b| {
            let fields = b.update.as_mut().unwrap().fields.as_mut().unwrap();
            fields.retain(|f| f != "billing_city");
        }),
        (
            "copied at the create",
            "billing_city is already written",
            &|b| b.create.as_mut().unwrap().copy = y("{ billing_city: site_id }"),
        ),
        ("from a setting", "billing_city is already written", &|b| {
            b.create.as_mut().unwrap().from_settings = y("{ billing_city: legacy.source_name }")
        }),
        ("the caller", "billing_city is already written", &|b| {
            b.create.as_mut().unwrap().as_caller = vec!["billing_city".into()]
        }),
        (
            "filled by a choice",
            "billing_city is already written",
            &|b| {
                field(b, "club_id").source = Some(y("{ fill: [{ to: billing_city, pick: name }] }"))
            },
        ),
        ("emptied", "billing_city is already written", &|b| {
            b.clears = vec![y("{ when: a, fields: [billing_city] }")]
        }),
        (
            "handed on",
            "billing_city is already written, or handed on",
            &|b| b.cascades = vec![y("{ relation: guardian, fields: [billing_city] }")],
        ),
        (
            "read from another",
            "billing_city is already written",
            &|b| {
                b.coded = vec![y(
                    "{ field: billing_city, from: city, setting: a.b, tables: {}, refused: a.b }",
                )]
            },
        ),
        ("a code's number", "zone is read from billing_city", &|b| {
            b.coded = vec![y(
                "{ field: zone, from: billing_city, setting: a.b, tables: {}, refused: a.b }",
            )]
        }),
        (
            "a code's condition",
            "zone is read from billing_city",
            &|b| {
                b.coded = vec![y(
                    "{ field: zone, from: city, when: { billing_city: [a] }, setting: a.b, tables: {}, refused: a.b }",
                )]
            },
        ),
        (
            "a count's field",
            "billing_city decides which records are counted",
            &|b| {
                b.at_most = vec![y(
                    "{ when: { billing_city: a }, setting: a.b, refused: a.b }",
                )]
            },
        ),
        (
            "a place's group",
            "billing_city decides which records are counted",
            &|b| b.goes_last = vec![y("{ field: zone, within: [billing_city] }")],
        ),
        ("a place", "billing_city is already written", &|b| {
            b.goes_last = vec![y("{ field: billing_city }")]
        }),
        ("unique where", "billing_city may have to be unique", &|b| {
            b.indexes.push(y(
                "{ name: x, columns: [tenant_id], unique: true, where: { billing_city: a } }",
            ))
        }),
        ("a proof", "billing_city may have to be unique", &|b| {
            b.unique_contacts.as_mut().unwrap().proven = y("{ email: billing_city }")
        }),
        (
            "an overlap's start",
            "billing_city can be refused by the overlap rule",
            &|b| {
                b.conflicts = Some(clash.clone());
                b.conflicts.as_mut().unwrap().starts = "billing_city".into();
            },
        ),
        (
            "an overlap's end",
            "billing_city can be refused by the overlap rule",
            &|b| {
                b.conflicts = Some(clash.clone());
                b.conflicts.as_mut().unwrap().ends = "billing_city".into();
            },
        ),
        ("hidden by a form rule", "the form rule a", &|b| {
            b.form_rules = vec![y("{ id: a, fields: [billing_city], visible: 'true' }")]
        }),
        // Decision 7: the copy takes every value.
        ("scale", "is of another type", &|b| {
            field(b, "billing_city").rules.scale = Some(2)
        }),
        ("required", "is required, and not", &|b| {
            field(b, "billing_city").nullable = false
        }),
        ("at least so long", "does not take every value", &|b| {
            field(b, "billing_city").rules.min_len = Some(2)
        }),
        ("a longer least", "does not take every value", &|b| {
            field(b, "billing_city").rules.min_len = Some(2);
            field(b, "city").rules.min_len = Some(1);
        }),
        ("at most", "does not take every value", &|b| {
            field(b, "billing_city").rules.max = Some(2);
            field(b, "city").rules.max = Some(3);
        }),
        ("at least", "does not take every value", &|b| {
            field(b, "billing_city").rules.min = Some(2);
            field(b, "city").rules.min = Some(1);
        }),
        ("a closed list", "does not take every value", &|b| {
            field(b, "billing_city").rules.options = vec!["a".into()]
        }),
        ("a shorter list", "does not take every value", &|b| {
            field(b, "billing_city").rules.options = vec!["a".into()];
            field(b, "city").rules.options = vec!["a".into(), "b".into()];
        }),
        ("spaces kept", "does not take every value", &|b| {
            field(b, "billing_city").rules.trim = true
        }),
        ("a format", "does not take every value", &|b| {
            field(b, "billing_city").rules.format = Some("email".into())
        }),
        // A record rule was asked of the source only where it is the same one, on the same values.
        (
            "the record before",
            "the record rule a.rule reads billing_city",
            &|b| rule(b, "before.billing_city != 'x'"),
        ),
        (
            "FOLLOWS: a rule's when",
            "the record rule a.rule reads billing_city",
            &|b| {
                rule(b, "record.first_name != 'x'");
                b.rules.last_mut().unwrap().when = Some("record.billing_city != 'x'".into());
            },
        ),
        ("the hour", "the record rule a.rule reads city", &|b| {
            same_name(b);
            rule(b, "record.city != 'x' || now > now");
        }),
        ("another field", "the record rule a.rule reads city", &|b| {
            same_name(b);
            rule(b, "record.city != record.first_name");
        }),
        (
            "another entity's rules",
            "the record rule a.rule reads city",
            &|b| {
                field(b, "guardian_id").ref_to = Some("partner".into());
                link(b).entity = "partner".into();
                b.follows[0].source.clear();
                field(b, "city").rules.max_len = None;
                same_name(b);
                rule(b, "record.city != 'x'");
            },
        ),
        (
            "the whole record",
            "a record rule of individual (a.rule) reads it",
            &|b| rule(b, "related.guardian == null"),
        ),
        // Decision 5: a copy is no one's source, of a related record either.
        (
            "a chain",
            "address_line follows, and home follows it",
            &|b| {
                b.follows[0].fields = y("{ billing_city: address_line }");
                b.follows
                    .push(y("{ id: own, fields: { address_line: city } }"));
            },
        ),
    ];
    for (name, part, change) in cases {
        let r = check(change);
        let e = r.expect_err(&format!("FOLLOW REFUSAL {name}: accepted"));
        assert!(e.contains(part), "FOLLOW REFUSAL {name}: {e}");
    }
    // What is close to a refusal and is not one.
    check(&|b| {
        internal(b, "with_guardian");
        internal(b, "billing_city");
    })
    .expect("a condition as hidden as every copy");
    check(&|b| {
        same_name(b);
        rule(b, "record.city != 'x' && before.city != 'y'");
    })
    .expect("a rule asked of the source already");
    // The writes ask who may see each side, so each needs access rules.
    let refused = |of: &str| {
        // The manifest's record is the source, the one checked the follower.
        let (mut m, mut b) = (m.clone(), m.blueprints[person].clone());
        let side = if of == "the source" {
            &mut m.blueprints[person]
        } else {
            &mut b
        };
        side.access = None;
        crate::follows::check(&m, &b)
            .expect_err(&format!("FOLLOW REFUSAL access of {of}: accepted"))
    };
    for of in ["the source", "the copy"] {
        let e = refused(of);
        assert!(
            e.contains("both entities need access rules"),
            "FOLLOW REFUSAL access of {of}: another reason: {e}"
        );
    }
}

/// A delay is a setting only when the setting can never turn "before" into "after"; and a job is planned by fixed values
/// alone, which no later write can change under it.
#[test]
fn a_delay_setting_and_its_fixed_values_are_checked_at_load() {
    const AT: &str =
        "offset: { before: reminder.signup_first_minutes }, where: { meeting_type: [information] }";
    let load = |to: &str| {
        let e = tutoring_with(AUTO, AT, to).err();
        e.map(|e| e.to_string()).unwrap_or_default()
    };
    assert_eq!(
        load("offset: { before: reminder.signup_first_minutes }, where: { kind: [meeting] }"),
        ""
    );
    for (to, why) in [
        (
            "offset: { before: messaging.quiet_hours_start }",
            "is no int key",
        ),
        ("offset: { after: no.such_key }", "is no int key"),
        // f-files: the delay counts in the key's unit: a count has none, and seconds are finer than a timer.
        (
            "offset: { after: occurrence.cancel_alert_count }",
            "offset occurrence.cancel_alert_count counts in neither minutes nor days",
        ),
        (
            "offset: { after: lookup.cache_seconds }",
            "offset lookup.cache_seconds counts in neither minutes nor days",
        ),
        (
            "offset: { minutes: 5, before: reminder.signup_first_minutes }",
            "exactly one of minutes, days, before or after",
        ),
        (
            "offset: { minutes: 5 }, where: { status: [planned] }",
            "where status is no list of values of a fixed field",
        ),
        (
            "offset: { minutes: 5 }, where: { meeting_type: [] }",
            "where meeting_type is no list of values of a fixed field",
        ),
    ] {
        let e = load(to);
        assert!(e.contains(why), "a wrong delay loads: {to} {e}");
    }
    // A created record's automation is planned by fixed values too.
    let created = |to: &str| {
        let from = "entity: occurrence, where: { meeting_type: [collective] }";
        let e = tutoring_with(AUTO, from, &format!("entity: occurrence, where: {to}")).err();
        e.map(|e| e.to_string()).unwrap_or_default()
    };
    assert_eq!(created("{ kind: [meeting] }"), "");
    let e = created("{ status: [planned] }");
    assert!(
        e.contains("where status is no list of values of a fixed field"),
        "a created record is picked by a value that changes: {e}"
    );
    // Nor by an internal field: whether the run is on the trail would tell its value.
    let e = tutoring_with(
        "packs/tutoring/blueprints/series.yaml",
        "  entity_type: Series\n",
        "  entity_type: Series\n  internal: [meeting_type]\n",
    );
    let e = e.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(
        e.contains("record_created where internal field meeting_type"),
        "a created record is picked by an internal field: {e}"
    );
    // A key that may be negative would put the reminder after the start.
    let min = "    default: 1440\n    min: 60\n";
    let e = tutoring_with(
        "packs/core/config-registry.yaml",
        min,
        "    default: 1440\n    min: -60\n",
    );
    let e = e.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(
        e.contains("is no int key with a min of 0"),
        "a delay may be negative: {e}"
    );
}

/// A message shows a field of its record's parent through a fixed link only, and never an internal one.
#[test]
fn a_message_shows_a_visible_field_of_a_fixed_parent_only() {
    const FROM: &str = "payload: { starts_at: session.starts_at }";
    for (to, why) in [
        (
            "occurrence.starts_at",
            "occurrence is no single read: kernel relation",
        ),
        (
            "sections.starts_at",
            "sections is no single read: kernel relation",
        ),
        ("session.no_such", "reads unknown field no_such"),
        ("session.meeting_type", "reads nullable field meeting_type"),
        ("session.title", "is Time in template"),
    ] {
        let e = tutoring_with(AUTO, FROM, &format!("payload: {{ starts_at: {to} }}"));
        let e = e.err().map(|e| e.to_string()).unwrap_or_default();
        assert!(e.contains(why), "a wrong parent field loads: {to} {e}");
    }
    // A field that this payload alone reads, so nothing else refuses it.
    let told = |internal: &str| {
        const OCC: &str = "packs/tutoring/blueprints/occurrence.yaml";
        let field = "  - { name: ends_at, type: timestamp, label: field.occurrence.ends_at }\n";
        let more = format!("{field}{}", field.replace("name: ends_at", "name: told_at"));
        let access = "access:\n  entity_type: Occurrence\n";
        let e = tutoring_with_all(&[
            (OCC, field, &more),
            (
                OCC,
                "update: { module_only: true }",
                "update: { module_only: true, fields: [title] }",
            ),
            (OCC, access, &format!("{access}{internal}")),
            (AUTO, FROM, "payload: { starts_at: session.told_at }"),
        ]);
        e.err().map(|e| e.to_string()).unwrap_or_default()
    };
    assert_eq!(told(""), "");
    let e = told("  internal: [told_at]\n");
    assert!(
        e.contains("payload starts_at reads internal field"),
        "an internal field of the parent is told: {e}"
    );
}

/// `feed` (k-person-history): a person's records of the values named, dated and ordered by a timestamp, showing nothing
/// internal; the setting allows exactly the kinds declared.
#[test]
fn a_feed_names_a_person_a_date_and_values_that_exist() {
    const SESSION: &str = "packs/tutoring/blueprints/occurrence.yaml";
    const REPORT: &str = "packs/tutoring/blueprints/report_section.yaml";
    const KEYS: &str = "packs/core/config-registry.yaml";
    const HANDED: &str = "when: { status: [submitted, validated] }";
    const ABOUT: &str = "about: { by: occurrence_id, shows: [title, starts_at] }";
    for (file, from, to, why) in [
        (
            REPORT,
            "person: author",
            "person: site",
            "person: site names no user",
        ),
        (
            REPORT,
            "person: author",
            "person: author_id",
            "person: author_id names no user",
        ),
        (
            SESSION,
            "person: givers.party_id",
            "person: givers.role",
            "person: givers.role names no user",
        ),
        (
            SESSION,
            "person: givers.party_id",
            "person: others.party_id",
            "person: others.party_id names no user",
        ),
        (
            REPORT,
            "at: submitted_at\n",
            "at: status\n",
            "at: status is not a timestamp of its own",
        ),
        (
            REPORT,
            "at: submitted_at\n",
            "at: occurrence_starts_at\n",
            "at: occurrence_starts_at is not a timestamp of its own",
        ),
        (
            REPORT,
            "at: submitted_at\n",
            "at: nothing\n",
            "unknown field nothing",
        ),
        (
            REPORT,
            "sort: [due_at, submitted_at,",
            "sort: [due_at,",
            "at: the list does not sort by submitted_at",
        ),
        (
            REPORT,
            "status, due_at, submitted_at,",
            "status, due_at,",
            "at: the list does not filter by submitted_at",
        ),
        (
            REPORT,
            HANDED,
            "when: { status: [sent] }",
            "status never holds sent",
        ),
        (
            REPORT,
            HANDED,
            "when: { status: [] }",
            "status is not filterable, or lists no value",
        ),
        (
            REPORT,
            HANDED,
            "when: { role: [provider] }",
            "role is not filterable",
        ),
        (
            REPORT,
            HANDED,
            "when: { occurrence_status: [done] }",
            "occurrence_status is not one text of its own",
        ),
        (
            REPORT,
            ABOUT,
            "about: { by: occurrence_id, shows: [site_label] }",
            "about: site_label is not its own field",
        ),
        (
            SESSION,
            "person: givers.party_id",
            "person: givers.booked_by",
            "person: givers.booked_by names no user",
        ),
        (
            REPORT,
            "generic_api: true",
            "generic_api: false",
            "only a generic entity",
        ),
        (REPORT, HANDED, "when: {}", "each name at least one field"),
        (
            REPORT,
            "shows: [status]",
            "shows: [returned_reason]",
            "returned_reason is internal",
        ),
        (
            REPORT,
            HANDED,
            "when: { feeling: [good] }",
            "feeling is internal",
        ),
        (
            REPORT,
            ABOUT,
            "about: { by: feeling_id, shows: [label] }",
            "feeling_id is internal",
        ),
        (
            REPORT,
            ABOUT,
            "about: { by: beneficiary_id, shows: [title] }",
            "beneficiary_id references no record to show",
        ),
        (
            REPORT,
            ABOUT,
            "about: { by: occurrence_id, shows: [] }",
            "occurrence_id references no record to show",
        ),
        (
            REPORT,
            ABOUT,
            "about: { by: occurrence_id, shows: [name] }",
            "about: unknown field name",
        ),
        (
            REPORT,
            "kind: report_handed_in",
            "kind: session_given",
            "session_given is declared twice",
        ),
        (
            REPORT,
            "kind: report_handed_in",
            "kind: report_sent",
            "feed.report_sent",
        ),
        (
            KEYS,
            "    allowed: [session_given, report_handed_in]",
            "    allowed: [session_given, report_handed_in, badge]",
            "must allow the feed kinds",
        ),
    ] {
        refused(file, from, to, why);
    }
}

/// `coded` (k-school-core): a nullable free text field read from another by a declared table, which a tenant's setting
/// names.
#[test]
fn a_coded_field_names_its_tables_and_its_setting() {
    const SITE: &str = "packs/tutoring/blueprints/site_profile.yaml";
    const REG: &str = "packs/core/config-registry.yaml";
    for (file, from, to, needle) in [
        (
            SITE,
            "from: postal_code\n",
            "from: capacity\n",
            "capacity is not a free text field",
        ),
        (
            SITE,
            "from: postal_code\n",
            "from: department\n",
            "department is nullable and read from others",
        ),
        (
            SITE,
            "when: { country: [FR, FRA, France] }",
            "when: { country: [] }",
            "when: a field with no value",
        ),
        (
            SITE,
            "digits: 5\n",
            "digits: 2\n",
            "table fr_departments: first digits of a number of 2",
        ),
        (
            SITE,
            "refused: site_profile.department_mismatch",
            "refused: site_profile.agreement",
            "is not a declared 422 reason",
        ),
        (
            REG,
            "allowed: [none, fr_departments]",
            "allowed: [none, fr_departments, uk]",
            "must allow none and only the tables",
        ),
    ] {
        let e = tutoring_with(file, from, to).expect_err(needle);
        assert!(e.to_string().contains(needle), "{to}: {e}");
    }
    // Each check alone.
    use crate::model::{Blueprint, CodedDecl, Scope};
    type Bad = fn(&mut CodedDecl, &mut Blueprint, &mut crate::Manifest);
    fn field<'a>(b: &'a mut Blueprint, f: &str) -> &'a mut crate::model::Field {
        b.fields.iter_mut().find(|x| x.name == f).unwrap()
    }
    fn table(c: &mut CodedDecl) -> &mut crate::model::CodeTable {
        c.tables.get_mut("fr_departments").unwrap()
    }
    fn key<'a>(m: &'a mut crate::Manifest, c: &CodedDecl) -> &'a mut crate::model::KeyDecl {
        m.registry.iter_mut().find(|k| k.key == c.setting).unwrap()
    }
    let cases: [(&str, &str, Bad); 17] = [
        ("options", "department is not a free text", |_, b, _| {
            field(b, "department").rules.options = vec!["75".into()]
        }),
        ("hidden", "department is not a free text", |_, b, _| {
            b.access.as_mut().unwrap().internal = vec!["department".into()]
        }),
        ("hidden source", "postal_code is not a free", |_, b, _| {
            b.access.as_mut().unwrap().internal = vec!["postal_code".into()]
        }),
        ("required", "department is nullable", |_, b, _| {
            field(b, "department").nullable = false
        }),
        ("on itself", "department is nullable", |c, _, _| {
            c.when.insert("department".into(), vec!["75".into()]);
        }),
        ("on a number", "capacity is not a free", |c, _, _| {
            c.when.insert("capacity".into(), vec!["75".into()]);
        }),
        ("a command", "a command writes department", |_, b, _| {
            b.commands.get_mut("suspend").unwrap().fields = vec!["department".into()]
        }),
        ("its source", "a command writes postal_code", |_, b, _| {
            let set = &mut b.commands.get_mut("suspend").unwrap().set;
            set.insert("postal_code".into(), "null".into());
        }),
        ("a lock", "department can be locked", |_, b, _| {
            b.locks = vec![
                serde_yaml_ng::from_str("{ fields: [department], when: 'true', refused: a.b }")
                    .unwrap(),
            ]
        }),
        ("one digit", "table fr_departments", |c, _, _| {
            table(c).digits = 1;
            table(c).prefixes = [("1".into(), "1".into())].into();
        }),
        ("no prefix", "table fr_departments", |c, _, _| {
            table(c).prefixes.clear()
        }),
        ("no code", "table fr_departments", |c, _, _| {
            table(c).prefixes.insert("01".into(), String::new());
        }),
        ("a long code", "table fr_departments", |c, _, _| {
            table(c).prefixes.insert("01".into(), "x".repeat(101));
        }),
        ("a site's key", "is not a text key", |c, _, m| {
            key(m, c).scopes.push(Scope::OrgUnit)
        }),
        ("a key per target", "is not a text key", |c, _, m| {
            key(m, c).targets.push("site".into())
        }),
        ("a number key", "is not a text key", |c, _, m| {
            key(m, c).ty = crate::model::KeyType::Int
        }),
        ("no none", "must allow none", |c, _, m| {
            key(m, c).allowed.retain(|a| a != "none")
        }),
    ];
    for (what, needle, spoil) in cases {
        let mut m = crate::tutoring().clone();
        let mut b = m.blueprint("site_profile").unwrap().clone();
        let mut c = b.coded[0].clone();
        assert_eq!(c.check(&m, &b), Ok(()));
        spoil(&mut c, &mut b, &mut m);
        let e = c.check(&m, &b).err().unwrap_or_default();
        assert!(e.contains(needle), "NOT REFUSED: {what}: {e}");
    }
    // The longest prefix wins, and a number that lost its first zero is read as whole.
    let table: crate::model::CodeTable =
        serde_yaml_ng::from_str("{ digits: 5, prefixes: { '0': a, '01': b, '013': c } }").unwrap();
    for (number, code) in [("1300", "c"), ("01 200", "b"), ("02000", "a")] {
        assert_eq!(table.code(number), Some(code), "THE CODE OF {number}");
    }
    for number in ["99000", "130", "013000", "1300a", ""] {
        assert_eq!(table.code(number), None, "THE CODE OF {number}");
    }
}

/// ADR 048: what an erased person leaves is decided for every field of every blueprint. One accepted block of the
/// report, one thing changed.
#[test]
fn an_erase_that_leaves_a_field_undecided_is_refused_at_load() {
    let m = tutoring();
    let report = m.blueprint("report").unwrap();
    const STAYS: &str =
        "occurrence_id, site_id, author_id, beneficiary_id, signed_at, engagement_id, progress";
    const CLEAR: &str = "body, summary, homework, next_steps";
    let with = |block: &str, change: &dyn Fn(&mut Blueprint)| {
        let mut b = report.clone();
        b.erase = Some(serde_yaml_ng::from_str(block).unwrap());
        change(&mut b);
        crate::erase::check(m, &b)
    };
    let block = |by: &str, clear: &str, stays: &str| {
        format!(
            "{{ of: [{{ by: [{by}], clear: [{clear}] }}, {{ by: [author_id] }}], stays: [{stays}] }}"
        )
    };
    let load = |by: &str, clear: &str, stays: &str| with(&block(by, clear, stays), &|_| {});
    let one = "beneficiary_id";
    load(one, CLEAR, STAYS).expect("the block every case changes");
    load(
        "{ through: engagement_id, field: provider_id }",
        CLEAR,
        STAYS,
    )
    .expect("through a ref");
    load(
        "{ issuer: summary, subject: progress }",
        "body, homework, next_steps",
        &format!("{STAYS}, summary"),
    )
    .expect("a login");
    with("{ of: [{ by: [author_id], delete: true }] }", &|_| {}).expect("the record goes whole");
    let versioned = |b: &mut Blueprint| {
        let mut v = b.field("summary").unwrap().clone();
        v.name = "version".into();
        b.fields.push(v);
    };
    with(&block(one, CLEAR, STAYS), &versioned).expect("ERASE: THE VERSION NEEDS A WORD");
    let ok = block(one, CLEAR, STAYS);
    let more = format!("{STAYS}, summary");
    for (name, got, part) in [
        ("none", with(&ok, &|b| b.erase = None), "missing"),
        (
            "undecided",
            load(one, "body, summary, homework", STAYS),
            "nobody decided about next_steps",
        ),
        (
            "both",
            load(one, CLEAR, &more),
            "summary both stays and goes",
        ),
        (
            "twice",
            load(one, CLEAR, &format!("{STAYS}, progress")),
            "progress listed twice",
        ),
        (
            "unknown stays",
            load(one, CLEAR, &format!("{STAYS}, nope")),
            "stays: nope",
        ),
        (
            "the state stays",
            load(one, CLEAR, &format!("{STAYS}, status")),
            "stays: status",
        ),
        (
            "unknown clear",
            load(one, &format!("{CLEAR}, nope"), STAYS),
            "clear: nope",
        ),
        (
            "the id goes",
            load(one, &format!("{CLEAR}, id"), STAYS),
            "clear: id is no field to decide about",
        ),
        (
            "the state goes",
            load(one, &format!("{CLEAR}, status"), STAYS),
            "clear: status is no field to decide about",
        ),
        (
            "the version goes",
            with(&block(one, &format!("{CLEAR}, version"), STAYS), &versioned),
            "clear: version is no field to decide about",
        ),
        (
            "goes twice",
            load(one, &format!("{CLEAR}, summary"), STAYS),
            "clear: summary listed twice",
        ),
        ("no holder", load("", CLEAR, STAYS), "by names what holds"),
        (
            "a text holds",
            load("summary", CLEAR, STAYS),
            "cannot hold a person",
        ),
        (
            "no ref",
            load("{ through: site_id, field: provider_id }", CLEAR, STAYS),
            "cannot hold a person",
        ),
        (
            "no field there",
            load("{ through: engagement_id, field: title }", CLEAR, STAYS),
            "cannot hold a person",
        ),
        (
            "half a login",
            load("{ issuer: summary, subject: site_id }", CLEAR, STAYS),
            "cannot hold a person",
        ),
        (
            "the other half of a login",
            load("{ issuer: site_id, subject: summary }", CLEAR, STAYS),
            "cannot hold a person",
        ),
        (
            "a login's issuer goes",
            load("{ issuer: summary, subject: progress }", CLEAR, STAYS),
            "summary says whose the record is",
        ),
        (
            "a login's subject goes",
            load("{ issuer: progress, subject: summary }", CLEAR, STAYS),
            "summary says whose the record is",
        ),
        (
            "what leads to the holder goes",
            load(
                "{ through: engagement_id, field: provider_id }",
                &format!("{CLEAR}, engagement_id"),
                &STAYS.replace("engagement_id, ", ""),
            ),
            "engagement_id says whose the record is",
        ),
        (
            "a pair holds",
            load("engagement_id", CLEAR, STAYS),
            "cannot hold a person",
        ),
        (
            "a site there",
            load("{ through: engagement_id, field: site_id }", CLEAR, STAYS),
            "cannot hold a person",
        ),
        (
            "a person nobody names",
            with(&ok, &|b| {
                let f = b.fields.iter_mut().find(|f| f.name == "site_id");
                f.unwrap().ref_to = Some("individual".into());
            }),
            "site_id holds a person and no `by` names it",
        ),
        (
            "one holder twice",
            load("author_id", CLEAR, STAYS),
            "listed twice",
        ),
        (
            "the holder goes",
            with(
                &block(
                    one,
                    &format!("{CLEAR}, beneficiary_id"),
                    &STAYS.replace("beneficiary_id, ", ""),
                ),
                &|b| {
                    let mut f = b.fields.iter_mut();
                    f.find(|f| f.name == one).unwrap().nullable = true;
                },
            ),
            "beneficiary_id says whose the record is",
        ),
        (
            "a required date",
            with(
                &block(
                    one,
                    &format!("{CLEAR}, signed_at"),
                    &STAYS.replace("signed_at, ", ""),
                ),
                &|b| {
                    b.fields
                        .iter_mut()
                        .find(|f| f.name == "signed_at")
                        .unwrap()
                        .nullable = false;
                },
            ),
            "signed_at is required",
        ),
        (
            "a required choice",
            with(
                &block(
                    one,
                    &format!("{CLEAR}, progress"),
                    &STAYS.replace(", progress", ""),
                ),
                &|b| {
                    b.fields
                        .iter_mut()
                        .find(|f| f.name == "progress")
                        .unwrap()
                        .nullable = false;
                },
            ),
            "progress is required",
        ),
        (
            "a required value from a known list",
            with(&ok, &|b| {
                let f = b.fields.iter_mut().find(|f| f.name == "summary").unwrap();
                f.nullable = false;
                f.rules.value_labels = vec!["x".into()];
            }),
            "summary is required",
        ),
        (
            "json with no empty value",
            with(&ok, &|b| {
                b.fields
                    .iter_mut()
                    .find(|f| f.name == "body")
                    .unwrap()
                    .default = None
            }),
            "body is required",
        ),
        (
            "two empty texts in a unique index",
            with(&ok, &|b| {
                b.fields
                    .iter_mut()
                    .find(|f| f.name == "summary")
                    .unwrap()
                    .nullable = false;
                b.indexes[0].columns.push("summary".into());
            }),
            "summary is required",
        ),
        (
            "two empty texts in a unique index, newest first",
            with(&ok, &|b| {
                b.fields
                    .iter_mut()
                    .find(|f| f.name == "summary")
                    .unwrap()
                    .nullable = false;
                b.indexes[0].columns.push("summary DESC".into());
            }),
            "summary is required",
        ),
        (
            "all deleted and still a field stays",
            with(
                "{ of: [{ by: [author_id], delete: true }], stays: [progress] }",
                &|_| {},
            ),
            "no field stays",
        ),
        (
            "nobody's file",
            with(
                &format!(
                    "{{ of: [{{ by: [{one}], clear: [body, summary] }}, \
                     {{ by: [author_id], clear: [homework, next_steps] }}], stays: [{STAYS}] }}"
                ),
                &|_| {},
            ),
            "whose file it is",
        ),
        (
            "deleted and cleared",
            with(&ok, &|b| b.erase.as_mut().unwrap().of[0].delete = true),
            "delete takes the whole record",
        ),
    ] {
        let e = got.expect_err(&format!("ERASE REFUSAL {name}: accepted"));
        assert!(e.contains(part), "ERASE REFUSAL {name}: {e}");
    }
    // The loader asks it of every blueprint.
    let src = tutoring_sources();
    let path = "packs/tutoring/blueprints/cohort.yaml";
    let files = src.files.iter().map(|(p, t)| {
        let t = if *p == path {
            t.replace(", name]", "]")
        } else {
            t.to_string()
        };
        (*p, t)
    });
    let files: Vec<_> = files.collect();
    let e = Manifest::from_sources(&Sources {
        files: files.iter().map(|(p, t)| (*p, t.as_str())).collect(),
    });
    let e = e.expect_err("ERASE: A FIELD NOBODY DECIDED ABOUT LOADED");
    assert!(e.to_string().contains("nobody decided about name"), "{e}");
}

/// k-offline-queue: each entity of the tutoring pack's `offline.forms` is one a client writes (a create, an update or
/// a command through the edge), and the report's forms are there whole: its sections and its scores, so a tutor's
/// report waits on the phone entirely, not half.
#[test]
fn the_offline_forms_are_entities_a_client_writes_and_a_report_is_whole() {
    let m = crate::tutoring();
    let forms: Vec<&str> = m.pack_config["offline.forms"]
        .as_array()
        .expect("the tutoring pack names its offline forms")
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    for f in &forms {
        let b = m
            .blueprint(f)
            .unwrap_or_else(|| panic!("OFFLINE: A FORM THAT IS NO ENTITY: {f}"));
        assert!(
            b.create.is_some() || b.update.is_some() || !b.commands.is_empty(),
            "OFFLINE: A FORM NO CLIENT WRITES: {f}"
        );
    }
    for part in ["report_section", "report_score"] {
        assert!(
            forms.contains(&part),
            "OFFLINE: A REPORT WAITS ONLY IN PART, {part} needs the network"
        );
    }
}

#[test]
fn a_providers_template_is_named_for_a_message_of_the_pack() {
    let m = crate::tutoring();
    let key = m
        .registry
        .iter()
        .find(|d| d.key == "email.provider_templates");
    let takes = |v: &[&str]| key.unwrap().accepts(&serde_json::json!(v));
    assert!(takes(&[
        "message.occurrence.reminder=11",
        "message.identity.code=11"
    ]));
    assert!(
        !takes(&["message.nobody=11"]),
        "A TEMPLATE FOR A MESSAGE THE PACK DOES NOT HAVE"
    );
}
/// k-landing-by-state: each `role:state=page` pair of `identity.landing_by_state` names a role (`*` for any), a state
/// and a page id, never an address; a status named like the state of having no dossier (`member`) is refused at load.
#[test]
fn a_landing_pair_names_a_page_and_no_status_is_member() {
    let k = crate::tutoring().key("identity.landing_by_state").unwrap();
    assert!(k.accepts(&serde_json::json!([
        "*:member=page.home",
        "tutor:pre_registered=page.my_week"
    ])));
    for bad in [
        "*:member=javascript:alert(1)",
        "*:pre_registered=https://elsewhere.example.test/x",
        "tutor=page.x",
        "tutor:member=",
        "Tutor:member=page.x",
        "tutor:member=page.x;y",
    ] {
        assert!(
            !k.accepts(&serde_json::json!([bad])),
            "LANDING: A PAIR OF ANOTHER SHAPE IS TAKEN: {bad}"
        );
    }
    let e = tutoring_edited(
        &[(
            "packs/tutoring/onboarding.yaml",
            "{ id: pre_registered,",
            "{ id: member,",
        )],
        &[],
    )
    .expect_err("LANDING: A STATUS NAMED MEMBER LOADS");
    assert!(
        e.to_string().contains("state of a member with no dossier"),
        "LANDING: THE REFUSAL NAMES THE RESERVED STATE: {e}"
    );
}

/// Nor an internal field, though a yes or no; nor a form's rule, which the asker reads for themselves.
#[test]
fn facts_relations_show_nothing_internal_and_serve_no_form() {
    const CHECK: &str = "packs/tutoring/blueprints/background_check.yaml";
    let mut m = tutoring().clone();
    let access = |m: &mut Manifest| {
        let b = m
            .blueprints
            .iter_mut()
            .find(|b| b.entity == "background_check")
            .unwrap();
        b.access.as_mut().unwrap().internal.push("in_force".into());
    };
    access(&mut m);
    let (o, t) = (
        m.blueprint("occurrence").unwrap(),
        m.blueprint("background_check").unwrap(),
    );
    let e = crate::facts::check(o, t, "provider_check", &o.relations["provider_check"])
        .expect_err("FACTS: AN INTERNAL FIELD SHOWN");
    assert!(
        e.contains("shows in_force") && e.contains("or internal"),
        "{CHECK}: {e}"
    );
    let m = tutoring();
    let o = m.blueprint("occurrence").unwrap();
    let env = crate::cel::rule_env(m, o);
    let e = crate::form_rules::check_expr(m, o, &env, "related.provider_check.in_force == true")
        .expect_err("FACTS: READ BY A FORM");
    assert!(
        e.contains("not a single record read with the caller's rights"),
        "{e}"
    );
}

/// A rule asked again when a related record changes (`also_on`) says of which record, which fields and which rows.
#[test]
fn rules_asked_again_are_checked() {
    const PART: &str = "packs/tutoring/blueprints/participation.yaml";
    const ON: &str = "also_on: { occurrence: { fields: [starts_at], where: { role: provider } } }";
    const ONLY: &str = "on_set: [party_id, role, status], also_on";
    let cases = [
        (ONLY, "also_on".to_string(), "has no on_set"),
        (
            ON,
            ON.replace("starts_at", "nothing_there"),
            "occurrence: names fields of occurrence",
        ),
        (
            ON,
            ON.replace("[starts_at]", "[]"),
            "occurrence: names fields of occurrence",
        ),
        (
            ON,
            ON.replace("role: provider", "role: nobody"),
            "where is on text fields of participation",
        ),
        (
            ON,
            ON.replace("role: provider", "party_id: x"),
            "where is on text fields of participation",
        ),
        (
            ON,
            ON.replace("{ occurrence:", "{ party_check:"),
            "party_check: a relation to one record by its id",
        ),
        (
            ON,
            ON.replace("{ occurrence:", "{ session:"),
            "session: a relation to one record by its id, read by the rule",
        ),
        (
            "record.role != 'provider' || record.status",
            "before.role != 'provider' || record.status".into(),
            "without when or before",
        ),
    ];
    for (from, to, why) in cases {
        let e = tutoring_with(PART, from, &to).expect_err(&format!("ALSO_ON: no refusal: {why}"));
        assert!(
            e.to_string().contains(why),
            "ALSO_ON: {e} does not mention {why}"
        );
    }
    // What the writer sees is nothing to ask of someone else's row.
    let mut m = tutoring().clone();
    let part = m
        .blueprints
        .iter_mut()
        .find(|b| b.entity == "participation")
        .unwrap();
    part.relations.get_mut("party_check").unwrap().read = RelationRead::Visible;
    let b = m.blueprint("participation").unwrap();
    let rule = b.rules.iter().find(|r| !r.also_on.is_empty()).unwrap();
    let e = crate::validate::rule_also_on(&m, b, rule)
        .expect_err("ALSO_ON: READ AS THE WRITER SEES IT");
    assert!(e.contains("reads party_check as the writer sees it"), "{e}");
}
/// k-deploy-refresh: the oldest app version allowed is `platform=MAJOR.MINOR.PATCH`, so versions compare number by
/// number; each platform once; the platform's alone.
#[test]
fn an_oldest_app_version_is_three_numbers_and_the_platforms_alone() {
    let k = crate::tutoring().key("client.min_version").unwrap();
    for good in [
        serde_json::json!([]),
        serde_json::json!(["web=0.0.0"]),
        serde_json::json!(["web=1.4.0", "ios=1.4.0", "android=12.0.31"]),
        serde_json::json!(["android=9999.9999.9999"]),
    ] {
        assert!(k.accepts(&good), "{good}");
    }
    for bad in [
        "web=1.4",
        "web=v1.4.0",
        "web=01.4.0",
        "web=1.04.0",
        "web=1.4.0-beta",
        "web= 1.4.0",
        "web=1.4.0.1",
        "web=10000.0.0",
        "web=",
        "desktop=1.0.0",
        "1.0.0",
    ] {
        assert!(
            !k.accepts(&serde_json::json!([bad])),
            "VERSION: A VERSION OF ANOTHER SHAPE IS TAKEN: {bad:?}"
        );
    }
    assert!(
        !k.accepts(&serde_json::json!(["web=1.0.0", "web=2.0.0"])),
        "VERSION: A PLATFORM HAS TWO OLDEST VERSIONS"
    );
    assert_eq!(
        format!("{:?}", k.scopes),
        "[Platform]",
        "VERSION: A PACK OR AN AGENCY SETS ITS OWN OLDEST VERSION"
    );
}

/// What a change empties (`clears`) is said by comparing visible fields it does not itself empty, and is a field that
/// may be empty, no file and no access attribute.
#[test]
fn clears_are_checked() {
    const P: &str = "packs/tutoring/blueprints/individual.yaml";
    const WHEN: &str = "before.status == 'archived' && record.status != 'archived'";
    const FIELDS: &str = "fields: [exited_on, exit_reason_id, exit_reason] }\nread_model";
    let to = |f: &str| format!("fields: [{f}] }}\nread_model");
    let cases = [
        (
            WHEN,
            "record.status != 'archived'".to_string(),
            "compares before and record",
        ),
        (
            WHEN,
            "before.status == 'archived' && now > now".into(),
            "compares before and record",
        ),
        (
            WHEN,
            "before == record".into(),
            "uses record other than as record.<field>",
        ),
        (
            WHEN,
            "before.notes == 'x' && record.status != 'x'".into(),
            "reads notes, not a visible field",
        ),
        (
            WHEN,
            "before.exited_on != null && record.status != 'x'".into(),
            "reads exited_on, not a visible field",
        ),
        (WHEN, "before.status".into(), "clears: "),
        (FIELDS, to(""), "fields: names none"),
        (FIELDS, to("first_name"), "first_name is a nullable field"),
        (
            FIELDS,
            to("nothing_there"),
            "nothing_there is a nullable field",
        ),
        (
            FIELDS,
            to("training_certificate"),
            "training_certificate is a nullable field, no file",
        ),
        (
            FIELDS,
            to("actor_id"),
            "actor_id is a nullable field, no file and no access attribute",
        ),
        // Decided earlier in the same write, from the value it empties.
        (
            FIELDS,
            "fields: [exited_on] }\n  - { when: \"before.exited_on != null && record.exited_on == null\", fields: [exit_reason] }\nread_model".into(),
            "exited_on is read by another clears",
        ),
        (
            FIELDS,
            to("situation_id"),
            "situation_id is read by the form rule",
        ),
    ];
    for (from, new, why) in cases {
        let e = tutoring_with(P, from, &new).expect_err(&format!("CLEARS: no refusal: {why}"));
        assert!(
            e.to_string().contains(why),
            "CLEARS: {e} does not mention {why}"
        );
    }
    // The other readers, one at a time on a field nothing else reads.
    let m = tutoring();
    let person = m.blueprint("individual").unwrap();
    type Change = fn(&mut Blueprint);
    let readers: [(&str, Change); 5] = [
        ("the code city", |b| {
            b.coded = vec![
                serde_yaml_ng::from_str(
                    "{ field: city, from: exit_reason, setting: a.b, tables: {}, refused: a.b }",
                )
                .unwrap(),
            ];
        }),
        ("the code city", |b| {
            b.coded = vec![serde_yaml_ng::from_str("{ field: city, from: address_line, when: { exit_reason: [x] }, setting: a.b, tables: {}, refused: a.b }").unwrap()];
        }),
        ("the short text last_name", |b| {
            b.shorten[0].by = "exit_reason".into()
        }),
        ("the list of situation_id", |b| {
            let f = b
                .fields
                .iter_mut()
                .find(|f| f.name == "situation_id")
                .unwrap();
            f.source = Some(
                serde_yaml_ng::from_str("{ depends: [{ on: exit_reason, match: parent_id }] }")
                    .unwrap(),
            );
        }),
        ("the list of exit_reason_id", |b| {
            let f = b
                .fields
                .iter_mut()
                .find(|f| f.name == "exit_reason_id")
                .unwrap();
            f.source =
                Some(serde_yaml_ng::from_str("{ fill: [{ to: city, pick: label }] }").unwrap());
        }),
    ];
    for (by, change) in readers {
        let mut b = person.clone();
        change(&mut b);
        let e = b.clears[0]
            .check(m, &b)
            .expect_err(&format!("CLEARS: no refusal: {by}"));
        assert!(
            e.contains(&format!("is read by {by}, before")),
            "CLEARS: {e} is not {by}"
        );
    }
}

/// f-support-notifs (G35): a message step may honour a bool field of the recipient's own settings record; load refuses
/// one it cannot read that way, on a blueprint timer's step (which never reads it) and with a guardian fallback (the
/// guardian is somebody else).
#[test]
fn a_step_honouring_a_choice_is_checked() {
    const SETTING: &str = "packs/tutoring/blueprints/notification_setting.yaml";
    let good = "{ entity: notification_setting, party: actor_id, field: session_reminders }";
    let created = Trigger::RecordCreated {
        entity: "occurrence".into(),
        where_in: Default::default(),
    };
    let on = |m: &Manifest, honours: &str, rest: &str, trigger: Option<&Trigger>| {
        let n: Notify = serde_yaml_ng::from_str(&format!(
            "{{ id: tell, to: provider_id, channel: in_app, template: t, purpose: session_updates, honours: {honours}{rest} }}"
        ))
        .unwrap();
        crate::recipients::check(m, m.blueprint("occurrence").unwrap(), &n, trigger)
    };
    let m = tutoring();
    assert_eq!(
        on(m, good, "", Some(&created)),
        Ok(()),
        "HONOURS: a declared choice loads"
    );
    for (honours, rest, trigger, needle) in [
        (
            "{ entity: nobody, party: actor_id, field: session_reminders }",
            "",
            Some(&created),
            "honours: unknown entity nobody",
        ),
        (
            "{ entity: notification_setting, party: session_reminders, field: session_reminders }",
            "",
            Some(&created),
            "honours: session_reminders of notification_setting is Bool, not Uuid",
        ),
        (
            "{ entity: notification_setting, party: actor_id, field: session_reminder_hours }",
            "",
            Some(&created),
            "honours: session_reminder_hours of notification_setting is Int, not Bool",
        ),
        (
            good,
            ", fallback: guardian",
            Some(&created),
            "honours with a guardian fallback",
        ),
    ] {
        let e = on(m, honours, rest, trigger).expect_err(&format!("HONOURS: no refusal: {needle}"));
        assert!(e.contains(needle), "HONOURS: {e} lacks {needle}");
    }
    let e = on(m, good, "", None).expect_err("HONOURS ON A TIMER'S STEP IS REFUSED");
    assert!(
        e.contains("honours is for an automation's step"),
        "HONOURS ON A TIMER'S STEP IS REFUSED: {e}"
    );
    // Without a default the pack's own reminders (where they honour it) already fail to load; else the step does.
    let e = match tutoring_with(
        SETTING,
        "name: session_reminders, type: bool, default: true,",
        "name: session_reminders, type: bool,",
    ) {
        Err(e) => e.to_string(),
        Ok(bare) => {
            on(&bare, good, "", Some(&created)).expect_err("HONOURS: a choice without a default")
        }
    };
    assert!(
        e.contains(
            "honours: session_reminders of notification_setting has no true or false default"
        ),
        "HONOURS: {e}"
    );
}

/// The tutoring pack's session and report reminders, in their current versions, honour the member's own settings.
#[test]
fn the_reminders_honour_each_persons_settings() {
    let m = Manifest::from_sources(&crate::tutoring_sources()).unwrap();
    let wanted = [
        ("session_reminder", "session_reminders"),
        ("evening_reminder", "session_reminders"),
        ("session_reminder_site_first", "session_reminders"),
        ("session_reminder_site_second", "session_reminders"),
        ("session_reminder_volunteers_first", "session_reminders"),
        ("session_reminder_volunteers_second", "session_reminders"),
        ("session_reminder_remote_tutor_first", "session_reminders"),
        ("session_reminder_remote_tutor_second", "session_reminders"),
        ("session_reminder_remote_family_first", "session_reminders"),
        ("session_reminder_remote_family_second", "session_reminders"),
        ("report_nudge", "report_reminders"),
        ("report_reminder_first", "report_reminders"),
        ("report_reminder_second", "report_reminders"),
        ("report_section_overdue", "report_reminders"),
        ("report_nudge_email", "report_reminders"),
        ("report_reminder_first_staff", "report_reminders"),
        ("report_reminder_second_staff", "report_reminders"),
        ("report_section_asked", "report_reminders"),
    ];
    for (id, field) in wanted {
        let a = (m.automations.automations.iter().filter(|a| a.id == id))
            .max_by_key(|a| a.version)
            .unwrap_or_else(|| panic!("no automation {id}"));
        let steps: Vec<_> = (a.actions.iter())
            .filter_map(|x| match x {
                crate::model::Action::Notify(n) => Some(n),
                _ => None,
            })
            .collect();
        assert!(!steps.is_empty(), "{id} sends nothing");
        for n in steps {
            let h = n
                .honours
                .as_ref()
                .map(|h| (h.entity.as_str(), h.party.as_str(), h.field.as_str()));
            assert_eq!(
                h,
                Some(("notification_setting", "actor_id", field)),
                "A REMINDER HONOURS THE MEMBER'S OWN SETTINGS: {id}.{}",
                n.id
            );
        }
    }
}
