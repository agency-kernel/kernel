//! Assisted access, requests and answers: only a role the tenant lists asks, only about an adult in their reach who is no
//! admin, and only that person answers. Refusals follow the positive case on the same data (GQ1).
use std::sync::Arc;

use kernel_api::{
    ActorId, ListQuery, Op, PortResult, Record, RecordId, Records, RequestCtx, TenantId, Value,
};
use serde_json::json;
use uuid::Uuid;

use crate::assisted::AssistedRequest;
use crate::testkit::TestDb;
use crate::{FixedClock, Kernel};

/// 23 December 2025, midnight UTC: who was born on 23 December 2007 turns 18.
const NOW: i64 = 1_766_448_000;
const ADULT: Option<&str> = Some("1980-01-01");

struct W {
    db: TestDb,
    k: Kernel,
    t: TenantId,
    net: Uuid,
    site: Uuid,
    other: Uuid,
    /// The tenant's admin, and the admin of one site, who asks.
    admin: RequestCtx,
    helper: RequestCtx,
    /// An adult learner of the site.
    person: RequestCtx,
}

fn code<T: std::fmt::Debug>(r: PortResult<T>) -> String {
    r.map(|v| format!("allowed: {v:?}"))
        .unwrap_or_else(|e| e.reason().code)
}

/// `new_world`, where the tenant lists coordinators.
async fn world() -> Option<W> {
    let w = new_world().await?;
    w.roles(&["coordinator"]).await;
    Some(w)
}

/// A tenant that has not set who may ask.
async fn new_world() -> Option<W> {
    let db = TestDb::new().await?;
    let k = db.kernel(Arc::new(FixedClock(NOW)));
    let t = TenantId(Uuid::new_v4());
    db.add_tenant(t, true).await;
    let (net, site, other) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(t, &[(net, None), (site, Some(net)), (other, Some(net))])
        .await;
    let nobody = RequestCtx::user(t, ActorId(Uuid::new_v4()));
    let mut w = W {
        db,
        k,
        t,
        net,
        site,
        other,
        admin: nobody,
        helper: nobody,
        person: nobody,
    };
    w.admin = w.member("coordinator", net, &[net], ADULT).await;
    w.helper = w.member("coordinator", site, &[site], ADULT).await;
    w.person = w.member("learner", site, &[], ADULT).await;
    Some(w)
}

impl W {
    /// A new member with one membership and one record about them.
    async fn member(
        &self,
        role: &str,
        unit: Uuid,
        scope: &[Uuid],
        born: Option<&str>,
    ) -> RequestCtx {
        let a = ActorId(Uuid::new_v4());
        self.db.bootstrap_member(self.t, a, unit, role, scope).await;
        self.record(a, unit, born).await;
        RequestCtx::user(self.t, a)
    }

    async fn record(&self, a: ActorId, unit: Uuid, born: Option<&str>) {
        let born = born.map_or("NULL".to_string(), |b| format!("'{b}'"));
        self.db
            .exec(&format!(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, birth_date)
                 VALUES ('{}', gen_random_uuid(), '{unit}', 'Sam', 'Lee', 'staff', '{}', {born})",
                self.t.0, a.0
            ))
            .await;
    }

    async fn roles(&self, roles: &[&str]) {
        self.k
            .set_tenant_setting(&self.admin, "assisted.roles", json!(roles))
            .await
            .expect("roles");
    }

    async fn try_ask(&self, by: &RequestCtx, of: &RequestCtx) -> String {
        let r = self.k.ask_assisted(by, of.actor.0, 15, "a page is empty");
        match r.await {
            Ok(r) => {
                self.k.end_assisted(by, r.id).await.expect("taken back");
                "asked".into()
            }
            Err(e) => e.reason().code,
        }
    }

    async fn ask(&self) -> AssistedRequest {
        self.k
            .ask_assisted(&self.helper, self.person.actor.0, 15, "a page is empty")
            .await
            .expect("asked")
    }

    async fn yes(&self, by: &RequestCtx, id: Uuid) -> String {
        code(self.k.answer_assisted(by, id, true).await)
    }

    async fn sql(&self, set: &str, id: Uuid) {
        self.db
            .exec(&format!(
                "UPDATE assisted_requests SET {set} WHERE id = '{id}'"
            ))
            .await;
    }
}

/// Who asks in a tenant that set nothing: its administrators, those of the whole tenant (owner, 26 Dec 2026).
#[tokio::test]
async fn by_default_only_the_tenants_administrators_ask() {
    let Some(w) = new_world().await else { return };
    // The admin role over one site, the highest role over the whole tenant, and a member of staff who follows them.
    let manager = w.member("manager", w.net, &[w.net], ADULT).await;
    let referent = w.member("referent", w.site, &[w.site], ADULT).await;
    for (who, by) in [
        ("the coordinator of one site", &w.helper),
        ("a manager", &manager),
        ("a referent", &referent),
        ("the person", &w.person),
    ] {
        assert_eq!(
            w.try_ask(by, &w.person).await,
            "access.forbidden",
            "BY DEFAULT ONLY AN ADMINISTRATOR ASKS: {who} did"
        );
    }
    assert_eq!(w.try_ask(&w.admin, &w.person).await, "asked");

    // An administrator who is one no more gets no yes.
    let r =
        w.k.ask_assisted(&w.admin, w.person.actor.0, 15, "a page is empty");
    let id = r.await.expect("asked").id;
    let scope = |unit: Uuid| {
        format!(
            "UPDATE memberships SET scope = '[\"{unit}\"]' WHERE actor_id = '{}'",
            w.admin.actor.0
        )
    };
    w.db.exec(&scope(w.site)).await;
    assert_eq!(
        w.yes(&w.person, id).await,
        "assisted.not_possible",
        "AN ADMINISTRATOR NO MORE got a yes"
    );
    w.db.exec(&scope(w.net)).await;

    // The list is the tenant's: a role beside them, and nobody.
    w.roles(&["tenant_admin", "referent"]).await;
    assert_ne!(
        w.try_ask(&referent, &w.person).await,
        "access.forbidden",
        "a role the tenant added may not ask"
    );
    assert_eq!(
        w.try_ask(&w.helper, &w.person).await,
        "access.forbidden",
        "A ROLE THE TENANT DID NOT ADD asked"
    );
    w.roles(&[]).await;
    assert_eq!(
        w.try_ask(&w.admin, &w.person).await,
        "access.forbidden",
        "AN EMPTY LIST let an administrator ask"
    );
    w.db.drop_db().await;
}

#[tokio::test]
async fn only_a_listed_role_asks_and_only_about_an_adult_in_reach() {
    let Some(w) = world().await else { return };
    assert_eq!(w.try_ask(&w.helper, &w.person).await, "asked");

    // An empty list: nobody.
    w.roles(&[]).await;
    assert_eq!(
        w.try_ask(&w.helper, &w.person).await,
        "access.forbidden",
        "A ROLE THE TENANT DID NOT LIST asked"
    );
    // The role that reaches the person must be the listed one, not another the same member holds.
    w.roles(&["referent"]).await;
    w.db.bootstrap_member(w.t, w.helper.actor, w.other, "referent", &[w.other])
        .await;
    assert_eq!(
        w.try_ask(&w.helper, &w.person).await,
        "assisted.not_possible",
        "A LISTED ROLE LENT ITS NAME to another role's reach"
    );
    w.roles(&["coordinator"]).await;

    // Age: every record about the person must show an adult.
    for (born, want) in [
        (Some("2007-12-22"), "asked"),
        (Some("2007-12-23"), "assisted.not_possible"),
        (Some("2015-06-01"), "assisted.not_possible"),
        (None, "assisted.not_possible"),
    ] {
        let p = w.member("learner", w.site, &[], born).await;
        assert_eq!(
            w.try_ask(&w.helper, &p).await,
            want,
            "A MINOR born {born:?}"
        );
    }
    let no_record = ActorId(Uuid::new_v4());
    w.db.bootstrap_member(w.t, no_record, w.site, "learner", &[])
        .await;
    let no_record = RequestCtx::user(w.t, no_record);
    assert_eq!(
        w.try_ask(&w.helper, &no_record).await,
        "assisted.not_possible",
        "SOMEONE OF UNKNOWN AGE was asked"
    );
    let two = w.member("learner", w.site, &[], ADULT).await;
    w.record(two.actor, w.site, None).await;
    assert_eq!(
        w.try_ask(&w.helper, &two).await,
        "assisted.not_possible",
        "ONE OF TWO RECORDS WITHOUT AN AGE was not read"
    );
    // The pack's second place for a birth date counts too.
    let pupil = w.member("learner", w.site, &[], ADULT).await;
    w.db.exec(&format!(
        "INSERT INTO learners (tenant_id, id, site_id, first_name, last_name, level, status, person_id, birth_date)
         VALUES ('{}', gen_random_uuid(), '{}', 'Sam', 'Lee', 'primary', 'active', '{}', '2015-06-01')",
        w.t.0, w.site, pupil.actor.0
    ))
    .await;
    assert_eq!(
        w.try_ask(&w.helper, &pupil).await,
        "assisted.not_possible",
        "A MINOR'S LEARNER FILE was not read"
    );

    // Out of reach, above, an admin, oneself, unknown, another tenant's: one answer.
    let far = w.member("learner", w.other, &[], ADULT).await;
    assert_eq!(
        w.try_ask(&w.helper, &far).await,
        "assisted.not_possible",
        "SOMEONE OUT OF REACH was asked"
    );
    let above = w.member("manager", w.site, &[w.site], ADULT).await;
    assert_eq!(
        w.try_ask(&w.helper, &above).await,
        "assisted.not_possible",
        "SOMEONE OF A HIGHER ROLE was asked"
    );
    let second = w.member("coordinator", w.net, &[w.net], ADULT).await;
    assert_eq!(w.try_ask(&w.admin, &w.helper).await, "asked");
    assert_eq!(
        w.try_ask(&w.admin, &second).await,
        "assisted.not_possible",
        "A TENANT-WIDE ADMIN'S ACCOUNT was asked for"
    );
    assert_eq!(
        w.try_ask(&w.helper, &w.helper).await,
        "assisted.not_possible"
    );
    let unknown = RequestCtx::user(w.t, ActorId(Uuid::new_v4()));
    assert_eq!(
        w.try_ask(&w.helper, &unknown).await,
        "assisted.not_possible"
    );

    // Acting for someone, nobody asks.
    let as_other = RequestCtx::on_behalf(w.t, w.admin.actor, w.helper.actor);
    let r = w.k.ask_assisted(&as_other, w.person.actor.0, 15, "why");
    assert_eq!(
        code(r.await),
        "access.forbidden",
        "ASKED IN SOMEONE ELSE'S NAME"
    );
    w.db.drop_db().await;
}

#[tokio::test]
async fn only_the_person_asked_answers_and_either_side_ends_it() {
    let Some(w) = world().await else { return };
    let r = w.ask().await;
    assert_eq!(
        (r.state.as_str(), r.helper_role.as_str(), r.minutes),
        ("waiting", "coordinator", 15)
    );
    assert_eq!(
        (r.helper_name.as_deref(), r.person_name.as_deref()),
        (Some("Sam Lee"), Some("Sam Lee"))
    );

    // The one who asked, an admin, a guardian for the person: none of them answers.
    assert_eq!(
        w.yes(&w.helper, r.id).await,
        "assisted.not_yours",
        "THE ONE WHO ASKED said yes"
    );
    assert_eq!(
        w.yes(&w.admin, r.id).await,
        "record.not_found",
        "AN ADMIN sees someone else's request"
    );
    let guardian = w.member("parent", w.site, &[], ADULT).await;
    w.db.exec(&format!(
        "UPDATE memberships SET children = '[\"{}\"]' WHERE actor_id = '{}'",
        w.person.actor.0, guardian.actor.0
    ))
    .await;
    let for_them = RequestCtx::on_behalf(w.t, guardian.actor, w.person.actor);
    assert_eq!(w.yes(&guardian, r.id).await, "record.not_found");
    assert_eq!(
        w.yes(&for_them, r.id).await,
        "access.forbidden",
        "A GUARDIAN said yes"
    );
    assert_eq!(
        code(w.k.assisted_requests(&for_them).await),
        "access.forbidden",
        "A GUARDIAN reads the requests"
    );
    assert!(w.k.assisted_requests(&w.admin).await.unwrap().is_empty());

    // The person says yes, once; it lasts as long as was asked for.
    let l =
        w.k.answer_assisted(&w.person, r.id, true)
            .await
            .expect("yes");
    assert_eq!(l.state, "live");
    let lasts = l.ends_at.unwrap() - l.answered_at.unwrap();
    assert_eq!(lasts.num_minutes(), 15);
    assert_eq!(w.yes(&w.person, r.id).await, "assisted.not_open");
    for c in [&w.person, &w.helper] {
        let l = w.k.assisted_requests(c).await.unwrap();
        assert_eq!((l.len(), l[0].id, l[0].state.as_str()), (1, r.id, "live"));
    }
    // One open request at a time.
    assert_eq!(
        w.try_ask(&w.helper, &w.person).await,
        "assisted.already_asked",
        "TWO OPEN REQUESTS about one person"
    );
    assert_eq!(
        code(w.k.end_assisted(&w.admin, r.id).await),
        "record.not_found"
    );
    let e = w.k.end_assisted(&w.person, r.id).await.expect("ended");
    assert_eq!(
        (e.state.as_str(), e.ended_by),
        ("stopped", Some(w.person.actor.0))
    );
    assert_eq!(
        code(w.k.end_assisted(&w.helper, r.id).await),
        "assisted.not_open"
    );

    // Every step left its row, naming both.
    let of = async |action: &str| {
        w.db.scalar(&format!(
            "SELECT count(*) FROM audit_log WHERE action = '{action}' AND object = 'assisted-access/{}'
             AND to_value ->> 'helper' = '{}' AND to_value ->> 'person' = '{}'",
            r.id, w.helper.actor.0, w.person.actor.0
        ))
        .await
    };
    for action in ["assisted.ask", "assisted.accept", "assisted.end"] {
        assert_eq!(of(action).await, 1, "NO AUDIT ROW for {action}");
    }
    w.db.drop_db().await;
}

#[tokio::test]
async fn a_no_a_late_answer_and_what_changed_since_are_respected() {
    let Some(w) = world().await else { return };
    // Too late.
    let r = w.ask().await;
    w.sql("lapses_at = now() - interval '1 minute'", r.id).await;
    assert_eq!(
        w.yes(&w.person, r.id).await,
        "assisted.not_open",
        "A LAPSED REQUEST was accepted"
    );
    // Taken back.
    let r = w.ask().await;
    w.k.end_assisted(&w.helper, r.id).await.expect("taken back");
    assert_eq!(
        w.yes(&w.person, r.id).await,
        "assisted.not_open",
        "A REQUEST TAKEN BACK was accepted"
    );
    // The tenant took the role off its list, or a record shows a minor, since the request.
    let r = w.ask().await;
    w.roles(&[]).await;
    assert_eq!(
        w.yes(&w.person, r.id).await,
        "assisted.not_possible",
        "WHAT CHANGED SINCE THE REQUEST was not asked again"
    );
    w.roles(&["coordinator"]).await;
    // The tenant shortened the time since.
    w.k.set_tenant_setting(&w.admin, "assisted.max_minutes", json!(10))
        .await
        .unwrap();
    let l = w.k.answer_assisted(&w.person, r.id, true).await.unwrap();
    assert_eq!(
        (l.ends_at.unwrap() - l.answered_at.unwrap()).num_minutes(),
        10,
        "LONGER THAN THE TENANT ALLOWS NOW"
    );
    let ask = |m: i64| w.k.ask_assisted(&w.helper, w.person.actor.0, m, "why");
    assert_eq!(code(ask(0).await), "field.below_min");
    assert_eq!(
        code(ask(11).await),
        "field.above_max",
        "A LOOK LONGER THAN THE LIMIT"
    );
    let r2 = w.k.ask_assisted(&w.helper, w.person.actor.0, 5, " ");
    assert_eq!(code(r2.await), "field.missing");
    w.k.end_assisted(&w.helper, l.id).await.unwrap();

    // No is no, for a while.
    let r =
        w.k.ask_assisted(&w.helper, w.person.actor.0, 5, "again")
            .await
            .unwrap();
    let r = w.k.answer_assisted(&w.person, r.id, false).await.unwrap();
    assert_eq!((r.state.as_str(), r.ends_at), ("refused", None));
    assert_eq!(w.yes(&w.person, r.id).await, "assisted.not_open");
    assert_eq!(
        code(ask(5).await),
        "assisted.refused_recently",
        "ASKED AGAIN right after a refusal"
    );
    w.sql(
        "answered_at = answered_at - interval '25 hours', asked_at = asked_at - interval '25 hours'",
        r.id,
    )
    .await;
    assert_eq!(ask(5).await.unwrap().state, "waiting");
    w.db.drop_db().await;
}

/// A role lost with its record (`access.person_status`) gives nothing, though its membership is still there.
#[tokio::test]
async fn a_role_that_was_closed_asks_nothing_and_gets_no_yes() {
    let Some(w) = world().await else { return };
    let status = async |to: &str| {
        w.db.exec(&format!(
            "UPDATE individuals SET status = '{to}' WHERE kind = 'staff' AND actor_id = '{}'",
            w.helper.actor.0
        ))
        .await;
    };
    // Suspended between the request and the answer.
    let r = w.ask().await;
    status("suspended").await;
    assert_eq!(
        w.yes(&w.person, r.id).await,
        "assisted.not_possible",
        "A SUSPENDED MEMBER got a yes"
    );
    // Suspended as staff, still active as a tutor elsewhere: they sign in, and only the tutor's reach is theirs.
    w.roles(&["coordinator", "tutor"]).await;
    w.db.bootstrap_member(w.t, w.helper.actor, w.other, "tutor", &[w.other])
        .await;
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, birth_date)
         VALUES ('{}', gen_random_uuid(), '{}', 'Sam', 'Lee', 'tutor', '{}', '1980-01-01')",
        w.t.0, w.other, w.helper.actor.0
    ))
    .await;
    let p = w.member("learner", w.site, &[], ADULT).await;
    assert_eq!(
        w.try_ask(&w.helper, &p).await,
        "assisted.not_possible",
        "A CLOSED ROLE asked through another one"
    );
    status("active").await;
    assert_eq!(w.try_ask(&w.helper, &p).await, "asked");
    w.db.drop_db().await;
}

/// Who made a minor an adult, or took the record that says so off them, does not open the account.
#[tokio::test]
async fn who_changed_the_birth_date_does_not_open_the_account() {
    let Some(w) = world().await else { return };
    let minor = Some("2012-05-05");
    let set = async |by: &RequestCtx, of: &RequestCtx, field: &str, v: Value| {
        let q = ListQuery::default()
            .filter("actor_id", Op::Eq, Value::Uuid(of.actor.0))
            .limit(1);
        let l = w.k.list(&w.admin, "individuals", q).await.expect("listed");
        let Some(Value::Uuid(id)) = l[0].get("id").cloned() else {
            panic!("no id")
        };
        let version = l[0].get("version").cloned().expect("a version");
        let set = Record::from([(field.to_string(), v), ("version".to_string(), version)]);
        w.k.update(by, "individuals", RecordId(id), set)
            .await
            .expect("changed");
    };
    let date = |d: &str| Value::Date(d.parse().unwrap());
    let p = w.member("learner", w.site, &[], minor).await;
    set(&w.helper, &p, "birth_date", date("1990-05-05")).await;
    assert_eq!(
        w.try_ask(&w.helper, &p).await,
        "assisted.not_possible",
        "THE HELPER MADE A MINOR AN ADULT"
    );
    // Another change to the record says nothing about the date; the date set by someone else does.
    set(&w.admin, &p, "city", Value::Text("Lyon".into())).await;
    assert_eq!(w.try_ask(&w.helper, &p).await, "assisted.not_possible");
    set(&w.admin, &p, "birth_date", date("1990-05-06")).await;
    assert_eq!(
        w.try_ask(&w.helper, &p).await,
        "asked",
        "a date someone else has set since"
    );
    let rows = "SELECT count(*) FROM audit_log WHERE action = 'assisted.birth_date'";
    assert_eq!(w.db.scalar(rows).await, 2);
    let told = format!("{rows} AND (to_value::text LIKE '%1990%' OR reason LIKE '%1990%')");
    assert_eq!(w.db.scalar(&told).await, 0, "THE LOG HOLDS THE DATE");

    // The record that shows a minor, taken off the person: an adult's one is left.
    let p = w.member("learner", w.site, &[], minor).await;
    set(&w.helper, &p, "actor_id", Value::Null).await;
    w.record(p.actor, w.site, ADULT).await;
    assert_eq!(
        w.try_ask(&w.helper, &p).await,
        "assisted.not_possible",
        "THE HELPER TOOK THE MINOR'S RECORD AWAY"
    );
    w.db.drop_db().await;
}

/// The date counts by its record, whomever the record named when it was changed.
#[tokio::test]
async fn a_date_changed_before_the_link_counts_and_the_link_clears_nothing() {
    let Some(w) = world().await else { return };
    let new = async |born: &str| {
        let p = ActorId(Uuid::new_v4());
        w.db.bootstrap_member(w.t, p, w.site, "learner", &[]).await;
        let id = Uuid::new_v4();
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, birth_date)
             VALUES ('{}', '{id}', '{}', 'Sam', 'Lee', 'learner', '{born}')",
            w.t.0, w.site
        ))
        .await;
        (RequestCtx::user(w.t, p), id)
    };
    let set = async |by: &RequestCtx, id: Uuid, field: &str, v: Value| {
        let r = w.k.get(&w.admin, "individuals", RecordId(id)).await;
        let version = r.expect("read").get("version").cloned().expect("a version");
        let set = Record::from([(field.to_string(), v), ("version".to_string(), version)]);
        w.k.update(by, "individuals", RecordId(id), set)
            .await
            .expect("changed");
    };
    let date = |d: &str| Value::Date(d.parse().unwrap());
    // Who only links a record is not held back: that is how every account starts.
    let (p, id) = new("1980-01-01").await;
    set(&w.helper, id, "actor_id", Value::Uuid(p.actor.0)).await;
    assert_eq!(w.try_ask(&w.helper, &p).await, "asked");

    let (p, id) = new("2012-05-05").await;
    set(&w.helper, id, "birth_date", date("1990-05-05")).await;
    set(&w.helper, id, "actor_id", Value::Uuid(p.actor.0)).await;
    assert_eq!(
        w.try_ask(&w.helper, &p).await,
        "assisted.not_possible",
        "THE HELPER DATED THE RECORD BEFORE LINKING IT"
    );
    // A colleague takes the record off and puts it back: nobody else has looked at the date.
    set(&w.admin, id, "actor_id", Value::Null).await;
    set(&w.admin, id, "actor_id", Value::Uuid(p.actor.0)).await;
    assert_eq!(
        w.try_ask(&w.helper, &p).await,
        "assisted.not_possible",
        "A LINK BY SOMEONE ELSE cleared the date"
    );
    set(&w.admin, id, "birth_date", date("1990-05-06")).await;
    assert_eq!(w.try_ask(&w.helper, &p).await, "asked");
    // Taken off and put back by the helper: the record speaks for itself again.
    set(&w.helper, id, "actor_id", Value::Null).await;
    set(&w.helper, id, "actor_id", Value::Uuid(p.actor.0)).await;
    assert_eq!(w.try_ask(&w.helper, &p).await, "asked");
    w.db.drop_db().await;
}

/// Asking again and again without an answer is pressure too.
#[tokio::test]
async fn requests_without_an_answer_are_counted() {
    let Some(w) = world().await else { return };
    for _ in 0..3 {
        assert_eq!(w.try_ask(&w.helper, &w.person).await, "asked");
    }
    assert_eq!(
        w.try_ask(&w.helper, &w.person).await,
        "assisted.asked_often",
        "ASKED A FOURTH TIME after taking three back"
    );
    // Someone else about the same person, and the same member about someone else.
    assert_eq!(w.try_ask(&w.admin, &w.person).await, "asked");
    let p = w.member("learner", w.site, &[], ADULT).await;
    assert_eq!(w.try_ask(&w.helper, &p).await, "asked");
    w.db.exec("UPDATE assisted_requests SET asked_at = asked_at - interval '25 hours'")
        .await;
    assert_eq!(w.try_ask(&w.helper, &w.person).await, "asked");
    w.db.drop_db().await;
}

/// What no code may loosen is held by the database, whatever the app role sends.
#[tokio::test]
async fn the_database_refuses_an_answer_that_is_not_the_persons() {
    let Some(w) = world().await else { return };
    let r = w.ask().await;
    let (helper, person) = (w.helper.actor.0, w.person.actor.0);
    let yes = |by: Uuid, minutes: i64| {
        format!(
            "answered_at = now(), answered_by = '{by}', accepted = true, ends_at = now() + interval '{minutes} minutes'"
        )
    };
    let app = async |set: &str| {
        let tx = w.k.begin(w.t, true).await.expect("transaction");
        let sql = format!(
            "UPDATE public.assisted_requests SET {set} WHERE id = '{}'",
            r.id
        );
        let r = tx.raw().batch_execute(&sql).await;
        let _ = tx.rollback().await;
        r.err().map_or("allowed".into(), |e| {
            e.code().map(|c| c.code().to_string()).unwrap_or_default()
        })
    };
    assert_eq!(app(&yes(person, 15)).await, "allowed");
    for (what, set, want) in [
        ("AN ANSWER BY THE ONE WHO ASKED", yes(helper, 15), "23514"),
        ("MORE MINUTES THAN ASKED", yes(person, 16), "23514"),
        ("a yes by nobody", "accepted = true".into(), "23514"),
        (
            "an end by someone else",
            format!("ended_at = now(), ended_by = '{}'", w.admin.actor.0),
            "23514",
        ),
        ("other minutes", "minutes = 30".into(), "42501"),
        (
            "another person",
            format!("person_id = '{}'", w.admin.actor.0),
            "42501",
        ),
        (
            "a later lapse",
            "lapses_at = now() + interval '1 day'".into(),
            "42501",
        ),
    ] {
        assert_eq!(app(&set).await, want, "THE DATABASE TOOK {what}");
    }
    w.db.drop_db().await;
}
