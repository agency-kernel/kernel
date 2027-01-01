//! The emails beside the messages in the app for what is given by video (k-session-emails): planned, moved, missed, a
//! series, a new pair and its end. Who gets which, each with a text of their own, and who gets none.
use super::*;

/// What only the emails of these steps say; the messages in the app have tests of their own.
fn emails(sent: Sent) -> Sent {
    sent.into_iter().filter(|m| m.2 == "email").collect()
}

fn remote() -> J {
    json!({ "delivery_mode": "remote" })
}

impl W {
    /// What is emailed while `run` runs and its jobs end.
    async fn mailed(&self, run: impl Future<Output = ()>) -> Sent {
        self.settle().await;
        let before = self.s.channels.captured(self.a.tenant).len();
        run.await;
        self.settle().await;
        let all = self.s.channels.captured(self.a.tenant);
        let new = all[before..].iter().map(|m| {
            let name = m.template.strip_prefix("message.").unwrap();
            (name.to_string(), m.to, m.channel.clone())
        });
        emails(sorted(new.collect()))
    }

    /// The values of the last email of this template sent to `who`.
    fn values(&self, template: &str, who: Uuid) -> String {
        let all = self.s.channels.captured(self.a.tenant);
        let of = |m: &&kernel_api::messaging::Message| {
            m.to == who && m.channel == "email" && m.template == format!("message.{template}")
        };
        all.iter().rfind(of).unwrap().params.to_string()
    }

    async fn clock(&self, at: &str) {
        self.ok(&self.a.staff, "/test/clock", json!({ "set": at }))
            .await;
    }

    async fn pair(&self, p: &People, mode: &str, starts_on: &str, referent: Uuid) -> Uuid {
        self.pair_by(&self.a.staff, p, (mode, starts_on), referent)
            .await
    }

    async fn pair_by(
        &self,
        tok: &str,
        p: &People,
        (mode, starts_on): (&str, &str),
        referent: Uuid,
    ) -> Uuid {
        let name = json!({ "name": Uuid::new_v4() });
        let help = self
            .ok(&self.a.staff, "/v1/records/service_type", name)
            .await;
        let b = json!({ "site_id": self.a.site, "title": "Maths", "service_type_id": help["id"], "delivery_mode": mode,
            "provider_id": p.tutor, "beneficiary_id": p.child, "starts_on": starts_on, "referent_id": referent });
        id(&self.ok(tok, "/v1/records/engagement", b).await["id"])
    }

    async fn moved_by(&self, who: Uuid, session: Uuid, day: u32) -> Sent {
        let to = json!({ "inputs": { "starts_at": format!("2027-01-{day:02}T16:00:00Z"),
            "ends_at": format!("2027-01-{day:02}T17:00:00Z"), "reason": "schedule_change" } });
        let path = format!("/v1/commands/occurrences/{session}/move");
        self.mailed(async {
            self.ok(&self.token(who), &path, to).await;
        })
        .await
    }
}

/// Planned: the family and the tutor; on site the tutor alone, in a text of its own. Not one entered after it took
/// place, which is not announced as missed either. The tutor's text names the pupil, the family's both.
#[tokio::test]
async fn a_remote_session_is_announced_to_the_family_and_the_tutor() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let both = want([
        ("occurrence.planned_family", p.parent, "email"),
        ("occurrence.planned_provider", p.tutor, "email"),
    ]);
    let at_site = want([("occurrence.planned_provider_site", p.tutor, "email")]);
    for (day, more, told, what) in [
        (8, remote(), both, "by video"),
        (9, json!({}), at_site, "ON SITE"),
        (1, remote(), Sent::new(), "one PAST"),
        (
            2,
            json!({ "starts_at": "2026-12-30T16:00:00Z", "ends_at": "2026-12-30T17:00:00Z" }),
            Sent::new(),
            "one PAST at a school",
        ),
    ] {
        let sent = w
            .mailed(async {
                w.session(&p, day, more).await;
            })
            .await;
        assert_eq!(sent, told, "a session planned, {what}");
    }
    let missed = "SELECT count(*) FROM occurrences WHERE status = 'missed'";
    assert_eq!(w.db.scalar(missed).await, 2, "the two entered late");
    // Entered late too, with one of the two there: the other is not told they missed it.
    for (day, there, absent) in [(29, p.tutor, "PUPIL"), (28, p.child, "TUTOR")] {
        let at = |h: u32| format!("2026-12-{day}T{h}:00:00Z");
        let past = json!({ "delivery_mode": "remote", "starts_at": at(16), "ends_at": at(17) });
        let sent = w
            .mailed(async {
                let session = w.session(&p, 1, past).await;
                let b = json!({ "occurrence_id": session, "party_id": there, "at": at(16) });
                w.ok(&w.a.staff, "/test/webhooks/joined", b).await;
            })
            .await;
        let missed = sent.iter().filter(|m| m.0.starts_with("occurrence.missed"));
        assert_eq!(missed.count(), 0, "one PAST, the {absent} absent: {sent:?}");
    }
    let one = "SELECT count(*) FROM occurrences WHERE status IN ('beneficiary_absent', 'provider_absent')";
    assert_eq!(w.db.scalar(one).await, 2, "one was there at each");
    let dead = "SELECT count(*) FROM jobs WHERE state = 'dead'";
    assert_eq!(w.db.scalar(dead).await, 0, "a condition that fails");
    let family = w.values("occurrence.planned_family", p.parent);
    assert!(
        family.contains("Cleo") && family.contains("Tom"),
        "{family}"
    );
    let tutor = w.values("occurrence.planned_provider", p.tutor);
    assert!(tutor.contains("Cleo"), "{tutor}");
    w.done().await;
}

/// Moved: the family and the tutor, but whoever moved it. On site: the tutor and the volunteers of the roster.
#[tokio::test]
async fn a_moved_remote_session_is_told_to_all_but_whoever_moved_it() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let (video, site) = (
        w.session(&p, 8, remote()).await,
        w.session(&p, 9, json!({})).await,
    );
    w.takes_part(site, p.volunteer, "active").await;
    let family = ("occurrence.moved_family", p.parent, "email");
    let tutor = ("occurrence.moved_provider", p.tutor, "email");
    let by_staff = w.moved_by(w.a.admin, video, 12).await;
    assert_eq!(by_staff, want([family, tutor]), "moved by staff");
    let on_site = w.moved_by(w.a.admin, site, 13).await;
    let site_tutor = ("occurrence.moved_provider_site", p.tutor, "email");
    let volunteer = ("occurrence.moved_volunteer", p.volunteer, "email");
    assert_eq!(on_site, want([site_tutor, volunteer]), "moved ON SITE");
    w.coordinates(p.tutor).await;
    let own = w.moved_by(p.tutor, site, 15).await;
    assert_eq!(own, want([volunteer]), "the tutor MOVED it at the school");
    let own = w.moved_by(p.tutor, video, 14).await;
    assert_eq!(own, want([family]), "the tutor MOVED it");
    w.done().await;
}

/// Missed: the one who was absent, both when both were, and the coordinators of the site each time. Never on site.
#[tokio::test]
async fn a_missed_remote_session_is_told_to_the_absent_and_the_coordinators() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let staff = ("occurrence.missed_staff", w.a.admin, "email");
    let family = ("occurrence.missed_family", p.parent, "email");
    let tutor = ("occurrence.missed_by_provider", p.tutor, "email");
    let family_too = ("occurrence.missed_both_family", p.parent, "email");
    let tutor_too = ("occurrence.missed_both_provider", p.tutor, "email");
    for (day, mode, there, told, what) in [
        (
            8,
            "remote",
            vec![p.tutor],
            want([family, staff]),
            "the PUPIL was absent",
        ),
        (
            9,
            "remote",
            vec![p.child],
            want([tutor, staff]),
            "the TUTOR was absent",
        ),
        (
            10,
            "remote",
            vec![],
            want([family_too, tutor_too, staff]),
            "BOTH were absent",
        ),
        (11, "in_person", vec![], Sent::new(), "ON SITE"),
    ] {
        let session = w.session(&p, day, json!({ "delivery_mode": mode })).await;
        w.clock(&format!("2027-01-{day:02}T16:01:00Z")).await;
        w.settle().await;
        let sent = w
            .mailed(async {
                for who in there {
                    let b = json!({ "occurrence_id": session, "party_id": who,
                        "at": format!("2027-01-{day:02}T16:01:00Z") });
                    w.ok(&w.a.staff, "/test/webhooks/joined", b).await;
                }
                w.settle().await;
                w.clock(&format!("2027-01-{day:02}T20:00:00Z")).await;
            })
            .await;
        // The tutor who was there alone is asked whether it took place.
        let ask = ("occurrence.confirm_attendance_email", p.tutor, "email");
        let asked = sent.iter().filter(|m| m.0 == ask.0);
        let asked: Sent = asked.cloned().collect();
        let due = if what == "the PUPIL was absent" {
            want([ask])
        } else {
            Sent::new()
        };
        assert_eq!(asked, due, "ASKED whether it took place: {what}");
        let missed: Sent = sent
            .into_iter()
            .filter(|m| m.0.starts_with("occurrence.missed"))
            .collect();
        assert_eq!(missed, told, "a missed session: {what}");
    }
    w.done().await;
}

/// A series is announced once, not session by session, nor again when the rest of it is edited; at a school to its tutor
/// alone. A series of meetings is not: it has no pupil.
#[tokio::test]
async fn a_remote_series_is_announced_once() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let both = want([
        ("series.planned_family", p.parent, "email"),
        ("series.planned_provider", p.tutor, "email"),
    ]);
    let (_, period) = send(&w.s, "GET", "/v1/periods", &w.a.staff, None).await;
    let named = |p: &&J| p["name"] == "2026-2027";
    let period = &period["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(named)
        .unwrap()["id"];
    let at_site = want([("series.planned_provider_site", p.tutor, "email")]);
    for (day, mode, told) in [(11, "remote", both), (12, "in_person", at_site)] {
        let b = json!({ "site_id": w.a.site, "provider_id": p.tutor, "beneficiary_id": p.child, "period_id": period,
            "title": "French", "starts_at": format!("2027-01-{day}T16:00:00Z"), "time_zone": "Europe/Paris",
            "rrule": "FREQ=WEEKLY", "duration_minutes": 60, "until_on": "2027-01-29", "roster": [], "delivery_mode": mode });
        let mut series = J::Null;
        let sent = w
            .mailed(async {
                series = w.ok(&w.a.staff, "/v1/series", b).await;
            })
            .await;
        assert_eq!(sent, told, "a series, {mode}");
        let second = format!(
            "/v1/occurrences/{}/edit",
            series["occurrences"][1]["id"].as_str().unwrap()
        );
        let rest = json!({ "scope": "following", "local_time": "18:00:00" });
        let sent = w
            .mailed(async {
                w.ok(&w.a.staff, &second, rest).await;
            })
            .await;
        let again = sent.iter().filter(|m| m.0.starts_with("series.planned"));
        assert_eq!(again.count(), 0, "the REST of a series, {mode}: {sent:?}");
    }
    let split = "SELECT count(*) FROM series WHERE split_from IS NOT NULL";
    assert_eq!(w.db.scalar(split).await, 2, "both were split");
    let meetings = json!({ "site_id": w.a.site, "provider_id": p.tutor, "period_id": period, "title": "Tutors' meeting",
        "starts_at": "2027-01-13T10:00:00Z", "time_zone": "Europe/Paris", "duration_minutes": 60, "kind": "meeting",
        "meeting_type": "collective", "audience": "tutors", "max_participants": 30, "organisers": [p.tutor],
        "rrule": "FREQ=WEEKLY", "until_on": "2027-01-29", "roster": [], "delivery_mode": "in_person" });
    let sent = w
        .mailed(async {
            w.ok(&w.a.staff, "/v1/series", meetings).await;
        })
        .await;
    assert_eq!(sent, Sent::new(), "a series of MEETINGS names a pupil");
    w.done().await;
}

/// A new pair and its end: the family, the tutor and the pair's referent, who alone among staff follows it. Not a pair
/// on site; of one an agency loads long after it began, the end only.
#[tokio::test]
async fn a_remote_pair_is_told_to_its_people_and_its_referent() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let referent = w.person(json!([])).await;
    let all = |what: &str| {
        let [f, t, s] = ["family", "provider", "staff"].map(|who| format!("pair.{what}_{who}"));
        want([
            (&f, p.parent, "email"),
            (&t, p.tutor, "email"),
            (&s, referent, "email"),
        ])
    };
    for (mode, starts_on, new, ended, what) in [
        (
            "remote",
            "2027-01-04",
            all("matched"),
            all("ended"),
            "by video",
        ),
        (
            "remote",
            "2026-09-01",
            Sent::new(),
            all("ended"),
            "begun LONG AGO",
        ),
        (
            "in_person",
            "2027-01-04",
            Sent::new(),
            Sent::new(),
            "ON SITE",
        ),
    ] {
        let mut pair = Uuid::nil();
        let sent = w
            .mailed(async {
                pair = w.pair(&p, mode, starts_on, referent).await;
            })
            .await;
        assert_eq!(sent, new, "a new pair, {what}");
        let path = format!("/v1/records/engagement/{pair}/end_pair");
        let why = json!({ "inputs": { "end_kind": "completed" } });
        let sent = w
            .mailed(async {
                w.ok(&w.a.staff, &path, why).await;
            })
            .await;
        assert_eq!(sent, ended, "the end of a pair, {what}");
    }
    for (t, who) in [
        ("pair.ended_family", p.parent),
        ("pair.ended_staff", referent),
    ] {
        let said = w.values(t, who);
        assert!(said.contains("Cleo") && said.contains("Tom"), "{t}: {said}");
    }
    let tutor = w.values("pair.ended_provider", p.tutor);
    assert!(tutor.contains("Cleo"), "a tutor reads no NAME: {tutor}");
    // A referent who makes and ends the pair themself.
    w.coordinates(referent).await;
    let tok = w.token(referent);
    let mut pair = Uuid::nil();
    let made = w
        .mailed(async {
            pair = w
                .pair_by(&tok, &p, ("remote", "2027-01-04"), referent)
                .await;
        })
        .await;
    let to_them = |sent: &Sent| sent.iter().filter(|m| m.1 == referent).count();
    assert_eq!(
        (made.len(), to_them(&made)),
        (2, 0),
        "the referent MADE the pair"
    );
    let path = format!("/v1/records/engagement/{pair}/end_pair");
    let why = json!({ "inputs": { "end_kind": "completed" } });
    let ended = w
        .mailed(async {
            w.ok(&tok, &path, why).await;
        })
        .await;
    assert_eq!(
        (ended.len(), to_them(&ended)),
        (2, 0),
        "the referent ENDED the pair"
    );
    w.done().await;
}

/// A tutor who is a guardian of the pupil gets the tutor's text alone; a pupil with no guardian gets the family's.
#[tokio::test]
async fn nobody_is_emailed_twice_and_a_pupil_alone_is_written_to() {
    let Some(w) = world().await else { return };
    let mut p = w.people().await;
    let guards = format!(
        "UPDATE memberships SET children = '[\"{}\"]' WHERE actor_id = '{}'",
        p.child, p.tutor
    );
    w.db.exec(&guards).await;
    let family = |who| ("occurrence.planned_family", who, "email");
    let tutor = ("occurrence.planned_provider", p.tutor, "email");
    let planned = async |p: &People, day| {
        w.mailed(async {
            w.session(p, day, remote()).await;
        })
        .await
    };
    let own = planned(&p, 8).await;
    assert_eq!(
        own,
        want([family(p.parent), tutor]),
        "a tutor of their OWN CHILD"
    );
    p.child = Uuid::new_v4();
    w.db.bootstrap_member(w.a.tenant, ActorId(p.child), w.a.site, "learner", &[])
        .await;
    w.record(p.child, ("learner", "Ada", "active"), json!([]))
        .await;
    w.reach(p.child).await;
    let alone = planned(&p, 9).await;
    assert_eq!(
        alone,
        want([family(p.child), tutor]),
        "a pupil with NO GUARDIAN"
    );
    w.done().await;
}

/// The referent of the session's pair has a copy of a move and of a cancel once their agency asks for it; not of what
/// they did themself, and not when they may not see the session.
#[tokio::test]
async fn a_referent_has_a_copy_once_the_agency_asks() {
    let Some(w) = world().await else { return };
    let p = w.people().await;
    let referent = w.person(json!([])).await;
    let pair = w.pair(&p, "remote", "2027-01-04", referent).await;
    let more = json!({ "delivery_mode": "remote", "engagement_id": pair });
    let first = w.session(&p, 8, more.clone()).await;
    let second = w.session(&p, 9, more).await;
    let copies = |sent: Sent| -> Sent {
        let to_them = sent.into_iter().filter(|m| m.1 == referent);
        to_them.collect()
    };
    let admin = w.a.admin;
    let ask = async |on: J| {
        let ctx = kernel_api::RequestCtx::user(w.a.tenant, ActorId(admin));
        let kernel = w.s.kernel.clone();
        kernel
            .set_tenant_setting(&ctx, "messaging.channels", on)
            .await
            .unwrap();
    };
    let on = json!({ "message.occurrence.moved_copy": { "email": "email" },
        "message.occurrence.cancelled_copy": { "email": "email" } });
    ask(on.clone()).await;
    let unseen = copies(w.moved_by(admin, first, 11).await);
    assert_eq!(unseen, [], "a copy of a session they MAY NOT SEE");
    w.coordinates(referent).await;
    ask(json!({})).await;
    let unasked = copies(w.moved_by(admin, first, 12).await);
    assert_eq!(unasked, [], "a REFERENT's copy nobody asked for");
    ask(on).await;
    let moved = copies(w.moved_by(admin, first, 13).await);
    let copy = |what: &str| want([(what, referent, "email")]);
    assert_eq!(moved, copy("occurrence.moved_copy"), "the copy of a MOVE");
    let own = copies(w.moved_by(referent, first, 14).await);
    assert_eq!(own, [], "the referent MOVED it");
    let cancelled = copies(w.cancelled_by(admin, first).await);
    assert_eq!(cancelled, copy("cancelled_copy"), "the copy of a CANCEL");
    let own = copies(w.cancelled_by(referent, second).await);
    assert_eq!(own, [], "the referent CANCELLED it");
    w.done().await;
}
