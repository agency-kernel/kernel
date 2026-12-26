//! A person's contacts shown to the family of their pairs by their own choice (a lookup's `shared_by`, ADR 004), with
//! the tutoring pack as it ships: nothing until the tutor shares it, one contact at a time, on active pairs only, to
//! the pupil and their guardians only. Only the tutor makes the choice.
use kernel_api::{ActorId, PortError, PortResult, Record, RecordId, Records, RequestCtx, Value};
use uuid::Uuid;

use super::notify_recipients::{Agency, W, world_on};

const EMAIL: &str = "ann@example.test";
const PHONE: &str = "+15550100";

struct Case {
    a: Agency,
    tutor: Uuid,
    pupil: Uuid,
    guardian: Uuid,
    referent: Uuid,
    record: Uuid,
    pair: Uuid,
}

async fn person(w: &W, a: &Agency, who: Uuid, kind: &str, first: &str, email: &str) -> Uuid {
    let id = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, email, phone) \
         VALUES ('{}', '{id}', '{}', '{first}', 'Doe', '{kind}', '{who}', '{email}', '{PHONE}')",
        a.id.0, a.here
    ))
    .await;
    id
}

async fn case(w: &W) -> Case {
    let a = w.agency().await;
    let [tutor, pupil, guardian, referent] = [(); 4].map(|_| Uuid::new_v4());
    let record = person(w, &a, tutor, "tutor", "Ann", EMAIL).await;
    person(w, &a, pupil, "learner", "Bob", "bob@example.test").await;
    person(w, &a, referent, "staff", "Rae", "rae@example.test").await;
    for (who, role) in [(tutor, "tutor"), (pupil, "learner"), (referent, "referent")] {
        w.db.bootstrap_member(a.id, ActorId(who), a.here, role, &[])
            .await;
    }
    w.db.add_guardian(a.id, ActorId(guardian), a.here, &[pupil])
        .await;
    let (pair, kind) = (Uuid::now_v7(), Uuid::now_v7());
    w.db.exec(&format!(
        "INSERT INTO service_types (tenant_id, id, name, status) VALUES ('{t}', '{kind}', 'Tutoring', 'active'); \
         INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, \
           referent_id, starts_on, status) \
         VALUES ('{t}', '{pair}', '{}', 'Pair', '{kind}', '{tutor}', '{pupil}', '{referent}', '2026-12-01', 'active')",
        a.here,
        t = a.id.0,
    ))
    .await;
    Case {
        a,
        tutor,
        pupil,
        guardian,
        referent,
        record,
        pair,
    }
}

/// What `who` reads of the tutor's contacts on the pair, by id and in the list alike: `[phone, email]`, `None` when they
/// may not read the pair.
async fn contacts(w: &W, c: &Case, who: Uuid) -> Option<[Option<String>; 2]> {
    let ctx = RequestCtx::user(c.a.id, ActorId(who));
    let of = |r: &Record| {
        ["provider_phone", "provider_email"].map(|l| match &r[l] {
            Value::Text(t) => Some(t.clone()),
            Value::Null => None,
            v => panic!("{l}: {v:?}"),
        })
    };
    let page =
        w.k.browse(&ctx, "engagements", crate::Browse::default())
            .await
            .unwrap();
    let listed = page.rows.iter().find(|r| r["id"] == Value::Uuid(c.pair));
    let one = match w
        .k
        .read_detail(&ctx, "engagements", RecordId(c.pair), false)
        .await
    {
        Ok(r) => r,
        Err(PortError::NotFound | PortError::Forbidden) => return None,
        Err(e) => panic!("{e:?}"),
    };
    let read = of(&one);
    assert_eq!(
        listed.map(of).as_ref(),
        Some(&read),
        "the list and the record differ"
    );
    Some(read)
}

async fn set(w: &W, c: &Case, ctx: &RequestCtx, field: &str, on: bool) -> PortResult<Record> {
    let now = RequestCtx::user(c.a.id, c.a.admin);
    let now = w.k.get(&now, "individuals", RecordId(c.record)).await?;
    let change = Record::from([
        (field.to_string(), Value::Bool(on)),
        ("version".to_string(), now["version"].clone()),
    ]);
    w.k.update(ctx, "individuals", RecordId(c.record), change)
        .await
}

fn code<T: std::fmt::Debug>(r: PortResult<T>) -> String {
    match r {
        Err(PortError::Refused(r) | PortError::Invalid(r)) => r.code,
        other => format!("{other:?}"),
    }
}

#[tokio::test]
async fn a_family_reads_a_tutors_contact_only_once_the_tutor_shares_it() {
    let Some(w) = world_on(manifest::tutoring()).await else {
        return;
    };
    let c = case(&w).await;
    let me = RequestCtx::user(c.a.id, ActorId(c.tutor));
    let (phone, email) = (Some(PHONE.to_string()), Some(EMAIL.to_string()));
    let family = [(c.pupil, "the pupil"), (c.guardian, "their guardian")];

    for (who, whose) in family {
        let got = contacts(&w, &c, who).await;
        assert_eq!(got, Some([None, None]), "NOT SHARED yet {whose} reads it");
    }
    // One at a time: the phone alone, then the email address too.
    set(&w, &c, &me, "share_phone", true).await.unwrap();
    for (who, whose) in family {
        let got = contacts(&w, &c, who).await;
        assert_eq!(got, Some([phone.clone(), None]), "PHONE ONLY for {whose}");
    }
    set(&w, &c, &me, "share_email", true).await.unwrap();
    for (who, whose) in family {
        let got = contacts(&w, &c, who).await;
        assert_eq!(
            got,
            Some([phone.clone(), email.clone()]),
            "both for {whose}"
        );
    }
    // Shared with the family, not with everyone who reads the pair. Staff read it on the person's own record.
    for (who, whose) in [
        (c.referent, "the referent"),
        (c.tutor, "the tutor"),
        (c.a.admin.0, "a coordinator"),
    ] {
        let got = contacts(&w, &c, who).await;
        assert_eq!(got, Some([None, None]), "FAMILY ONLY, not {whose}");
    }
    let [other, other_guardian] = [(); 2].map(|_| Uuid::new_v4());
    w.db.bootstrap_member(c.a.id, ActorId(other), c.a.here, "learner", &[])
        .await;
    w.db.add_guardian(c.a.id, ActorId(other_guardian), c.a.here, &[other])
        .await;
    for who in [other, other_guardian] {
        assert_eq!(contacts(&w, &c, who).await, None, "another family");
    }
    // Only while the pair is active.
    for (state, want) in [
        ("paused", [None, None]),
        ("ended", [None, None]),
        ("active", [phone.clone(), email.clone()]),
    ] {
        w.db.exec(&format!(
            "UPDATE engagements SET status = '{state}' WHERE id = '{}'",
            c.pair
        ))
        .await;
        for (who, whose) in family {
            let got = contacts(&w, &c, who).await;
            assert_eq!(got, Some(want.clone()), "PAIR {state}: {whose}");
        }
    }
    // Taken back, it is gone at once.
    set(&w, &c, &me, "share_phone", false).await.unwrap();
    for (who, whose) in family {
        let got = contacts(&w, &c, who).await;
        assert_eq!(got, Some([None, email.clone()]), "taken back from {whose}");
    }
    w.db.drop_db().await;
}

/// Someone who is a tutor and a guardian has two records: the family of their pair reads what they share as a tutor.
#[tokio::test]
async fn a_tutor_shares_through_their_record_as_a_tutor() {
    let Some(w) = world_on(manifest::tutoring()).await else {
        return;
    };
    let c = case(&w).await;
    let home = person(&w, &c.a, c.tutor, "guardian", "Ann", "home@example.test").await;
    w.db.exec(&format!(
        "UPDATE individuals SET share_phone = true, share_email = true WHERE id = '{home}'"
    ))
    .await;
    for who in [c.pupil, c.guardian] {
        let got = contacts(&w, &c, who).await;
        assert_eq!(got, Some([None, None]), "THE OTHER RECORD's contact");
    }
    let me = RequestCtx::user(c.a.id, ActorId(c.tutor));
    set(&w, &c, &me, "share_email", true).await.unwrap();
    for who in [c.pupil, c.guardian] {
        let got = contacts(&w, &c, who).await;
        assert_eq!(
            got,
            Some([None, Some(EMAIL.into())]),
            "their own as a tutor"
        );
    }
    // Staff who tutor have a staff record only: what they share there reaches the family too.
    w.db.exec(&format!(
        "UPDATE individuals SET kind = 'staff' WHERE actor_id = '{}' AND kind = 'tutor'",
        c.tutor
    ))
    .await;
    for who in [c.pupil, c.guardian] {
        let got = contacts(&w, &c, who).await;
        assert_eq!(
            got,
            Some([None, Some(EMAIL.into())]),
            "A STAFF RECORD SHARES"
        );
    }
    w.db.drop_db().await;
}

/// Staff who edit the whole record, someone acting for the tutor and an automation do not share a contact for them; the
/// same staff still change the rest, and saving the record with the choice as it stands is no change of it.
#[tokio::test]
async fn nobody_shares_a_contact_for_someone_else() {
    let Some(w) = world_on(manifest::tutoring()).await else {
        return;
    };
    let c = case(&w).await;
    let staff = RequestCtx::user(c.a.id, c.a.admin);
    for field in ["share_phone", "share_email"] {
        let got = code(set(&w, &c, &staff, field, true).await);
        assert_eq!(
            got, "field.own_person_only",
            "OWN CHOICE: a coordinator sets {field}"
        );
    }
    // Someone acting for the tutor and an automation are refused sooner; the rule itself refuses them too.
    let by_proxy = RequestCtx::on_behalf(c.a.id, c.a.admin, ActorId(c.tutor));
    let mut machine = RequestCtx::user(c.a.id, ActorId(c.tutor));
    machine.cause = kernel_api::Cause::Flow;
    let mut proxy = RequestCtx::user(c.a.id, ActorId(c.tutor));
    proxy.subject = c.a.admin;
    let t = w.k.table_of("individuals").unwrap();
    let now = w.k.get(&staff, "individuals", RecordId(c.record)).await;
    let now = now.unwrap();
    let on = Record::from([("share_phone".to_string(), Value::Bool(true))]);
    let me = RequestCtx::user(c.a.id, ActorId(c.tutor));
    assert!(crate::self_edit::own_only(t, &me, Some(&now), &on).is_ok());
    for (ctx, who) in [(machine, "an automation"), (proxy, "someone for another")] {
        assert!(set(&w, &c, &ctx, "share_phone", true).await.is_err());
        let rule = crate::self_edit::own_only(t, &ctx, Some(&now), &on);
        assert!(rule.is_err(), "OWN CHOICE: {who} sets share_phone");
    }
    assert!(
        set(&w, &c, &by_proxy, "share_phone", true).await.is_err(),
        "OWN CHOICE: a coordinator for them"
    );
    set(&w, &c, &staff, "share_phone", false)
        .await
        .expect("the choice as it stands");
    // Nor may a new record come with it.
    let new = Record::from([
        ("site_id".to_string(), Value::Uuid(c.a.here)),
        ("first_name".to_string(), Value::Text("Cy".into())),
        ("last_name".to_string(), Value::Text("Doe".into())),
        ("kind".to_string(), Value::Text("tutor".into())),
        ("share_phone".to_string(), Value::Bool(true)),
    ]);
    let made = w.k.create(&staff, "individuals", new).await;
    assert!(made.is_err(), "created with a shared phone: {made:?}");
    for who in [c.pupil, c.guardian] {
        assert_eq!(contacts(&w, &c, who).await, Some([None, None]));
    }
    w.db.drop_db().await;
}

/// The family reads who follows their pair by name, and nothing else of them.
#[tokio::test]
async fn a_family_reads_the_name_of_the_referent_of_their_pair() {
    let Some(w) = world_on(manifest::tutoring()).await else {
        return;
    };
    let c = case(&w).await;
    for (who, want) in [
        (c.pupil, Value::Text("Rae Doe".into())),
        (c.guardian, Value::Text("Rae Doe".into())),
        (c.tutor, Value::Null),
    ] {
        let ctx = RequestCtx::user(c.a.id, ActorId(who));
        let one =
            w.k.read_detail(&ctx, "engagements", RecordId(c.pair), false)
                .await
                .unwrap();
        assert_eq!(one["referent_label"], want, "REFERENT'S NAME");
    }
    w.db.drop_db().await;
}
