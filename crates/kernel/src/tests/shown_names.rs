//! Names shown to the people a record names (a lookup's `shown_to`, ADR 004), with the tutoring pack as it ships: a
//! pupil and their guardian read the tutor's name on their sessions and pairs, the tutor reads the pupil's, and nobody
//! else reads more than their own view of the person gives them.
use kernel_api::{ActorId, ListQuery, PortError, RecordId, Records, RequestCtx, Value};
use uuid::Uuid;

use super::notify_recipients::{Agency, W, world_on};

async fn person(w: &W, a: &Agency, site: Uuid, actor: Uuid, kind: &str, first: &str) -> Uuid {
    let id = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, email, phone) \
         VALUES ('{}', '{id}', '{site}', '{first}', 'Doe', '{kind}', '{actor}', '{first}@example.test', '+15550100')",
        a.id.0
    ))
    .await;
    id
}

/// The names `who` reads on a record, `None` when they may not read the record: `[tutor, pupil]`.
async fn names(w: &W, a: &Agency, who: Uuid, entity: &str, id: Uuid) -> Option<[String; 2]> {
    let ctx = RequestCtx::user(a.id, ActorId(who));
    let one = match w.k.read_detail(&ctx, entity, RecordId(id), false).await {
        Ok(r) => r,
        Err(PortError::NotFound | PortError::Forbidden) => return None,
        Err(e) => panic!("{e:?}"),
    };
    Some(
        ["provider_label", "beneficiary_label"].map(|l| match &one[l] {
            Value::Text(t) => t.clone(),
            _ => "-".into(),
        }),
    )
}

#[tokio::test]
async fn a_record_names_its_people_to_each_other_and_to_nobody_else() {
    let Some(w) = world_on(manifest::tutoring()).await else {
        return;
    };
    let a = w.agency().await;
    let s = w.session(&a).await;
    let [
        guardian,
        substitute,
        referent,
        other_tutor,
        other_pupil,
        other_guardian,
    ] = [(); 6].map(|_| Uuid::new_v4());
    let pair = Uuid::now_v7();
    let kind = Uuid::now_v7();
    // The session starts within the day, so its substitute may view it; the pair is over, so its tutor no longer reads
    // the pupil's own record.
    w.db.exec(&format!(
        "UPDATE occurrences SET substitute_id = '{substitute}', starts_at = starts_at - interval '47 hours', \
           ends_at = ends_at - interval '47 hours' WHERE id = '{}'; \
         INSERT INTO service_types (tenant_id, id, name, status) VALUES ('{t}', '{kind}', 'Tutoring', 'active'); \
         INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, \
           referent_id, starts_on, status) \
         VALUES ('{t}', '{pair}', '{}', 'Pair', '{kind}', '{}', '{}', '{referent}', '2026-12-01', 'ended')",
        s.id,
        a.here,
        s.provider,
        s.beneficiary,
        t = a.id.0,
    ))
    .await;
    // The tutor's own record is at the other school, out of a one-school coordinator's scope.
    let tutor_record = person(&w, &a, a.there, s.provider, "tutor", "Ann").await;
    let pupil_record = person(&w, &a, a.here, s.beneficiary, "learner", "Bob").await;
    for (who, role) in [
        (s.provider, "tutor"),
        (substitute, "tutor"),
        (other_tutor, "tutor"),
        (s.beneficiary, "learner"),
        (other_pupil, "learner"),
        (referent, "referent"),
    ] {
        w.db.bootstrap_member(a.id, ActorId(who), a.here, role, &[])
            .await;
    }
    for (who, child) in [(guardian, s.beneficiary), (other_guardian, other_pupil)] {
        w.db.add_guardian(a.id, ActorId(who), a.here, &[child])
            .await;
    }
    let coordinator = w.member(&a, "coordinator", a.here, &[a.here]).await;

    let (both, neither) = (Some(["Ann Doe", "Bob Doe"]), Some(["-", "-"]));
    for (who, whose, session, on_pair) in [
        (s.beneficiary, "the pupil", both, both),
        (guardian, "their guardian", both, both),
        (substitute, "a substitute", neither, None),
        (referent, "the pair's referent", None, both),
        // Their own record is at a school they have no seat in, so only the pupil's name shows (as today).
        (
            s.provider,
            "the tutor",
            Some(["-", "Bob Doe"]),
            Some(["-", "Bob Doe"]),
        ),
        (
            coordinator,
            "a coordinator of the pupil's school only",
            Some(["-", "Bob Doe"]),
            Some(["-", "Bob Doe"]),
        ),
        (a.admin.0, "a coordinator of both", both, both),
        (other_tutor, "another tutor", None, None),
        (other_pupil, "another pupil", None, None),
        (other_guardian, "another family", None, None),
    ] {
        for (entity, id, want) in [
            ("occurrences", s.id, session),
            ("engagements", pair, on_pair),
        ] {
            let got = names(&w, &a, who, entity, id).await;
            let want = want.map(|n| n.map(String::from));
            assert_eq!(got, want, "{whose} on {entity}");
        }
    }

    // The series the session could come from: the same names for the same people; its site's coordinator as before.
    let series = super::session_messages::series(&w, &a, &s, "2026-12-08T15:00:00Z", None).await;
    let pupil_only = Some(["-", "Bob Doe"]);
    for (who, whose, want) in [
        (s.beneficiary, "the pupil", both),
        (guardian, "their guardian", both),
        (s.provider, "the tutor", pupil_only),
        (
            coordinator,
            "a coordinator of the pupil's school only",
            pupil_only,
        ),
        (substitute, "a substitute", None),
        (referent, "the pair's referent", None),
        (other_pupil, "another pupil", None),
        (other_guardian, "another family", None),
    ] {
        let got = names(&w, &a, who, "series", series).await;
        let want = want.map(|n| n.map(String::from));
        assert_eq!(got, want, "{whose} on a series");
    }

    // The name is all they gain: the person's own record stays closed, by id and in the list.
    for (who, record) in [
        (s.beneficiary, tutor_record),
        (guardian, tutor_record),
        (s.provider, pupil_record),
    ] {
        let ctx = RequestCtx::user(a.id, ActorId(who));
        let one =
            w.k.read_detail(&ctx, "individuals", RecordId(record), false);
        assert!(
            matches!(one.await, Err(PortError::NotFound)),
            "the record opens"
        );
        let all = w.k.list(&ctx, "individuals", ListQuery::default()).await;
        let all = all.unwrap();
        assert!(
            all.iter().all(|r| r["id"] != Value::Uuid(record)),
            "the record is listed"
        );
    }
    w.db.drop_db().await;
}

/// Whoever creates sessions and pairs chooses the people on them, so naming oneself beside someone shows no name: not
/// to a coordinator, not to one who is also a tutor and a learner, nor to someone named in a role they do not
/// hold. The pupil and the tutor are of the other school, and the pairs are over (a live pair lets a tutor read their
/// pupil's record by its own rule).
#[tokio::test]
async fn naming_oneself_on_a_record_shows_no_name() {
    let Some(w) = world_on(manifest::tutoring()).await else {
        return;
    };
    let a = w.agency().await;
    // Only the entries for the tutor and the pupil are looked at: this agency's referents read no name.
    let admin = RequestCtx::user(a.id, a.admin);
    let none = serde_json::json!([]);
    w.k.set_tenant_setting(&admin, "names.supervisor_sees", none)
        .await
        .unwrap();
    let [tutor, pupil, referent] = [(); 3].map(|_| Uuid::new_v4());
    person(&w, &a, a.there, tutor, "tutor", "Ann").await;
    person(&w, &a, a.there, pupil, "learner", "Bob").await;
    let plain = w.member(&a, "coordinator", a.here, &[a.here]).await;
    let both = w.member(&a, "coordinator", a.here, &[a.here]).await;
    for role in ["tutor", "learner"] {
        w.db.bootstrap_member(a.id, ActorId(both), a.here, role, &[])
            .await;
    }
    w.db.bootstrap_member(a.id, ActorId(referent), a.here, "referent", &[])
        .await;
    let kind = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO service_types (tenant_id, id, name, status) VALUES ('{}', '{kind}', 'Tutoring', 'active')",
        a.id.0
    ))
    .await;
    for (who, whose, as_tutor, as_pupil) in [
        (plain, "a coordinator", true, true),
        (both, "a coordinator who is also a tutor", true, true),
        (referent, "a referent named as the tutor", true, false),
    ] {
        let mut named = vec![];
        if as_tutor {
            named.push((who, pupil));
        }
        if as_pupil {
            named.push((tutor, who));
        }
        for (provider, beneficiary) in named {
            let s = w.session(&a).await;
            w.db.exec(&format!(
                "UPDATE occurrences SET provider_id = '{provider}', beneficiary_id = '{beneficiary}' WHERE id = '{}'",
                s.id
            ))
            .await;
            let pair = Uuid::now_v7();
            w.db.exec(&format!(
                "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, \
                   referent_id, starts_on, status) \
                 VALUES ('{}', '{pair}', '{}', 'Pair', '{kind}', '{provider}', '{beneficiary}', '{who}', '2026-12-01', \
                   'ended')",
                a.id.0, a.here
            ))
            .await;
            let mut read = 0;
            for (entity, id) in [("occurrences", s.id), ("engagements", pair)] {
                let Some(got) = names(&w, &a, who, entity, id).await else {
                    continue;
                };
                read += 1;
                assert_eq!(got, ["-", "-"].map(String::from), "{whose} on {entity}");
            }
            assert!(read > 0, "{whose} reads neither record: nothing is tested");
        }
    }
    w.db.drop_db().await;
}

/// Each agency decides: how long its tutors read a pupil's name after the end, and whose names a referent and a
/// substitute read. No setting opens a record, and one agency's settings change nothing in another.
#[tokio::test]
async fn an_agency_s_settings_decide_who_reads_a_name() {
    let Some(w) = world_on(manifest::tutoring()).await else {
        return;
    };
    let (a, other) = (w.agency().await, w.agency().await);
    let mut there = vec![];
    for g in [&a, &other] {
        let s = w.session(g).await;
        let [substitute, referent] = [(); 2].map(|_| Uuid::new_v4());
        let (pair, kind) = (Uuid::now_v7(), Uuid::now_v7());
        // It is noon on 1 December: the session was over at noon the day before, and so was the pair.
        w.db.exec(&format!(
            "UPDATE occurrences SET substitute_id = '{substitute}', starts_at = '2026-11-30T11:00Z', \
               ends_at = '2026-11-30T12:00Z' WHERE id = '{}'; \
             INSERT INTO service_types (tenant_id, id, name, status) VALUES ('{t}', '{kind}', 'Tutoring', 'active'); \
             INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, \
               referent_id, starts_on, status, ended_at) \
             VALUES ('{t}', '{pair}', '{}', 'Pair', '{kind}', '{}', '{}', '{referent}', '2026-11-01', 'ended', \
               '2026-11-30T12:00Z')",
            s.id,
            g.here,
            s.provider,
            s.beneficiary,
            t = g.id.0,
        ))
        .await;
        person(&w, g, g.there, s.provider, "tutor", "Ann").await;
        person(&w, g, g.here, s.beneficiary, "learner", "Bob").await;
        for (who, role) in [
            (s.provider, "tutor"),
            (substitute, "tutor"),
            (referent, "referent"),
        ] {
            w.db.bootstrap_member(g.id, ActorId(who), g.here, role, &[])
                .await;
        }
        there.push((s, substitute, referent, pair));
    }
    let set = async |key: &str, v: serde_json::Value| {
        let ctx = RequestCtx::user(a.id, a.admin);
        w.k.set_tenant_setting(&ctx, key, v).await.unwrap();
    };
    let read = async |g: &Agency, who: Uuid, entity: &str, id: Uuid| {
        let got = names(&w, g, who, entity, id).await;
        got.map(|n| n.map(|v| v.replace(" Doe", "")).join(" "))
    };
    let (s, substitute, referent, pair) = &there[0];
    let (s2, substitute2, referent2, pair2) = &there[1];

    // The tutor, a day after the end.
    for (days, want) in [
        (-1, "- Bob"),
        (0, "- -"),
        (1, "- -"),
        (2, "- Bob"),
        (3650, "- Bob"),
    ] {
        set("names.provider_past_days", days.into()).await;
        for (entity, id) in [("occurrences", s.id), ("engagements", *pair)] {
            let got = read(&a, s.provider, entity, id).await;
            assert_eq!(got.as_deref(), Some(want), "{days} days after, {entity}");
        }
    }
    set("names.provider_past_days", 0.into()).await;
    for (entity, id) in [("occurrences", s2.id), ("engagements", *pair2)] {
        let got = read(&other, s2.provider, entity, id).await;
        assert_eq!(got.as_deref(), Some("- Bob"), "another agency's setting");
    }
    // A pair still under way has no end yet: the limit has not started.
    w.db.exec(&format!(
        "UPDATE engagements SET status = 'active', ended_at = NULL WHERE id = '{pair}'"
    ))
    .await;
    let got = read(&a, s.provider, "engagements", *pair).await;
    assert_eq!(got.as_deref(), Some("- Bob"), "a pair with no end yet");

    // The referent, on the pair only: its sessions are not theirs to open.
    for (list, want) in [
        (vec!["beneficiary", "provider"], "Ann Bob"),
        (vec!["beneficiary"], "- Bob"),
        (vec!["provider"], "Ann -"),
        (vec![], "- -"),
    ] {
        set("names.supervisor_sees", serde_json::json!(list)).await;
        let got = read(&a, *referent, "engagements", *pair).await;
        assert_eq!(got.as_deref(), Some(want), "a referent with {list:?}");
        let on_session = read(&a, *referent, "occurrences", s.id).await;
        assert_eq!(on_session, None, "a referent opens a session");
    }
    let got = read(&other, *referent2, "engagements", *pair2).await;
    assert_eq!(got.as_deref(), Some("Ann Bob"), "another agency's referent");

    // The substitute of a session that starts in five hours.
    for id in [s.id, s2.id] {
        w.db.exec(&format!(
            "UPDATE occurrences SET starts_at = '2026-12-01T17:00Z', ends_at = '2026-12-01T18:00Z' WHERE id = '{id}'"
        ))
        .await;
    }
    for (list, hours, want) in [
        (vec![], 24, "- -"),
        (vec!["beneficiary"], 24, "- Bob"),
        (vec!["provider"], 24, "Ann -"),
        (vec!["beneficiary", "provider"], 5, "Ann Bob"),
        (vec!["beneficiary", "provider"], 4, "- -"),
        (vec!["beneficiary", "provider"], 0, "- -"),
    ] {
        set("names.substitute_sees", serde_json::json!(list)).await;
        set("names.substitute_window_hours", hours.into()).await;
        let got = read(&a, *substitute, "occurrences", s.id).await;
        assert_eq!(
            got.as_deref(),
            Some(want),
            "a substitute with {list:?}, {hours} h"
        );
    }
    let got = read(&other, *substitute2, "occurrences", s2.id).await;
    assert_eq!(got.as_deref(), Some("- -"), "another agency's substitute");

    // Bounds.
    let ctx = RequestCtx::user(a.id, a.admin);
    for (key, v) in [
        ("names.provider_past_days", serde_json::json!(-2)),
        ("names.provider_past_days", 3651.into()),
        ("names.substitute_window_hours", 25.into()),
        ("names.substitute_window_hours", serde_json::json!(-1)),
        ("names.supervisor_sees", serde_json::json!(["guardian"])),
        ("names.substitute_sees", serde_json::json!(["everyone"])),
    ] {
        let r = w.k.set_tenant_setting(&ctx, key, v.clone()).await;
        assert!(r.is_err(), "{key} takes {v}");
    }
    w.db.drop_db().await;
}

/// The limit on past names counts from a series' real end: its last local day or its period's end, whichever is first,
/// and an ended series is over whatever its dates say. It is noon in UTC on 1 December.
#[tokio::test]
async fn a_series_that_is_over_keeps_no_name() {
    let Some(w) = world_on(manifest::tutoring()).await else {
        return;
    };
    let a = w.agency().await;
    let s = w.session(&a).await;
    w.db.bootstrap_member(a.id, ActorId(s.provider), a.here, "tutor", &[])
        .await;
    person(&w, &a, a.here, s.beneficiary, "learner", "Bob").await;
    let id = super::session_messages::series(&w, &a, &s, "2026-11-10T15:00:00Z", None).await;
    let year = "horizon_end = '2027-06-30T00:00Z', time_zone = 'Europe/Paris', status = 'active'";
    for (what, with, days, sees) in [
        ("under way", "until_on = NULL", 0, true),
        (
            "past its period",
            "horizon_end = '2026-12-01T11:00Z'",
            0,
            false,
        ),
        ("past its last day", "until_on = '2026-11-30'", 0, false),
        ("a day after its last", "until_on = '2026-11-30'", 1, true),
        ("on its last day", "until_on = '2026-12-01'", 0, true),
        (
            "past midnight in its zone",
            "until_on = '2026-12-01', time_zone = 'Pacific/Auckland'",
            0,
            false,
        ),
        ("ended by hand", "status = 'ended'", 30, false),
        ("ended, with no limit", "status = 'ended'", -1, true),
    ] {
        let sets = |q: &str| format!("UPDATE series SET {q} WHERE id = '{id}'");
        w.db.exec(&sets(&format!("until_on = NULL, {year}"))).await;
        w.db.exec(&sets(with)).await;
        let ctx = RequestCtx::user(a.id, a.admin);
        w.k.set_tenant_setting(&ctx, "names.provider_past_days", days.into())
            .await
            .unwrap();
        let got = names(&w, &a, s.provider, "series", id).await;
        let want = if sees { "Bob Doe" } else { "-" };
        assert_eq!(got, Some(["-", want].map(String::from)), "a series {what}");
    }
    w.db.drop_db().await;
}
