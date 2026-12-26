//! Every kind of use of a field is found on its own (k-value-usage): each case below holds by one kind alone, the
//! others taken out of the pack where they would hold it too, so a kind the scan skips fails here.
use manifest::Manifest;
use manifest::usage::{UsedBy, uses};

fn pack() -> Manifest {
    Manifest::from_sources(&manifest::tutoring_sources()).expect("the pack loads")
}

fn found(
    m: &Manifest,
    entity: &str,
    field: &str,
    value: Option<&str>,
    by: UsedBy,
    name: &str,
) -> bool {
    let all = uses(m, entity, field, value);
    all.iter().any(|u| u.by == by && u.name == name)
}

/// The pack with every version of automation `id` changed by `f`.
fn automation(id: &str, f: impl Fn(&mut manifest::AutomationDecl)) -> Manifest {
    let mut m = pack();
    let all = m.automations.automations.iter_mut();
    let n = all.filter(|a| a.id == id).map(f).count();
    assert!(n > 0, "no automation {id}");
    m
}

#[test]
fn an_automation_uses_what_starts_it_its_conditions_and_what_it_tells() {
    let by = |m: &Manifest, field: &str, value: Option<&str>, id: &str| {
        found(m, "occurrence", field, value, UsedBy::Automation, id)
    };
    let quiet = automation("session_reminder", |a| (a.when, a.actions) = (None, vec![]));
    assert!(
        by(&quiet, "starts_at", None, "session_reminder"),
        "the instant it is planned by"
    );
    let quiet = automation("requested_cancellation", |a| a.when = None);
    assert!(
        by(&quiet, "data", None, "requested_cancellation"),
        "the field whose change starts it"
    );
    let m = pack();
    let reminder = |v| by(&m, "status", v, "session_reminder");
    assert!(
        reminder(None) && reminder(Some("planned")),
        "the condition of an automation"
    );
    assert!(!reminder(Some("done")));
    let filtered = automation("evening_reminder", |a| a.when = None);
    assert!(
        by(&filtered, "status", Some("planned"), "evening_reminder"),
        "a schedule's filter"
    );
    assert!(by(&m, "title", None, "session_reminder"), "a value told");
    let told = found(
        &m,
        "occurrence",
        "starts_at",
        None,
        UsedBy::Automation,
        "meeting_info_booked",
    );
    assert!(told, "a parent's value told");
    let of = |v| by(&m, "meeting_type", v, "meeting_info_missed");
    assert!(
        of(None) && of(Some("information")) && !of(Some("welcome")),
        "the fixed values it waits for"
    );
}

#[test]
fn a_blueprint_uses_fields_in_its_timers_cascades_and_sources() {
    let mut m = pack();
    let late = "occurrence: timer provider_late";
    let timer =
        |m: &Manifest, field: &str| found(m, "occurrence", field, None, UsedBy::Automation, late);
    let b = |m: &mut Manifest, entity: &str| -> usize {
        m.blueprints
            .iter()
            .position(|b| b.entity == entity)
            .unwrap()
    };
    // Its messages tell the same instant: they are taken out.
    let mut quiet = pack();
    let o = b(&mut quiet, "occurrence");
    let timers = &mut quiet.blueprints[o].timers;
    timers.iter_mut().for_each(|t| t.notify.clear());
    assert!(timer(&quiet, "starts_at"), "the instant of a timer");
    assert!(timer(&m, "title"), "a value a timer tells");
    // A timer and a derived state name the fields of their record bare, and participations by their table.
    let when = |field: &str, value: &str| {
        let name = late;
        found(
            &m,
            "occurrence",
            field,
            Some(value),
            UsedBy::Condition,
            name,
        )
    };
    assert!(when("kind", "joint"), "a timer's own condition");
    assert!(!when("kind", "meeting"));
    let role = |v| {
        found(
            &m,
            "participation",
            "role",
            Some(v),
            UsedBy::Condition,
            late,
        )
    };
    assert!(role("provider"), "a row a timer looks through");
    assert!(!role("organiser"));

    // The field two cascades write, one by clearing it and one by an assign: each on its own.
    let managed = |keep: fn(&manifest::CascadeDecl) -> bool| {
        let mut m = pack();
        let e = b(&mut m, "engagement");
        m.blueprints[e].cascades.retain(keep);
        let name = "engagement: cascade provider_person";
        found(
            &m,
            "individual",
            "managed_by",
            None,
            UsedBy::Automation,
            name,
        )
    };
    assert!(managed(|c| c.assign.is_none()), "a field a cascade clears");
    assert!(managed(|c| c.clear.is_empty()), "a field a cascade assigns");

    // A source: the field it depends on, the one it matches, and what it copies.
    let i = b(&mut m, "individual");
    let f = m.blueprints[i]
        .fields
        .iter_mut()
        .find(|f| f.name == "level_id")
        .unwrap();
    f.ref_where.clear();
    f.source = Some(
        serde_yaml_ng::from_str(
            "{ depends: [{ on: support_kind, match: kind, map: { individual: [level] } }], fill: [{ to: notes, pick: code }] }",
        )
        .unwrap(),
    );
    let source = |entity: &str, field: &str, value: Option<&str>| {
        found(
            &m,
            entity,
            field,
            value,
            UsedBy::Source,
            "individual: level_id",
        )
    };
    assert!(
        source("individual", "support_kind", Some("individual")),
        "the field a choice depends on"
    );
    assert!(!source("individual", "support_kind", Some("collective")));
    assert!(
        source("ref_item", "kind", Some("level")),
        "the field it matches"
    );
    assert!(!source("ref_item", "kind", Some("subject")));
    assert!(source("ref_item", "code", None), "a field a choice copies");
}

#[test]
fn a_matcher_uses_what_it_scores_allows_and_writes() {
    let m = pack();
    let by =
        |entity: &str, field: &str| found(&m, entity, field, None, UsedBy::Matching, "pairing");
    assert!(by("availability", "site_id"), "a scoring rule");
    assert!(by("service_type", "allows_group"), "what allows a group");
    assert!(by("proposal", "title"), "a field of the proposal");
    assert!(by("engagement", "title"), "a field of the outcome");
    assert!(by("individual", "actor_id"), "the person of a party");
    assert!(!by("engagement", "notes"));
}
