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
        (
            "pre_registered",
            vec!["available", "locked", "locked", "locked"]
        ),
        "a step opened before the steps it comes after"
    );
    let d = derive(journey(), &rec(&[("info_meeting_on", "2026-10-01")])).unwrap();
    assert_eq!(
        (d.status.as_str(), phases(&d)),
        (
            "pre_registered",
            vec!["completed", "available", "locked", "locked"]
        )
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
        (
            "to_validate",
            vec!["completed", "completed", "available", "locked"]
        )
    );
    // A later date set out of order (staff typed it before) is done, and the earlier step still reads open.
    let d = derive(journey(), &rec(&[("record_validated_on", "2026-10-03")])).unwrap();
    assert_eq!(
        (d.status.as_str(), phases(&d)),
        (
            "active",
            vec!["available", "locked", "completed", "available"]
        )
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

/// The journey a person's record picks, as the caller's view gave the record (`choose`); `None` for no journey.
fn picked(rec: Record) -> Option<String> {
    let read = HashMap::from([("individual", Some(rec))]);
    match choose(manifest::tutoring(), &read) {
        Ok(d) => Some(d.journey),
        Err(PortError::Refused(r)) if r.code == NO_JOURNEY => None,
        Err(e) => panic!("a field out of the caller's view fails the dossier: {e:?}"),
    }
}

#[test]
fn a_field_out_of_the_callers_view_reads_as_unset() {
    let mut tutor = Record::new();
    tutor.insert("kind".into(), Value::Text("tutor".into()));
    // `modes` hidden from the caller: the remote journey's `when` reads it, and the person is an in-person tutor.
    assert_eq!(picked(tutor.clone()).as_deref(), Some("in_person_tutor"));
    tutor.insert("modes".into(), Value::Json(serde_json::json!(["remote"])));
    assert_eq!(picked(tutor).as_deref(), Some("remote_tutor"));
    // `kind` hidden: no journey is for the person (onboarding.no_journey), never an error.
    assert_eq!(picked(Record::new()), None);
    // Nothing seen: not found, like an unknown id.
    let none = HashMap::from([("individual", None)]);
    assert!(matches!(
        choose(manifest::tutoring(), &none),
        Err(PortError::NotFound)
    ));
}

/// A weekly window for the hand-in rule: `day` none is every day.
fn win(day: Option<&str>, start: i64, end: i64, zone: &str) -> hand_in::Window {
    hand_in::Window {
        id: Uuid::nil(),
        weekday: day.map(str::to_string),
        start,
        end,
        zone: zone.to_string(),
    }
}

/// A window holds a slot of its day (or any day), of its zone, inside its minutes; each condition alone refuses.
#[test]
fn a_window_holds_only_a_slot_inside_it() {
    let w = win(Some("mon"), 960, 1140, "Europe/Paris");
    assert!(
        w.holds(&win(Some("mon"), 960, 1140, "Europe/Paris")),
        "the window itself"
    );
    assert!(
        !w.holds(&win(Some("tue"), 960, 1020, "Europe/Paris")),
        "another day"
    );
    assert!(
        !w.holds(&win(Some("mon"), 960, 1020, "America/New_York")),
        "another zone"
    );
    assert!(
        !w.holds(&win(Some("mon"), 950, 1020, "Europe/Paris")),
        "a slot starting before the window"
    );
    assert!(
        !w.holds(&win(Some("mon"), 1080, 1150, "Europe/Paris")),
        "a slot ending after the window"
    );
    assert!(
        win(None, 960, 1140, "Europe/Paris").holds(&win(Some("sat"), 960, 1020, "Europe/Paris")),
        "a window of every day"
    );
}

/// A slot is allowed by a programme's window (remote) or by the in-person hours: either is enough for a person who
/// teaches both ways, and each alone allows only its own.
#[test]
fn a_slot_is_allowed_by_either_way_of_teaching() {
    let remote = [win(Some("mon"), 960, 1140, "Europe/Paris")];
    let in_window = win(Some("mon"), 1060, 1120, "Europe/Paris");
    let in_hours = win(Some("tue"), 480, 540, "Europe/Paris");
    let hours = Some((420, 1050));
    for (slot, by_remote, by_hours, both) in [
        (&in_window, true, false, true),
        (&in_hours, false, true, true),
        (
            &win(Some("tue"), 1060, 1120, "Europe/Paris"),
            false,
            false,
            false,
        ),
    ] {
        assert_eq!(
            hand_in::allowed(slot, Some(&remote), None),
            by_remote,
            "remote only: {slot:?}"
        );
        assert_eq!(
            hand_in::allowed(slot, None, hours),
            by_hours,
            "in person only: {slot:?}"
        );
        assert_eq!(
            hand_in::allowed(slot, Some(&remote), hours),
            both,
            "both ways: {slot:?}"
        );
    }
    assert!(
        hand_in::allowed(&in_hours, None, None),
        "a person who teaches neither way"
    );
    assert!(
        hand_in::allowed(&in_hours, Some(&[]), None),
        "no window among the programmes chosen"
    );
}
