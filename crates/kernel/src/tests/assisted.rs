//! Assisted access, requests and answers: only a role the tenant lists asks, only about an adult in their reach who is no
//! admin, and only that person answers. Refusals follow the positive case on the same data (GQ1).
use std::sync::Arc;

use kernel_api::{
    ActorId, ListQuery, Op, PortResult, Record, RecordId, Records, RequestCtx, TenantId, Value,
};
use serde_json::json;
use uuid::Uuid;

use crate::assisted::AssistedRequest;
use crate::browse::Page;
use crate::testkit::TestDb;
use crate::{Browse, FixedClock, Kernel};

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
    // The admin role (`admin.roles`) is the manager: the admin holds it too.
    w.db.bootstrap_member(w.t, w.admin.actor, net, "manager", &[net])
        .await;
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
    // A coordinator of one site, a coordinator of the whole tenant (no admin role since 30 Dec: the admin role is the
    // manager), and a member of staff who follows them.
    let network = w.member("coordinator", w.net, &[w.net], ADULT).await;
    let referent = w.member("referent", w.site, &[w.site], ADULT).await;
    for (who, by) in [
        ("the coordinator of one site", &w.helper),
        ("a coordinator of the whole tenant", &network),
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
    w.db.bootstrap_member(w.t, second.actor, w.net, "manager", &[w.net])
        .await;
    assert_eq!(w.try_ask(&w.admin, &w.helper).await, "asked");
    // both of `second`'s roles may be asked for, so only the admin rule refuses it (not its rank)
    w.roles(&["manager", "coordinator"]).await;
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
    // What was typed is on the request, and in none of these rows.
    let typed =
        w.db.scalar(&format!(
            "SELECT count(*) FROM audit_log l JOIN assisted_requests q ON l.object = 'assisted-access/' || q.id
             WHERE q.id = '{}' AND (l.to_value ->> 'minutes')::bigint = q.minutes
             AND position(q.reason IN l.reason || l.to_value::text) = 0",
            r.id
        ))
        .await;
    assert_eq!(typed, 3, "THE AUDIT LOG HOLDS WHAT WAS TYPED");
    // The row that asked says the one word instead, as the older rows do since the migration.
    let word =
        w.db.scalar(&format!(
            "SELECT count(*) FROM audit_log WHERE object = 'assisted-access/{}' AND action = 'assisted.ask'
             AND reason = '{}' AND NOT reason_generated",
            r.id,
            crate::platform::audit::FORGOTTEN
        ))
        .await;
    assert_eq!(word, 1, "A NEW REQUEST DOES NOT SAY THE ONE WORD");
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

/// What an erase does to the reason, and the application nothing more: any other text is refused by the database.
#[tokio::test]
async fn the_database_takes_no_other_reason_than_the_word_of_an_erase() {
    let Some(w) = world().await else { return };
    let id = w.ask().await.id;
    let set = async |to: &str| {
        let tx = w.k.begin(w.t, true).await.expect("transaction");
        let sql = format!(
            "UPDATE public.assisted_requests SET reason = '{to}' WHERE id = '{id}' RETURNING reason"
        );
        let r = tx.raw().query_one(&sql, &[]).await;
        let _ = tx.rollback().await;
        r.map(|r| r.get::<_, String>(0)).map_err(|e| {
            e.as_db_error()
                .and_then(|e| e.constraint().map(String::from))
        })
    };
    assert_eq!(
        set("Somebody typed this").await,
        Err(Some("assisted_requests_reason".to_string())),
        "THE DATABASE TOOK ANOTHER REASON"
    );
    assert_eq!(set("forgotten").await, Ok("forgotten".to_string()));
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

const ROUTE: &str = "/v1/probe";

impl W {
    /// A live look of `helper` at `person`.
    async fn live(&self) -> Uuid {
        let r = self.ask().await;
        self.k
            .answer_assisted(&self.person, r.id, true)
            .await
            .expect("yes");
        r.id
    }

    async fn look(&self, by: &RequestCtx, id: Uuid, entity: &str) -> PortResult<Page> {
        self.k
            .assisted_list(by, id, ROUTE, entity, Browse::default())
            .await
    }

    async fn sees(&self, by: &RequestCtx, id: Uuid) -> String {
        // On the heap: a test that asks twenty times would hold twenty whole calls on its stack of 2 MiB.
        match Box::pin(self.look(by, id, "individuals")).await {
            Ok(_) => "opens".into(),
            Err(e) => e.reason().code,
        }
    }
}

/// A tutor shares their phone and email with the family of a pair, by name: never with a member who looks.
#[tokio::test]
async fn a_look_never_shows_what_a_tutor_shares_with_the_family() {
    let Some(w) = world().await else { return };
    let (tutor, pair, kind) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    w.db.bootstrap_member(w.t, ActorId(tutor), w.other, "tutor", &[])
        .await;
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, email, phone, share_phone, share_email)
         VALUES ('{t}', gen_random_uuid(), '{other}', 'Ann', 'Doe', 'tutor', '{tutor}', 'ann@example.test', '+15550100', true, true);
         INSERT INTO service_types (tenant_id, id, name, status) VALUES ('{t}', '{kind}', 'Tutoring', 'active');
         INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, starts_on, status)
         VALUES ('{t}', '{pair}', '{site}', 'Pair', '{kind}', '{tutor}', '{me}', '2025-12-01', 'active')",
        t = w.t.0, other = w.other, site = w.site, me = w.person.actor.0
    ))
    .await;
    let contacts = |p: &Page| {
        let row = (p.rows.iter()).find(|r| r.get("id") == Some(&Value::Uuid(pair)));
        let row = row.expect("the pair is listed");
        ["provider_phone", "provider_email"].map(|f| match row.get(f) {
            Some(Value::Text(v)) => Some(v.clone()),
            _ => None,
        })
    };
    let own = async |by: &RequestCtx| {
        let page = w.k.browse(by, "engagements", Browse::default()).await;
        contacts(&page.expect("the list"))
    };
    let shared = [
        Some("+15550100".to_string()),
        Some("ann@example.test".to_string()),
    ];
    assert_eq!(own(&w.person).await, shared);
    assert_eq!(own(&w.helper).await, [None, None]);
    let id = w.live().await;
    let seen = w.look(&w.helper, id, "engagements").await.expect("a look");
    assert_eq!(
        contacts(&seen),
        [None, None],
        "A CONTACT SHARED WITH THE FAMILY was shown to a member who looks"
    );
    let one = (w.k)
        .assisted_get(&w.helper, id, ROUTE, "engagements", RecordId(pair))
        .await
        .expect("the pair");
    for f in ["provider_phone", "provider_email"] {
        assert!(!matches!(one.get(f), Some(Value::Text(_))), "{f}");
    }
    w.k.end_assisted(&w.helper, id).await.expect("ended");

    // Someone who may also create pairs is shown neither themself: a look, which creates nothing, shows no more.
    w.db.bootstrap_member(w.t, w.person.actor, w.site, "coordinator", &[w.site])
        .await;
    assert_eq!(own(&w.person).await, [None, None]);
    let id = w.live().await;
    let seen = w.look(&w.helper, id, "engagements").await.expect("a look");
    assert_eq!(
        contacts(&seen),
        [None, None],
        "A LOOK SHOWED MORE than the person sees"
    );
    w.db.drop_db().await;
}

#[tokio::test]
async fn a_look_shows_what_the_person_sees_and_less() {
    let Some(w) = world().await else { return };
    w.db.exec(&format!(
        "UPDATE individuals SET kind = 'learner', email = 'sam@example.test' WHERE actor_id = '{0}';
         INSERT INTO notification_settings (tenant_id, id, actor_id) VALUES ('{1}', gen_random_uuid(), '{0}')",
        w.person.actor.0, w.t.0
    ))
    .await;
    let own = |by: &RequestCtx, entity: &'static str| {
        let by = *by;
        let k = &w.k;
        async move { k.browse(&by, entity, Browse::default()).await.unwrap() }
    };
    let mine = own(&w.person, "individuals").await;
    let email = |p: &Page| p.rows[0].get("email").cloned();
    assert_eq!(
        (mine.total, email(&mine)),
        (1, Some(Value::Text("sam@example.test".into())))
    );
    assert_eq!(mine.permits[0].get("self_update"), Some(&true));
    assert_eq!(own(&w.person, "notification_settings").await.total, 1);
    assert!(own(&w.helper, "individuals").await.total > 1);

    let id = w.live().await;
    let seen = w
        .look(&w.helper, id, "individuals")
        .await
        .expect("A COUNT THROUGH A TABLE NOT SEEN must read");
    assert_eq!(seen.total, 1, "THE HELPER'S OWN VIEW was shown");
    assert_eq!(
        seen.rows[0].get("actor_id"),
        Some(&Value::Uuid(w.person.actor.0))
    );
    assert_eq!(
        email(&seen),
        Some(Value::Null),
        "A FIELD ONLY THE PERSON READS was shown"
    );
    assert!(
        seen.permits[0].values().all(|p| !p) && !seen.can_create,
        "a look offers a change: {:?}",
        seen.permits
    );
    assert_eq!(
        w.look(&w.helper, id, "notification_settings")
            .await
            .unwrap()
            .total,
        0,
        "A TABLE THE PACK DOES NOT LIST was shown"
    );
    let Some(Value::Uuid(rec)) = seen.rows[0].get("id").cloned() else {
        panic!("no id")
    };
    let get = |by: &RequestCtx, r: Uuid| {
        let by = *by;
        let k = &w.k;
        async move {
            k.assisted_get(&by, id, ROUTE, "individuals", RecordId(r))
                .await
        }
    };
    assert_eq!(
        get(&w.helper, rec).await.unwrap().get("email"),
        Some(&Value::Null)
    );
    // A record the helper sees and the person does not.
    let other = own(&w.helper, "individuals").await;
    let other = other
        .rows
        .iter()
        .find_map(|r| match r.get("id") {
            Some(Value::Uuid(u)) if *u != rec => Some(*u),
            _ => None,
        })
        .unwrap();
    assert_eq!(code(get(&w.helper, other).await), "record.not_found");
    w.db.drop_db().await;
}

/// ADR 039 decision 5: a look filters as the person's own list does.
#[tokio::test]
async fn a_look_takes_the_agencys_filters() {
    use super::platform_support::{by_name, by_programme_name, enable_programme_name};
    let Some(w) = world().await else { return };
    let id = w.live().await;
    let list = async |b: Browse| {
        let r =
            w.k.assisted_list(&w.helper, id, ROUTE, "occurrences", b)
                .await;
        r.map(|p| p.total).map_err(|e| e.reason().code)
    };
    let linked = || by_name("site_id.name");
    assert_eq!(
        list(by_programme_name()).await,
        Err("filter.not_searchable".into())
    );
    assert_eq!(list(linked()).await, Err("filter.not_searchable".into()));
    enable_programme_name(&w.db, w.t).await;
    assert_eq!(list(by_programme_name()).await, Ok(0));
    assert_eq!(list(linked()).await, Ok(0));
    w.db.drop_db().await;
}

/// An agency's own field may be given to the role the person holds (`read_by`): they read it, a member who looks does
/// not, in the list and on the record.
#[tokio::test]
async fn a_look_never_shows_a_field_the_agency_added() {
    let Some(w) = world().await else { return };
    let person = w.person.actor.0;
    w.db.exec(&format!(
        "INSERT INTO tenant_fields (tenant_id, id, entity, code, type, label, read_by, status)
         VALUES ('{t}', gen_random_uuid(), 'individual', 'badge', 'text', 'Badge', '[\"learner\"]', 'active');
         UPDATE individuals SET kind = 'learner' WHERE actor_id = '{person}';
         INSERT INTO tenant_field_values (tenant_id, id, table_name, record_id, vals)
         SELECT tenant_id, gen_random_uuid(), 'individuals', id, '{{\"badge\": \"b1\"}}' FROM individuals WHERE actor_id = '{person}'",
        t = w.t.0
    ))
    .await;
    let mine =
        w.k.browse(&w.person, "individuals", Browse::default())
            .await
            .expect("the person's own list");
    assert_eq!(
        mine.rows[0].get("x"),
        Some(&Value::Json(json!({ "badge": "b1" }))),
        "the person reads it"
    );
    let Some(Value::Uuid(rec)) = mine.rows[0].get("id").cloned() else {
        panic!("no id")
    };
    // A helper who reads the field themself, and one who does not.
    let remote = w
        .member("remote_coordinator", w.site, &[w.site], ADULT)
        .await;
    w.roles(&["coordinator", "remote_coordinator"]).await;
    let theirs = w.k.browse(&remote, "individuals", Browse::default()).await;
    let theirs = theirs.expect("the helper's own list");
    let row = (theirs.rows.iter()).find(|r| r.get("id") == Some(&Value::Uuid(rec)));
    assert_eq!(row.expect("the person is listed").get("x"), None);
    for (who, by) in [("reads it", &w.helper), ("does not", &remote)] {
        let r = w.k.ask_assisted(by, person, 15, "a page is empty").await;
        let id = r.expect("asked").id;
        w.k.answer_assisted(&w.person, id, true).await.expect("yes");
        let seen = w.look(by, id, "individuals").await.expect("a look");
        assert_eq!(seen.total, 1);
        let one = (w.k)
            .assisted_get(by, id, ROUTE, "individuals", RecordId(rec))
            .await
            .expect("the record");
        for (what, r) in [("the list", &seen.rows[0]), ("the record", &one)] {
            assert_eq!(
                r.get("x"),
                None,
                "A FIELD THE AGENCY ADDED was shown to a member who looks: {what}, a helper who {who}"
            );
        }
        w.k.end_assisted(by, id).await.expect("ended");
    }
    w.db.drop_db().await;
}

/// Which kinds of person the caller creates is asked on a path of its own (`create.by_role`): a look closes it too.
#[tokio::test]
async fn a_look_offers_no_kind_of_person_to_create() {
    let Some(w) = world().await else { return };
    let by = w.member("manager", w.net, &[w.net], ADULT).await;
    let t = w.k.catalog.table("individuals").expect("the table");
    let tx = w.k.begin(w.t, false).await.expect("open");
    let mut s = w.k.session_on(tx, &by, false).await.expect("session");
    let kinds = async |s: &crate::session::Session| {
        let k = w.k.creatable_kinds(s, &by, t).await.expect("kinds");
        k.expect("told apart").remove("kind").expect("the field")
    };
    assert!(!kinds(&s).await.is_empty(), "a manager creates people");
    s.look = Some(["individuals".to_string()].into());
    assert!(
        kinds(&s).await.is_empty(),
        "A LOOK OFFERS A KIND OF PERSON to create"
    );
    let _ = s.tx.rollback().await;
    w.db.drop_db().await;
}

#[tokio::test]
async fn a_look_opens_only_while_the_yes_and_the_rules_hold() {
    let Some(w) = world().await else { return };
    const NO: &str = "assisted.no_look";
    let r = w.ask().await;
    assert_eq!(w.sees(&w.helper, r.id).await, NO, "OPENED WITHOUT A YES");
    w.k.answer_assisted(&w.person, r.id, true).await.unwrap();
    let id = r.id;
    assert_eq!(w.sees(&w.helper, id).await, "opens");
    for (who, by) in [("the person", &w.person), ("an admin", &w.admin)] {
        assert_eq!(
            w.sees(by, id).await,
            NO,
            "ANOTHER THAN WHO ASKED used it: {who}"
        );
    }
    assert_eq!(w.sees(&w.helper, Uuid::new_v4()).await, NO);

    // The rules, at every request.
    w.roles(&[]).await;
    assert_eq!(
        w.sees(&w.helper, id).await,
        NO,
        "STILL OPEN after the tenant took the role off its list"
    );
    w.roles(&["coordinator", "tutor"]).await;
    // Suspended as staff, still a tutor elsewhere: they sign in, and the look is closed.
    w.db.bootstrap_member(w.t, w.helper.actor, w.other, "tutor", &[w.other])
        .await;
    assert_eq!(w.sees(&w.helper, id).await, "opens");
    let staff = async |status: &str| {
        w.db.exec(&format!(
            "UPDATE individuals SET status = '{status}' WHERE kind = 'staff' AND actor_id = '{}'",
            w.helper.actor.0
        ))
        .await;
    };
    staff("suspended").await;
    assert_eq!(
        w.sees(&w.helper, id).await,
        NO,
        "STILL OPEN after the helper's role was closed"
    );
    staff("active").await;
    w.roles(&["coordinator"]).await;
    assert_eq!(w.sees(&w.helper, id).await, "opens");
    let person = w.person.actor.0;
    w.db.exec(&format!(
        "UPDATE individuals SET birth_date = '2015-06-01' WHERE actor_id = '{person}'"
    ))
    .await;
    assert_eq!(w.sees(&w.helper, id).await, NO);
    w.db.exec(&format!(
        "UPDATE individuals SET birth_date = '1980-01-01' WHERE actor_id = '{person}'"
    ))
    .await;
    assert_eq!(w.sees(&w.helper, id).await, "opens");
    w.db.exec(&format!(
        "DELETE FROM memberships WHERE actor_id = '{person}'"
    ))
    .await;
    assert_eq!(w.sees(&w.helper, id).await, NO);
    w.db.bootstrap_member(w.t, w.person.actor, w.site, "learner", &[])
        .await;

    // The person's own access closed: the same answer, and no row for a look that showed nothing.
    let logged = "SELECT count(*) FROM audit_log WHERE action = 'assisted.read'";
    for status in ["suspended", "archived"] {
        let set = |to: &str| {
            format!(
                "UPDATE individuals SET kind = 'learner', status = '{to}' WHERE actor_id = '{person}'"
            )
        };
        w.db.exec(&set(status)).await;
        let before = w.db.scalar(logged).await;
        assert_eq!(
            w.sees(&w.helper, id).await,
            NO,
            "ANOTHER ANSWER for a person whose access is closed: {status}"
        );
        assert_eq!(
            w.db.scalar(logged).await,
            before,
            "a look that showed nothing was logged"
        );
        w.db.exec(&set("active")).await;
    }
    assert_eq!(w.sees(&w.helper, id).await, "opens");

    // Its end: by time, then by either side.
    w.sql(
        "asked_at = asked_at - interval '20 minutes', answered_at = answered_at - interval '20 minutes',
         ends_at = ends_at - interval '20 minutes'",
        id,
    )
    .await;
    assert_eq!(w.sees(&w.helper, id).await, NO, "OPEN AFTER ITS TIME");
    for by in [&w.person, &w.helper] {
        let id = w.live().await;
        assert_eq!(w.sees(&w.helper, id).await, "opens");
        w.k.end_assisted(by, id).await.unwrap();
        assert_eq!(w.sees(&w.helper, id).await, NO, "OPEN AFTER IT WAS ENDED");
    }
    w.db.drop_db().await;
}

#[tokio::test]
async fn each_look_is_logged_first_and_the_person_reads_the_list() {
    let Some(w) = world().await else { return };
    let id = w.live().await;
    assert_eq!(w.sees(&w.helper, id).await, "opens");
    // A look that finds nothing keeps its row too.
    let none = RecordId(Uuid::new_v4());
    let r =
        w.k.assisted_get(&w.helper, id, ROUTE, "individuals", none)
            .await;
    assert_eq!(code(r), "record.not_found");
    let rows = format!(
        "SELECT count(*) FROM audit_log WHERE action = 'assisted.read' AND object = '{ROUTE}' AND actor_id = '{0}'
         AND to_value ->> 'helper' = '{0}' AND to_value ->> 'person' = '{1}'",
        w.helper.actor.0, w.person.actor.0
    );
    assert_eq!(w.db.scalar(&rows).await, 2, "A LOOK WITHOUT ITS AUDIT ROW");
    for c in [&w.person, &w.helper] {
        let l = w.k.assisted_reads(c, id).await.unwrap();
        assert_eq!((l.len(), l[0].route.as_str()), (2, ROUTE));
    }
    assert_eq!(
        code(w.k.assisted_reads(&w.admin, id).await),
        "record.not_found",
        "SOMEONE ELSE reads what was looked at"
    );
    // Another request's list is its own.
    w.k.end_assisted(&w.person, id).await.unwrap();
    let next = w.live().await;
    assert_eq!(w.sees(&w.helper, next).await, "opens");
    for (r, n) in [(id, 2), (next, 1)] {
        let l = w.k.assisted_reads(&w.person, r).await.unwrap();
        assert_eq!(l.len(), n, "ANOTHER REQUEST'S LOOKS in the list");
    }
    w.db.drop_db().await;
}

/// The row is written first, and that can take a while: what ends or changes meanwhile opens nothing.
#[tokio::test]
async fn what_ends_while_a_look_waits_opens_nothing() {
    let Some(w) = world().await else { return };
    let gone = format!(
        "DELETE FROM memberships WHERE actor_id = '{}'",
        w.helper.actor.0
    );
    for (what, sql) in [
        (
            "ENDED",
            "UPDATE assisted_requests SET ended_at = now(), ended_by = person_id WHERE accepted",
        ),
        ("THE HELPER'S ROLE LOST", gone.as_str()),
    ] {
        let id = w.live().await;
        let held = w.db.hold("LOCK TABLE audit_log IN SHARE MODE").await;
        let change = async {
            // Until the look waits for the lock.
            while w
                .db
                .scalar("SELECT count(*) FROM pg_locks l JOIN pg_database d ON d.oid = l.database WHERE NOT l.granted AND d.datname = current_database()")
                .await
                == 0
            {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            w.db.exec(sql).await;
            held.release().await;
        };
        let (seen, ()) = tokio::join!(w.sees(&w.helper, id), change);
        assert_eq!(
            seen, "assisted.no_look",
            "OPENED THOUGH {what} while the look waited"
        );
    }
    w.db.drop_db().await;
}

/// A member acting for someone else looks at nobody, whoever they act for.
#[tokio::test]
async fn a_look_is_ones_own() {
    let Some(w) = world().await else { return };
    let id = w.live().await;
    let child = w.member("learner", w.site, &[], Some("2015-01-01")).await;
    w.db.bootstrap_member(w.t, w.helper.actor, w.site, "parent", &[])
        .await;
    w.db.exec(&format!(
        "UPDATE memberships SET children = '[\"{}\"]' WHERE role = 'parent' AND actor_id = '{}'",
        child.actor.0, w.helper.actor.0
    ))
    .await;
    let acting = RequestCtx::on_behalf(w.t, w.helper.actor, child.actor);
    let own = w.k.browse(&acting, "individuals", Browse::default()).await;
    own.expect("a guardian acts for their child");
    assert_eq!(w.sees(&w.helper, id).await, "opens");
    assert_eq!(
        w.sees(&acting, id).await,
        "access.forbidden",
        "ACTING FOR SOMEONE ELSE, a member looked"
    );
    w.db.drop_db().await;
}

/// What only the staff in charge read (a tutor's note) and what only a guardian reads (their child's contacts and birth
/// date): the person reads it, a look does not. A parent's children are listed as they see them.
#[tokio::test]
async fn a_look_never_shows_what_staff_or_a_guardian_read() {
    let Some(w) = world().await else { return };
    let look = async |of: &RequestCtx, entity: &'static str| {
        let r =
            w.k.ask_assisted(&w.helper, of.actor.0, 15, "a page is empty");
        let id = r.await.expect("asked").id;
        w.k.answer_assisted(of, id, true).await.expect("yes");
        w.look(&w.helper, id, entity).await.expect("a look")
    };
    let tutor = w.member("tutor", w.site, &[], ADULT).await;
    let session = Uuid::new_v4();
    w.db.exec(&format!(
        "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title, starts_at, ends_at)
         VALUES ('{t}', '{session}', '{s}', '{p}', '{b}', 'planned', 'Maths', '2025-12-24', '2025-12-24 01:00');
         INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, provider_id, attendance_note, joined_at)
         VALUES ('{t}', gen_random_uuid(), '{session}', '{s}', '{b}', 'beneficiary', '{p}', 'left early', '2025-12-24')",
        t = w.t.0, s = w.site, p = tutor.actor.0, b = w.person.actor.0
    ))
    .await;
    let note = |p: &Page| p.rows[0].get("attendance_note").cloned();
    let own =
        w.k.browse(&tutor, "participations", Browse::default())
            .await;
    assert_eq!(
        note(&own.expect("the tutor's list")),
        Some(Value::Text("left early".into()))
    );
    let seen = look(&tutor, "participations").await;
    assert_eq!(
        note(&seen),
        Some(Value::Null),
        "WHAT ONLY THE STAFF IN CHARGE READ was shown"
    );

    let parent = w.member("parent", w.site, &[], ADULT).await;
    let child = w.member("learner", w.site, &[], Some("2015-01-01")).await;
    w.db.exec(&format!(
        "UPDATE individuals SET kind = 'learner', email = 'kid@example.test' WHERE actor_id = '{c}';
         UPDATE memberships SET children = '[\"{c}\"]' WHERE actor_id = '{p}'",
        c = child.actor.0,
        p = parent.actor.0
    ))
    .await;
    // The one row a parent reads: their child's, without its account.
    let theirs = |p: &Page| {
        let row = p.rows.first().filter(|_| p.total == 1);
        row.map(|r| ["email", "birth_date"].map(|f| r.get(f) != Some(&Value::Null)))
    };
    let own = w.k.browse(&parent, "individuals", Browse::default()).await;
    assert_eq!(theirs(&own.expect("the parent's list")), Some([true, true]));
    let seen = theirs(&look(&parent, "individuals").await);
    assert!(seen.is_some(), "A CHILD THE PARENT SEES is missing");
    assert_eq!(
        seen,
        Some([false, false]),
        "WHAT ONLY A GUARDIAN READS was shown"
    );
    w.db.drop_db().await;
}

/// The session reads and cannot write, whatever is asked of it; and a name read through a reference
/// (`read: kernel`) is one of a table the look shows.
#[tokio::test]
async fn a_look_reads_only_and_names_nobody_of_a_closed_table() {
    let Some(w) = world().await else { return };
    let session = Uuid::new_v4();
    w.db.exec(&format!(
        "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title, starts_at, ends_at)
         VALUES ('{}', '{session}', '{}', '{}', '{}', 'planned', 'Maths', '2025-12-24', '2025-12-24 01:00')",
        w.t.0, w.site, w.helper.actor.0, w.person.actor.0
    ))
    .await;
    let id = w.live().await;
    let (mut s, theirs) = w.k.look(&w.helper, id, ROUTE).await.expect("a look");
    let wrote =
        s.tx.query(&crate::query::Built {
            sql: "SELECT current_setting('transaction_read_only') WHERE $1::uuid IS NOT NULL"
                .into(),
            params: vec![crate::db::Param::Uuid(w.t.0)],
        })
        .await
        .expect("asked");
    assert_eq!(
        wrote[0].get::<_, String>(0),
        "on",
        "A LOOK'S TRANSACTION can write"
    );
    let site = |p: &Page| p.rows[0].get("site_label").cloned();
    let own =
        w.k.browse(&w.person, "occurrences", Browse::default())
            .await;
    assert!(matches!(
        site(&own.expect("their list")),
        Some(Value::Text(_))
    ));
    s.look = Some(["occurrences".to_string()].into());
    let seen =
        w.k.browse_on(Some(s), &theirs, "occurrences", Browse::default());
    assert_eq!(
        site(&seen.await.expect("a look")),
        Some(Value::Null),
        "A NAME OF A TABLE NOT LISTED was shown"
    );
    w.db.drop_db().await;
}

/// A pack that lists a table there is not is refused when the kernel is built, not when somebody looks.
#[tokio::test]
async fn a_pack_lists_real_tables_for_a_look() {
    let Some(w) = new_world().await else { return };
    let src = manifest::tutoring_sources();
    let files: Vec<(String, String)> = (src.files.iter())
        .map(|(p, t)| {
            let t = t.replace(
                "assisted.tables: [org_units,",
                "assisted.tables: [no_table,",
            );
            (p.to_string(), t)
        })
        .collect();
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: files
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .expect("pack");
    let k = w.db.kernel(Arc::new(FixedClock(NOW))).with_manifest(&m);
    let e = k.roles_from_tenant_data().err();
    let e = format!("{:?}", e.expect("A TABLE THERE IS NOT was taken"));
    assert!(e.contains("no table no_table"), "{e}");
    w.db.drop_db().await;
}
