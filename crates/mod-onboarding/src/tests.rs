//! Unit tests of the dossier derivation, on the tutoring pack's guardian journey.
use super::*;

fn journey() -> &'static JourneyDecl {
    manifest::tutoring()
        .onboarding
        .journey("guardian")
        .expect("guardian journey")
}

fn rec(dates: &[(&str, &str)]) -> Record {
    let mut r = Record::new();
    r.insert("kind".into(), Value::Text("guardian".into()));
    for (k, d) in dates {
        r.insert(k.to_string(), Value::Date(d.parse().unwrap()));
    }
    r
}

fn phases(d: &Dossier) -> Vec<&'static str> {
    d.steps.iter().map(|s| s.phase.as_str()).collect()
}

#[test]
fn steps_lock_in_order_and_the_status_follows_the_precedence() {
    let d = derive(journey(), &rec(&[])).unwrap();
    assert_eq!(
        (d.status.as_str(), phases(&d)),
        ("pre_registered", vec!["available", "locked", "locked"]),
        "a step opened before the steps it comes after"
    );
    let d = derive(journey(), &rec(&[("info_meeting_on", "2026-10-01")])).unwrap();
    assert_eq!(
        (d.status.as_str(), phases(&d)),
        ("pre_registered", vec!["completed", "available", "locked"])
    );
    let d = derive(
        journey(),
        &rec(&[
            ("info_meeting_on", "2026-10-01"),
            ("rules_accepted_on", "2026-10-02"),
        ]),
    )
    .unwrap();
    assert_eq!(
        (d.status.as_str(), phases(&d)),
        ("to_validate", vec!["completed", "completed", "available"])
    );
    // A later date set out of order (staff typed it before) is done, and the earlier step still reads open.
    let d = derive(journey(), &rec(&[("record_validated_on", "2026-10-03")])).unwrap();
    assert_eq!(
        (d.status.as_str(), phases(&d)),
        ("active", vec!["available", "locked", "completed"])
    );
    assert_eq!(d.steps[2].done_on, Some("2026-10-03".parse().unwrap()));
    // Every step done: both `active` and `to_validate` hold, and the first declared wins.
    let all = [
        ("info_meeting_on", "2026-10-01"),
        ("rules_accepted_on", "2026-10-02"),
        ("record_validated_on", "2026-10-03"),
    ];
    let d = derive(journey(), &rec(&all)).unwrap();
    assert_eq!(
        d.status, "active",
        "the status does not follow the journey's precedence"
    );
}
