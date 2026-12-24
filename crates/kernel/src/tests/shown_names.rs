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
        (referent, "the pair's referent", None, neither),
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
