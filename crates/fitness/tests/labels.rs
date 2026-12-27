//! Labels change freely (k-value-usage, ADR 035 decision 2): no condition of any pack compares one. A condition
//! compares an id, a state or a `code`, which is fixed at creation. `manifest::usage::compared_labels` reads every
//! guard, lock, rule, timer, derived state and automation.
use manifest::Manifest;
use manifest::usage::compared_labels;

fn sources() -> manifest::Sources<'static> {
    manifest::tutoring_sources()
}

#[test]
fn no_condition_compares_a_label() {
    let m = Manifest::from_sources(&sources()).expect("the pack loads");
    assert_eq!(compared_labels(&m), vec![]);
}

/// The check can fail: a rule that compares the display of the record is found; a `code` is not.
#[test]
fn a_compared_label_is_found() {
    let src = sources();
    let path = "packs/tutoring/blueprints/option_value.yaml";
    let text = src.files.iter().find(|(p, _)| *p == path).unwrap().1;
    let with = |rule: &str| {
        let line =
            format!("\nrules:\n  - {{ require: \"{rule}\", refused: ref_item.link_kind }}\n");
        let t = text.replacen("\nrules:\n", &line, 1);
        assert_ne!(t, text, "the rule is added");
        let files = src
            .files
            .iter()
            .map(|(p, x)| (*p, if *p == path { t.as_str() } else { *x }));
        let files = files.collect();
        let m = Manifest::from_sources(&manifest::Sources { files }).expect(rule);
        compared_labels(&m)
            .into_iter()
            .map(|(_, l)| l)
            .collect::<Vec<_>>()
    };
    assert_eq!(with("record.label != 'Yes'"), ["option_value.label"]);
    assert_eq!(
        with("record.label in ['Yes', 'No']"),
        ["option_value.label"]
    );
    assert_eq!(
        with("!record.label.startsWith('X')"),
        ["option_value.label"]
    );
    let through = "(record.code == 'a' ? record.label : record.code) == 'Yes'";
    assert_eq!(with(through), ["option_value.label"], "through a choice");
    let either = "record.label == (record.code == 'a' ? 'Yes' : 'No')";
    assert_eq!(with(either), ["option_value.label"], "with a choice");
    assert!(with("record.code != 'yes'").is_empty());
    assert!(with("size(record.label) > 1 || record.code == 'x'").is_empty());
}

/// ... and in a matcher, whatever it calls the record; and by its bare name, as a timer writes it.
#[test]
fn a_label_compared_by_a_matcher_or_a_timer_is_found() {
    let mut m = Manifest::from_sources(&sources()).expect("the pack loads");
    let x = &mut m.matching.matchers[0];
    x.capacity.constraints[0].when = "candidate.site_label == 'South'".into();
    x.scoring[0].when = "window.site_label == 'North'".into();
    let k = x.compatibility.as_mut().expect("compatibility rules");
    k.rules[0].when = "provider.last_name != 'One'".into();
    let b = m.blueprints.iter_mut().find(|b| b.entity == "occurrence");
    b.unwrap().timers[0].when = "theme_label == 'Maths'".into();
    let labels: Vec<_> = compared_labels(&m).into_iter().map(|(_, l)| l).collect();
    for l in [
        "capacity.site_label",
        "availability.site_label",
        "individual.last_name",
        "occurrence.theme_label",
    ] {
        assert!(labels.contains(&l.to_string()), "{l}: {labels:?}");
    }
}
