//! The reminders before a session, by mode and role (f-reminders-config): who gets which, when, at an agency that
//! changed nothing and at one that moved them.
use super::*;

const TIMING: &str = "automations.timing";
const EVERY: [&str; 8] = [
    "site_first",
    "site_second",
    "volunteers_first",
    "volunteers_second",
    "remote_tutor_first",
    "remote_tutor_second",
    "remote_family_first",
    "remote_family_second",
];

impl W {
    /// Moves the agency's clock and returns the reminders that sent, sorted.
    async fn reminded_at(&self, at: &str) -> Sent {
        let before = self.s.channels.captured(self.a.tenant).len();
        let set = json!({ "set": at });
        self.ok(&self.a.staff, "/test/clock", set).await;
        self.settle().await;
        let all = self.s.channels.captured(self.a.tenant);
        let new = all[before..].iter().filter_map(|m| {
            let name = m.template.strip_prefix("message.occurrence.reminder_")?;
            Some((name.to_string(), m.to, m.channel.clone()))
        });
        sorted(new.collect())
    }

    /// Moves a session to this time, one hour long.
    async fn moved(&self, session: Uuid, day: u32, time: &str, end: &str) {
        let path = format!("/v1/commands/occurrences/{session}/move");
        let to = json!({ "starts_at": format!("2027-01-{day:02}T{time}:00Z"), "ends_at": format!("2027-01-{day:02}T{end}:00Z"),
            "reason": "schedule_change" });
        self.ok(&self.a.staff, &path, json!({ "inputs": to })).await;
    }

    async fn set(&self, version: i64, values: J) -> (u16, J) {
        let body = json!({ "version": version, "values": values });
        send(&self.s, "PATCH", "/v1/settings", &self.a.staff, Some(body)).await
    }
}

fn remote() -> J {
    json!({ "delivery_mode": "remote" })
}

/// By video, the tutor and the family are each reminded twice, at the pack's times; an agency that moved some and
/// turned one off gets its own times, for sessions already planned too, and changes nothing for the other.
/// That agency opens its rooms before the last reminders: a session under way but not begun still has them.
#[tokio::test]
async fn each_agency_reminds_of_a_remote_session_at_its_own_times() {
    let Some(mut w) = world().await else { return };
    let p = w.people().await;
    w.session(&p, 8, remote()).await;
    let other = agency(&w.db, &w.s).await;
    let first = std::mem::replace(&mut w.a, other);
    let q = w.people().await;
    // Its rooms open two hours before, so every one of its reminders finds the session under way.
    let window = json!({ "occurrence.join_window_minutes": 120 });
    let (st, j) = w.set(0, window).await;
    assert_eq!(st, 200, "{j}");
    w.session(&q, 8, remote()).await;
    w.settle().await;
    let (st, j) = w
        .set(
            1,
            json!({
                TIMING: {
                    "session_reminder_remote_tutor_first": { "offset": { "minutes": -120 } },
                    "session_reminder_remote_family_second": { "offset": { "minutes": -10 } },
                },
                "automations.off": ["session_reminder_remote_family_first"],
            }),
        )
        .await;
    assert_eq!(st, 200, "{j}");
    let none = Sent::new();
    let mail = |m, who| want([(m, who, "email")]);
    for (at, told, what) in [
        ("2027-01-08T13:59:00Z", none.clone(), "too early"),
        (
            "2027-01-08T14:00:00Z",
            mail("hour", q.tutor),
            "TWO HOURS BEFORE",
        ),
        (
            "2027-01-08T15:00:00Z",
            none.clone(),
            "a reminder TURNED OFF",
        ),
        (
            "2027-01-08T15:30:00Z",
            mail("half_hour", q.tutor),
            "the pack's own",
        ),
        (
            "2027-01-08T15:50:00Z",
            mail("family_second", q.parent),
            "ten minutes",
        ),
    ] {
        assert_eq!(w.reminded_at(at).await, told, "the agency's times: {what}");
    }
    w.a = first;
    let both = |t, f| want([(t, p.tutor, "email"), (f, p.parent, "email")]);
    for (at, told) in [
        ("2027-01-08T14:00:00Z", none.clone()),
        ("2027-01-08T15:00:00Z", both("hour", "family_first")),
        ("2027-01-08T15:30:00Z", both("half_hour", "family_second")),
        ("2027-01-08T15:50:00Z", none),
    ] {
        assert_eq!(w.reminded_at(at).await, told, "THE PACK'S TIMES: {at}");
    }
    let all = w.s.channels.captured(w.a.tenant);
    let to = |who| {
        let of = |m: &&kernel_api::messaging::Message| m.to == who && m.channel == "email";
        all.iter().find(of).unwrap().params.to_string()
    };
    let (family, tutor) = (to(p.parent), to(p.tutor));
    assert!(
        family.contains("Cleo") && family.contains("Tom"),
        "{family}"
    );
    assert!(tutor.contains("Cleo"), "{tutor}");
    w.done().await;
}

/// Rooms that open two hours before put the session under way before its first reminders: the tutor and the family get
/// both of theirs all the same.
#[tokio::test]
async fn an_agency_whose_rooms_open_early_still_reminds_the_family_first() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let window = json!({ "occurrence.join_window_minutes": 120 });
    let (st, j) = w.set(0, window).await;
    assert_eq!(st, 200, "{j}");
    w.session(&p, 8, remote()).await;
    w.settle().await;
    for (at, tutor, family) in [
        ("2027-01-08T15:00:00Z", "hour", "family_first"),
        ("2027-01-08T15:30:00Z", "half_hour", "family_second"),
    ] {
        let told = want([(tutor, p.tutor, "email"), (family, p.parent, "email")]);
        assert_eq!(w.reminded_at(at).await, told, "ROOMS OPEN EARLY: {at}");
    }
    w.done().await;
}

/// On site, the tutor and the volunteers on civic service are reminded a day and an hour before; nobody by video, and
/// nobody of a session cancelled in between.
#[tokio::test]
async fn a_session_on_site_reminds_its_tutor_and_volunteers_until_it_is_cancelled() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let teacher = w.person(json!(["teacher"])).await;
    let (kept, dropped) = (
        w.session(&p, 8, json!({})).await,
        w.session(&p, 11, json!({})).await,
    );
    for s in [kept, dropped] {
        w.takes_part(s, p.volunteer, "active").await;
        w.takes_part(s, teacher, "active").await;
    }
    let both = |t, v| want([(t, p.tutor, "email"), (v, p.volunteer, "email")]);
    let day = both("day", "volunteers_first");
    assert_eq!(w.reminded_at("2027-01-07T15:59:00Z").await, []);
    assert_eq!(w.reminded_at("2027-01-07T16:00:00Z").await, day);
    let hour = both("site_second", "volunteers_second");
    assert_eq!(w.reminded_at("2027-01-08T15:00:00Z").await, hour);
    assert_eq!(w.reminded_at("2027-01-10T16:00:00Z").await, day);
    w.cancelled_by(w.a.admin, dropped).await;
    assert_eq!(
        w.reminded_at("2027-01-11T15:00:00Z").await,
        [],
        "a CANCELLED session is reminded of"
    );
    w.done().await;
}

/// Whoever turned the session reminders off for themselves gets none by email either, by video or on site; the people of
/// another session still have theirs.
#[tokio::test]
async fn who_turned_session_reminders_off_gets_none_by_email() {
    let Some(w) = world().await else { return };
    let (off, on) = (w.people().await, w.people().await);
    for who in [off.tutor, off.parent, off.volunteer] {
        let own = json!({ "actor_id": who, "session_reminders": false });
        w.ok(&w.token(who), "/v1/records/notification_setting", own)
            .await;
    }
    for p in [&off, &on] {
        w.session(p, 8, remote()).await;
        let on_site = w.session(p, 11, json!({})).await;
        w.takes_part(on_site, p.volunteer, "active").await;
    }
    for (at, tutor, others, who) in [
        ("2027-01-08T15:00:00Z", "hour", "family_first", on.parent),
        (
            "2027-01-08T15:30:00Z",
            "half_hour",
            "family_second",
            on.parent,
        ),
        (
            "2027-01-10T16:00:00Z",
            "day",
            "volunteers_first",
            on.volunteer,
        ),
        (
            "2027-01-11T15:00:00Z",
            "site_second",
            "volunteers_second",
            on.volunteer,
        ),
    ] {
        let theirs = want([(tutor, on.tutor, "email"), (others, who, "email")]);
        assert_eq!(w.reminded_at(at).await, theirs, "THEY TURNED IT OFF: {at}");
    }
    w.done().await;
}

/// A session planned after a reminder's time is not announced by that one, only by those still to come.
#[tokio::test]
async fn a_session_planned_late_gets_only_the_reminder_still_to_come() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let at = json!({ "set": "2027-01-08T15:20:00Z" });
    w.ok(&w.a.staff, "/test/clock", at).await;
    w.session(&p, 8, remote()).await;
    assert_eq!(
        w.reminded_at("2027-01-08T15:21:00Z").await,
        [],
        "a reminder whose hour is LONG PAST"
    );
    let second = [
        ("half_hour", p.tutor, "email"),
        ("family_second", p.parent, "email"),
    ];
    assert_eq!(w.reminded_at("2027-01-08T15:30:00Z").await, want(second));
    w.done().await;
}

/// An agency moves a reminder inside the pack's limits only.
#[tokio::test]
async fn a_reminder_moves_only_inside_the_packs_limits() {
    let Some(w) = world().await else { return };
    for (offset, ok) in [
        (json!({ "minutes": -4 }), false),
        (json!({ "minutes": -5 }), true),
        (json!({ "days": -14 }), true),
        (json!({ "days": -15 }), false),
        (json!({ "minutes": 5 }), false),
    ] {
        for id in EVERY {
            let flow = format!("session_reminder_{id}");
            let version = send(&w.s, "GET", "/v1/settings", &w.a.staff, None).await.1["version"]
                .as_i64()
                .unwrap_or(0);
            let (st, j) = w
                .set(version, json!({ TIMING: { flow: { "offset": offset } } }))
                .await;
            assert_eq!(
                st == 200,
                ok,
                "session_reminder_{id} moves OUTSIDE its limits, or not inside: {offset} {j}"
            );
            if !ok {
                assert_eq!(j["code"], "automations.timing_out_of_range", "{j}");
            }
        }
    }
    w.done().await;
}

/// Planned after a reminder's hour, on site: the day before and the hour before each have their own patience.
#[tokio::test]
async fn a_session_on_site_planned_late_is_not_announced_at_once() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let now = |at| w.ok(&w.a.staff, "/test/clock", json!({ "set": at }));
    now("2027-01-07T20:00:00Z").await;
    let next_day = w.session(&p, 8, json!({})).await;
    w.takes_part(next_day, p.volunteer, "active").await;
    let late = w.reminded_at("2027-01-07T20:01:00Z").await;
    assert_eq!(late, [], "a day before that is FOUR HOURS past");
    now("2027-01-11T15:40:00Z").await;
    let soon = w.session(&p, 11, json!({})).await;
    w.takes_part(soon, p.volunteer, "active").await;
    let late = w.reminded_at("2027-01-11T15:41:00Z").await;
    assert_eq!(late, [], "an hour before that is FORTY MINUTES past");
    w.done().await;
}

/// An email held through the night says nothing once its session has begun or has moved; the moved one gets its own.
#[tokio::test]
async fn a_reminder_held_overnight_says_nothing_out_of_date() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let quiet = json!({ "messaging.quiet_hours_channels": ["email"] });
    let (st, j) = w.set(0, quiet).await;
    assert_eq!(st, 200, "{j}");
    let at = |day: u32, more: J| {
        let mut b = json!({ "starts_at": format!("2027-01-{day:02}T07:30:00Z"), "ends_at": format!("2027-01-{day:02}T08:30:00Z") });
        let own = more.as_object().unwrap().clone();
        b.as_object_mut().unwrap().extend(own);
        b
    };
    w.session(&p, 8, at(8, remote())).await;
    let video = w.session(&p, 9, at(9, remote())).await;
    let on_site = w.session(&p, 10, at(10, json!({}))).await;
    for at in ["06:31", "07:01"] {
        let at = format!("2027-01-08T{at}:00Z");
        assert_eq!(w.reminded_at(&at).await, [], "sent in the night");
    }
    let held = "SELECT count(*) FROM deliveries WHERE state = 'pending' AND channel = 'email' \
         AND flow LIKE 'automation.session_reminder_%'";
    assert_eq!(w.db.scalar(held).await, 4, "both, to each of the two");
    assert_eq!(
        w.reminded_at("2027-01-08T08:01:00Z").await,
        [],
        "a session that HAS BEGUN is announced"
    );
    for at in ["06:31", "07:01"] {
        let at = format!("2027-01-09T{at}:00Z");
        assert_eq!(w.reminded_at(&at).await, [], "sent in the night");
    }
    w.moved(video, 9, "16:00", "17:00").await;
    let day = want([("day", p.tutor, "email")]);
    assert_eq!(
        w.reminded_at("2027-01-09T08:01:00Z").await,
        day,
        "a moved video session's OLD TIME; only the next day's reminder is due"
    );
    let first = [
        ("hour", p.tutor, "email"),
        ("family_first", p.parent, "email"),
    ];
    assert_eq!(w.reminded_at("2027-01-09T15:00:00Z").await, want(first));
    for at in ["06:31", "07:01"] {
        let at = format!("2027-01-10T{at}:00Z");
        assert_eq!(w.reminded_at(&at).await, [], "sent in the night");
    }
    w.moved(on_site, 10, "16:00", "17:00").await;
    assert_eq!(
        w.reminded_at("2027-01-10T08:01:00Z").await,
        [],
        "a moved session on site's OLD TIME"
    );
    w.done().await;
}

/// Each person once: a tutor who is the pupil's guardian as a tutor, a second tutor too, a volunteer who tutors as a
/// tutor alone.
#[tokio::test]
async fn each_person_is_reminded_once_in_their_own_role() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let child = p.child;
    w.db.exec(&format!(
        "UPDATE memberships SET children = '[\"{child}\"]' WHERE actor_id = '{}'",
        p.tutor
    ))
    .await;
    let second = w.person(json!([])).await;
    let observer = w.person(json!([])).await;
    let video = w.session(&p, 8, remote()).await;
    let on_site = w.session(&p, 11, json!({})).await;
    for s in [video, on_site] {
        w.takes_part_as("provider", s, second, "active").await;
        w.takes_part_as("observer", s, observer, "active").await;
    }
    w.takes_part_as("provider", on_site, p.volunteer, "active")
        .await;
    let got = w.reminded_at("2027-01-08T15:00:00Z").await;
    let to = |who| got.iter().filter(|m| m.1 == who).count();
    assert_eq!(to(p.tutor), 1, "a tutor who is a GUARDIAN is told twice");
    assert_eq!(to(observer), 0, "who only WATCHES is told as a tutor");
    let video = [
        ("hour", p.tutor, "email"),
        ("hour", second, "email"),
        ("family_first", p.parent, "email"),
    ];
    assert_eq!(got, want(video));
    let day = [p.tutor, second, p.volunteer].map(|who| ("day", who, "email"));
    assert_eq!(
        w.reminded_at("2027-01-10T16:00:00Z").await,
        want(day),
        "a volunteer who TUTORS is told twice"
    );
    w.done().await;
}

/// The agency moves its first reminders from an hour to half an hour before, then a session comes forward by half an
/// hour: they fall on the instant the change had emptied, and still go.
#[tokio::test]
async fn a_session_moved_onto_a_reminders_old_instant_still_has_it() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let s = w.session(&p, 8, remote()).await;
    w.settle().await;
    let half = json!({ "offset": { "minutes": -30 } });
    let timing = json!({ TIMING: { "session_reminder_remote_tutor_first": half,
        "session_reminder_remote_family_first": half } });
    let (st, j) = w.set(0, timing).await;
    assert_eq!(st, 200, "{j}");
    w.moved(s, 8, "15:30", "16:30").await;
    let all = [
        ("hour", p.tutor, "email"),
        ("half_hour", p.tutor, "email"),
        ("family_first", p.parent, "email"),
        ("family_second", p.parent, "email"),
    ];
    assert_eq!(
        w.reminded_at("2027-01-08T15:00:00Z").await,
        want(all),
        "a reminder is LOST to its old instant"
    );
    assert_eq!(w.reminded_at("2027-01-08T15:29:00Z").await, [], "twice");
    w.done().await;
}

/// Held through the night, a reminder of a session cancelled meanwhile says nothing in the morning, though the session
/// had not begun: of the day before and of the hour before, on site and by video.
#[tokio::test]
async fn a_reminder_held_overnight_forgets_a_cancelled_session() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let quiet = json!({ "messaging.quiet_hours_channels": ["email"] });
    let (st, j) = w.set(0, quiet).await;
    assert_eq!(st, 200, "{j}");
    let at = |day: u32, from: &str, to: &str, mode: &str| {
        json!({ "starts_at": format!("2027-01-{day:02}T{from}:00Z"), "ends_at": format!("2027-01-{day:02}T{to}:00Z"),
            "delivery_mode": mode })
    };
    for (day, session, held, count, what) in [
        (
            12,
            at(12, "05:30", "06:30", "in_person"),
            vec!["11T05:31"],
            2,
            "A DAY BEFORE ON SITE",
        ),
        (
            14,
            at(14, "08:15", "09:15", "in_person"),
            vec!["14T07:16"],
            2,
            "AN HOUR BEFORE ON SITE",
        ),
        (
            16,
            at(16, "08:15", "09:15", "remote"),
            vec!["16T07:16", "16T07:46"],
            4,
            "BY VIDEO",
        ),
    ] {
        let s = w.session(&p, day, session).await;
        w.takes_part(s, p.volunteer, "active").await;
        // What was due by daylight the day before has gone.
        w.reminded_at(&format!("2027-01-{:02}T09:00:00Z", day - 2))
            .await;
        if held[0].starts_with(&day.to_string()) {
            w.reminded_at(&format!("2027-01-{:02}T09:00:00Z", day - 1))
                .await;
        }
        for at in &held {
            let told = w.reminded_at(&format!("2027-01-{at}:00Z")).await;
            assert_eq!(told, [], "sent in the night: {what}");
        }
        let waits = "SELECT count(*) FROM deliveries WHERE state = 'pending' AND channel = 'email'";
        assert_eq!(w.db.scalar(waits).await, count, "held: {what}");
        w.cancelled_by(w.a.admin, s).await;
        let morning = format!("2027-01-{}T08:01:00Z", &held[0][..2]);
        if let Some((reminder, ..)) = w.reminded_at(&morning).await.first() {
            panic!("{reminder} is sent of a session CANCELLED OVERNIGHT");
        }
    }
    w.done().await;
}
