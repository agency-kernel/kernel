//! ADR 048 point 7: the transaction that closes a person's access when their erase is due, and what refuses it.
use std::sync::Arc;

use kernel_api::{
    ActorId, Cause, PortError, Record, RecordId, Records, RequestCtx, TenantId, Value,
};
use tokio_postgres::Client;
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::erase::request::{Erasure, Whom};
use crate::identity::codes::digest;
use crate::{Kernel, KernelError, PrincipalInfo, StaticDirectory};

pub(super) const DAY: i64 = 86_400;
/// After the wait of 14 days.
pub(super) const DUE: i64 = NOW + 15 * DAY;
pub(super) const ISSUER: &str = "https://id.example.test";

pub(super) struct World {
    pub(super) db: TestDb,
    pub(super) sql: Client,
    /// The kernel on the day the wait is over.
    pub(super) k: Arc<Kernel>,
    pub(super) a: TenantFx,
}

/// One transaction as the kernel: `$do` with a session and its context.
macro_rules! unit {
    ($k:expr, $t:expr, |$s:ident, $c:ident| $do:expr) => {{
        let $c = RequestCtx::system($t, Cause::Timer);
        let $s = $k.open(&$c, true).await.expect("open");
        let r: Result<_, KernelError> = $do.await;
        $k.finish($s, r).await
    }};
}

pub(super) async fn world() -> Option<World> {
    let db = TestDb::new().await?;
    let sql = db.admin().await;
    let a = seed_tenant(&sql, "public").await;
    add_tenant(&sql, a.id.0, "shared", None, None).await;
    let k = Arc::new(db.kernel(Arc::new(StaticDirectory::default()), DUE, 4, &[]));
    let w = World { db, sql, k, a };
    // The agency keeps an administrator of its own.
    let admin = Uuid::new_v4();
    w.seat(w.a.id, admin, "manager", &[w.a.org.net], &[]).await;
    w.seat(w.a.id, admin, "coordinator", &[w.a.org.net], &[])
        .await;
    w.person(w.a.id, admin, "staff").await;
    Some(w)
}

impl World {
    pub(super) async fn run(&self, sql: &str) {
        let r = self.sql.batch_execute(sql).await;
        r.unwrap_or_else(|e| panic!("{:?}\n{sql}", e.as_db_error()));
    }

    pub(super) async fn count(&self, sql: &str) -> i64 {
        let r = self.sql.query_one(sql, &[]).await;
        r.unwrap_or_else(|e| panic!("{:?}\n{sql}", e.as_db_error()))
            .get(0)
    }

    pub(super) async fn seat(
        &self,
        t: TenantId,
        who: Uuid,
        role: &str,
        scope: &[Uuid],
        children: &[Uuid],
    ) -> Uuid {
        let (id, unit) = (Uuid::new_v4(), self.a.org.sites[0][0]);
        let list = |v: &[Uuid]| serde_json::json!(v);
        let (scope, children) = (list(scope), list(children));
        self.run(&format!(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope, children) \
             VALUES ('{}', '{id}', '{who}', '{unit}', '{role}', '{scope}', '{children}')",
            t.0
        ))
        .await;
        id
    }

    pub(super) async fn person(&self, t: TenantId, who: Uuid, kind: &str) -> Uuid {
        let (id, site) = (Uuid::new_v4(), self.a.org.sites[0][0]);
        self.run(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id) \
             VALUES ('{}', '{id}', '{site}', 'Ann', 'Example', '{kind}', '{who}')",
            t.0
        ))
        .await;
        id
    }

    /// A tutor whose erase was asked and is due.
    pub(super) async fn due(&self, who: Uuid) -> Uuid {
        self.seat(self.a.id, who, "tutor", &[], &[]).await;
        let record = self.person(self.a.id, who, "tutor").await;
        self.ask(who).await;
        record
    }

    pub(super) async fn ask(&self, who: Uuid) {
        let early = self
            .db
            .kernel(Arc::new(StaticDirectory::default()), NOW, 2, &[]);
        let ctx = RequestCtx::user(self.a.id, ActorId(who));
        let whom = Whom {
            person: who,
            record: None,
        };
        unit!(early, self.a.id, |s, _c| early.erase_ask(&s, &ctx, whom)).expect("ask");
    }

    pub(super) async fn start(&self, who: Uuid) -> Result<Option<Erasure>, KernelError> {
        let ctx = RequestCtx::system(self.a.id, Cause::Timer);
        self.k.erase_start(&ctx, who).await
    }

    pub(super) async fn open(&self, who: Uuid) -> Erasure {
        let e = unit!(self.k, self.a.id, |s, _c| self
            .k
            .erase_open(&s, self.a.id, who));
        e.expect("open").expect("a request")
    }

    /// In `case`, refused with `code`, on the request too, and the person's access is as it was.
    async fn refused(&self, who: Uuid, case: &str, code: &str, seats: i64) {
        let got = match self.start(who).await {
            Err(KernelError::Refused(r) | KernelError::Invalid(r)) => r.code.to_string(),
            r => panic!("ERASE NOT REFUSED, {case}: {r:?}"),
        };
        assert_eq!(got, code, "{case}");
        let e = self.open(who).await;
        assert_eq!(e.started_at, None, "ERASE STARTED THOUGH REFUSED");
        let (why, when) = e.refused.expect("ERASE REFUSED WITHOUT SAYING WHY");
        assert_eq!((why.as_str(), when.timestamp()), (code, DUE));
        let live = format!(
            "SELECT count(*) FROM memberships WHERE actor_id = '{who}' AND ends_at IS NULL"
        );
        assert_eq!(self.count(&live).await, seats, "ERASE REFUSED HALF DONE");
    }
}

#[tokio::test]
async fn when_it_is_due_everything_of_the_person_closes_at_once() {
    let Some(w) = world().await else { return };
    let t = w.a.id;
    let (gone, other, child, helper) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let b = TenantId(Uuid::new_v4());
    add_tenant(&w.sql, b.0, "shared", None, None).await;
    let record = w.due(gone).await;
    // The same actor has a second record and role, a child with another guardian, and is somebody's child.
    let second = w.person(t, gone, "guardian").await;
    w.seat(t, gone, "parent", &[], &[child]).await;
    w.seat(t, child, "learner", &[], &[]).await;
    w.person(t, child, "learner").await;
    let keeper = w.seat(t, other, "parent", &[], &[child, gone]).await;
    let theirs = w.person(t, other, "guardian").await;
    let elsewhere = w.seat(b, gone, "tutor", &[], &[]).await;
    let unit = w.a.org.sites[0][0];
    for (id, from, to, until) in [
        (1, gone, helper, "NULL"),
        (2, helper, gone, "NULL"),
        (3, helper, other, "NULL"),
        (4, gone, other, "'2026-01-01Z'"),
    ] {
        w.run(&format!(
            "INSERT INTO delegations (tenant_id, id, actor_id, subject_id, org_unit_id, until) \
             VALUES ('{}', '{}', '{from}', '{to}', '{unit}', {until})",
            t.0,
            Uuid::from_u128(id)
        ))
        .await;
    }
    let popup = |id: &str, people: &[Uuid]| serde_json::json!({ "id": id, "people": people });
    let named = |first: &[Uuid]| {
        serde_json::json!({ "popups": [
            popup("two", first), popup("one", &[gone]), popup("theirs", &[other]), { "id": "all" }
        ] })
    };
    let before = named(&[gone, other]);
    w.run(&format!(
        "INSERT INTO popups (tenant_id, id, draft, live, version) VALUES ('{}', '{}', '{before}', '{before}', 1)",
        t.0,
        Uuid::new_v4()
    ))
    .await;
    for (who, subject) in [(gone, "sub-gone"), (other, "sub-other")] {
        let account = Uuid::new_v4();
        w.run(&format!(
            "INSERT INTO accounts (id, issuer, subject) VALUES ('{account}', '{ISSUER}', '{subject}')"
        ))
        .await;
        let mut at = vec![t];
        at.extend((who == gone).then_some(b));
        for t in at {
            w.run(&format!(
                "INSERT INTO account_links (tenant_id, id, account_id, actor_id) VALUES ('{}', '{}', '{account}', '{who}'); \
                 INSERT INTO signups (tenant_id, id, org_unit_id, issuer, subject, email, name, account_type, \
                 terms_version, terms_accepted_at, status) VALUES ('{}', '{}', '{unit}', '{ISSUER}', '{subject}', \
                 'ann@example.test', 'Ann', 'parent', '1', now(), 'requested')",
                t.0,
                Uuid::new_v4(),
                t.0,
                Uuid::new_v4()
            ))
            .await;
        }
        let mine = if who == gone { record } else { theirs };
        let kept = [
            digest(&[ISSUER, subject]),
            crate::contact_codes::account("individuals", mine),
        ];
        for k in kept {
            w.run(&format!(
                "INSERT INTO signup_codes (tenant_id, id, account, channel, address, code_hash, expires_at, sent_at) \
                 VALUES ('{}', '{}', '{k}', 'email', '{subject}@example.test', 'x', now(), now())",
                t.0,
                Uuid::new_v4()
            ))
            .await;
        }
    }

    for who in [gone, other] {
        w.run(&format!(
            "INSERT INTO availabilities (tenant_id, id, site_id, party_id, kind, weekday, start_minute, end_minute, valid_from, status) \
             VALUES ('{}', '{}', '{unit}', '{who}', 'available', 'mon', 60, 120, DATE '2026-09-01', 'active'); \
             INSERT INTO capacities (tenant_id, id, site_id, party_id, slots, remaining, status) \
             VALUES ('{}', '{}', '{unit}', '{who}', 2, 2, 'active')",
            t.0,
            Uuid::new_v4(),
            t.0,
            Uuid::new_v4()
        ))
        .await;
    }

    let e = w.start(gone).await.expect("start").expect("due");
    assert_eq!(e.started_at.map(|x| x.timestamp()), Some(DUE));

    let n = async |what: &str| w.count(&format!("SELECT count(*) FROM {what}")).await;
    let at = format!("tenant_id = '{}'", t.0);
    let live = n(&format!(
        "memberships WHERE {at} AND actor_id = '{gone}' AND (ends_at IS NULL OR ends_at > to_timestamp({DUE}))"
    ))
    .await;
    assert_eq!(live, 0, "ERASED PERSON STILL HAS A ROLE");
    let far = n(&format!(
        "memberships WHERE id = '{elsewhere}' AND ends_at IS NULL"
    ))
    .await;
    assert_eq!(far, 1, "ERASE REACHED ANOTHER AGENCY");
    let kept = n(&format!(
        "memberships WHERE id = '{keeper}' AND ends_at IS NULL AND children = '[\"{child}\"]'"
    ))
    .await;
    assert_eq!(kept, 1, "ERASED PERSON STILL SOMEBODY'S CHILD");
    let still = n(&format!(
        "delegations WHERE '{gone}' IN (actor_id, subject_id) AND until IS NULL"
    ))
    .await;
    assert_eq!(still, 0, "ERASED PERSON STILL IN A DELEGATION");
    let past = n("delegations WHERE until = '2026-01-01Z'");
    assert_eq!(past.await, 1, "ERASE MOVED A DELEGATION THAT WAS OVER");
    assert_eq!(
        n("delegations WHERE until IS NULL").await,
        1,
        "the others' stays"
    );
    // Out of the popup of two; the one for them alone keeps the id, for without it everyone would see it.
    let popups = w
        .sql
        .query_one("SELECT draft, live, version FROM popups", &[]);
    let popups = popups.await.expect("popups");
    for i in [0, 1] {
        let doc: serde_json::Value = popups.get(i);
        assert_eq!(doc, named(&[other]), "ERASED PERSON AND THE POPUPS");
    }
    assert_eq!(popups.get::<_, i64>(2), 2);
    for (table, by, left) in [
        ("account_links", format!("actor_id = '{gone}'"), 1),
        ("account_links", format!("actor_id = '{other}'"), 1),
        ("signups", "subject = 'sub-gone'".to_string(), 1),
        ("signups", "subject = 'sub-other'".to_string(), 1),
        (
            "signup_codes",
            "address = 'sub-gone@example.test'".to_string(),
            0,
        ),
        (
            "signup_codes",
            "address = 'sub-other@example.test'".to_string(),
            2,
        ),
    ] {
        let got = n(&format!("{table} WHERE {by}")).await;
        assert_eq!(got, left, "ERASE OF A LOGIN: {table} {by}");
        let own = n(&format!("{table} WHERE {by} AND {at}")).await;
        let gone = by.contains("gone") || by.contains(&gone.to_string());
        assert_eq!(own > 0, !gone, "ERASE OF A LOGIN HERE: {table} {by}");
    }
    let shut = n(&format!(
        "individuals WHERE id IN ('{record}', '{second}') AND status = 'archived' AND version = 2"
    ))
    .await;
    assert_eq!(shut, 2, "ERASE LEFT A RECORD OPEN");
    assert_eq!(
        n("individuals WHERE status = 'active'").await,
        3,
        "ERASE CLOSED ANOTHER'S RECORD"
    );
    let told = n(&format!(
        "trail WHERE {at} AND entity = 'individuals' AND action = 'erase' AND from_state = 'active' \
         AND to_state = 'archived' AND record_id IN ('{record}', '{second}')"
    ))
    .await;
    assert_eq!(told, 2, "ERASE LEFT NO TRACE");
    for table in ["availabilities", "capacities"] {
        let open = n(&format!(
            "{table} WHERE status = 'active' AND party_id = '{gone}'"
        ))
        .await;
        assert_eq!(open, 0, "ERASED PERSON STILL ON OFFER: {table}");
        let theirs = n(&format!("{table} WHERE status = 'active'")).await;
        assert_eq!(theirs, 1, "ERASE CLOSED ANOTHER'S OFFER: {table}");
    }
    for (table, action, rows) in [
        ("memberships", "end", 2),
        ("memberships", "erase", 1),
        ("delegations", "erase", 2),
        ("popups", "erase", 1),
        ("availabilities", "erase", 1),
        ("capacities", "erase", 1),
    ] {
        let told = n(&format!(
            "trail WHERE {at} AND entity = '{table}' AND action = '{action}'"
        ))
        .await;
        assert_eq!(told, rows, "ERASE LEFT NO TRACE: {action} {table}");
    }
    // It starts once.
    assert_eq!(w.start(gone).await.expect("again"), None);
}

#[tokio::test]
async fn a_request_that_waits_or_is_held_does_not_start() {
    let Some(w) = world().await else { return };
    let (who, t) = (Uuid::new_v4(), w.a.id);
    w.due(who).await;
    let early =
        w.db.kernel(Arc::new(StaticDirectory::default()), DUE - 2 * DAY, 2, &[]);
    let ctx = RequestCtx::system(t, Cause::Timer);
    let r = early.erase_start(&ctx, who).await;
    assert!(matches!(r, Ok(None)), "ERASE BEFORE ITS DATE: {r:?}");
    let whom = Whom {
        person: who,
        record: None,
    };
    unit!(w.k, t, |s, c| w.k.erase_hold(&s, &c, whom)).expect("hold");
    assert_eq!(
        w.start(who).await.expect("held"),
        None,
        "ERASE THOUGH IT IS HELD"
    );
    assert_eq!(w.open(who).await.refused, None);
    unit!(w.k, t, |s, c| w.k.erase_let_go(&s, &c, who)).expect("let go");
    assert!(w.start(who).await.expect("start").is_some());
}

#[tokio::test]
async fn what_refuses_an_erase_is_asked_again_when_it_is_due() {
    let Some(w) = world().await else { return };
    let (t, site) = (w.a.id, w.a.org.sites[0][0]);

    // A pair opened meanwhile.
    let who = Uuid::new_v4();
    w.due(who).await;
    w.run(&format!(
        "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, \
         starts_on, status) VALUES ('{}', '{}', '{site}', 'pair', '{}', '{who}', '{}', DATE '2026-09-01', 'paused')",
        t.0,
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4()
    ))
    .await;
    w.refused(who, "AN OPEN PAIR", "individual.archive_open_pair", 1)
        .await;
    w.run("UPDATE engagements SET status = 'ended'").await;
    let e = w.start(who).await.expect("start").expect("due");
    assert_eq!(e.refused, None, "ERASE STARTED BUT STILL SAYS REFUSED");

    // The record is archived already: the pair still refuses.
    let who = Uuid::new_v4();
    w.due(who).await;
    w.run(&format!(
        "UPDATE individuals SET status = 'archived' WHERE actor_id = '{who}'; \
         UPDATE engagements SET status = 'active', provider_id = '{who}'"
    ))
    .await;
    w.refused(
        who,
        "AN OPEN PAIR OF AN ARCHIVED RECORD",
        "individual.archive_open_pair",
        1,
    )
    .await;

    // A session to come; one never closed that is over does not count.
    for given in [true, false] {
        let (who, x) = (Uuid::new_v4(), Uuid::new_v4());
        w.due(who).await;
        let (provider, beneficiary) = if given { (who, x) } else { (x, who) };
        let mut o = Occ {
            site,
            provider,
            beneficiary,
            substitute: None,
            status: "planned",
            starts_at: DUE - DAY,
        };
        insert_occ(&w.sql, "public", t, &o).await;
        o.starts_at = DUE + DAY;
        let next = insert_occ(&w.sql, "public", t, &o).await;
        w.refused(who, "A SESSION TO COME", "individual.erase_open_session", 1)
            .await;
        w.run(&format!(
            "UPDATE occurrences SET status = 'cancelled' WHERE id = '{next}'"
        ))
        .await;
        assert!(w.start(who).await.expect("start").is_some());
    }
}

#[tokio::test]
async fn an_erase_leaves_no_child_without_a_guardian_and_no_agency_without_an_admin() {
    let Some(w) = world().await else { return };
    let t = w.a.id;
    let (who, other, child) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    w.due(who).await;
    w.seat(t, who, "parent", &[], &[child]).await;
    w.seat(t, child, "learner", &[], &[]).await;
    let pupil = w.person(t, child, "learner").await;
    w.refused(who, "THE ONLY GUARDIAN", "erase.only_guardian", 2)
        .await;
    // Another guardian whose own record is closed is none.
    w.seat(t, other, "parent", &[], &[child]).await;
    let closed = w.person(t, other, "guardian").await;
    w.run(&format!(
        "UPDATE individuals SET status = 'archived' WHERE id = '{closed}'"
    ))
    .await;
    w.refused(
        who,
        "THE OTHER GUARDIAN IS CLOSED",
        "erase.only_guardian",
        2,
    )
    .await;
    // A child who has left needs none.
    w.run(&format!(
        "UPDATE individuals SET status = 'archived' WHERE id = '{pupil}'"
    ))
    .await;
    assert!(w.start(who).await.expect("start").is_some());

    // Two admin roles of one person are not two administrators (`admin.roles` is the manager).
    let who = Uuid::new_v4();
    w.seat(t, who, "manager", &[w.a.org.net], &[]).await;
    w.seat(t, who, "manager", &[w.a.org.net], &[]).await;
    w.person(t, who, "staff").await;
    w.ask(who).await;
    w.run(&format!(
        "UPDATE memberships SET ends_at = to_timestamp({NOW}) WHERE role IN ('coordinator', 'manager') AND actor_id <> '{who}'"
    ))
    .await;
    w.refused(who, "THE LAST ADMIN", "membership.last_admin", 2)
        .await;
}

/// Once an erase has started nothing brings the person back: not a form opened before, not a new row, whoever writes.
#[tokio::test]
async fn nothing_is_written_back_about_an_erased_person() {
    let Some(w) = world().await else { return };
    let (t, site) = (w.a.id, w.a.org.sites[0][0]);
    let staff = ActorId(Uuid::new_v4());
    let dir = StaticDirectory::default();
    let sites = w.a.org.sites[0].clone();
    dir.insert(
        t,
        staff,
        PrincipalInfo::single("coordinator", sites, vec![]),
    );
    let k = w.db.kernel(Arc::new(dir), DUE, 2, &[]);
    let staff = RequestCtx::user(t, staff);
    let timer = RequestCtx::system(t, Cause::Timer);
    let text = |f: &str, v: &str| (f.to_string(), Value::Text(v.into()));
    let id = |f: &str, v: Uuid| (f.to_string(), Value::Uuid(v));
    let of = |r: &Record| match r["id"] {
        Value::Uuid(u) => RecordId(u),
        _ => panic!("no id"),
    };

    // A pupil and their tutor. The pupil is erased; whoever else has the same rows keeps writing.
    let mut people = vec![];
    for _ in 0..2 {
        let (tutor, pupil) = (Uuid::new_v4(), Uuid::new_v4());
        w.seat(t, tutor, "tutor", &[], &[]).await;
        w.person(t, tutor, "tutor").await;
        w.seat(t, pupil, "learner", &[], &[]).await;
        let record = w.person(t, pupil, "learner").await;
        let o = Occ {
            site,
            provider: tutor,
            beneficiary: pupil,
            substitute: None,
            status: "planned",
            starts_at: DUE - DAY,
        };
        let held = RecordId(insert_occ(&w.sql, "public", t, &o).await);
        let bare = RecordId(insert_occ(&w.sql, "public", t, &o).await);
        let free = Record::from([
            id("site_id", site),
            id("party_id", pupil),
            text("kind", "available"),
            text("weekday", "mon"),
            ("start_minute".into(), Value::Int(60)),
            ("end_minute".into(), Value::Int(120)),
            (
                "valid_from".into(),
                Value::Date("2026-09-01".parse().expect("a date")),
            ),
        ]);
        let report = |o: RecordId| {
            Record::from([
                id("occurrence_id", o.0),
                id("site_id", site),
                id("author_id", tutor),
                id("beneficiary_id", pupil),
            ])
        };
        let written = k.create(&timer, "reports", report(held)).await;
        let written = of(&written.expect("a report"));
        people.push((pupil, RecordId(record), free, report(bare), written, held));
    }
    w.ask(people[0].0).await;
    assert!(w.start(people[0].0).await.expect("start").is_some());

    for (i, (_, record, free, report, written, held)) in people.into_iter().enumerate() {
        let v = i64::from(i == 0) + 1;
        // Not a field the erase empties: this record takes no change at all.
        let share = text("gender", "female");
        let note = at_version(Record::from([share]), v);
        let body = at_version(Record::from([text("summary", "back again")]), 1);
        let title = at_version(Record::from([text("title", "back again")]), 1);
        let class = at_version(Record::from([text("class_name", "3B")]), 1);
        let got = [
            (
                "OWN RECORD",
                k.update(&staff, "individuals", record, note).await,
            ),
            ("A NEW ROW", k.create(&staff, "availabilities", free).await),
            ("A NEW REPORT", k.create(&timer, "reports", report).await),
            ("A TEXT", k.update(&staff, "reports", written, body).await),
            (
                "A TITLE",
                k.update(&staff, "occurrences", held, title).await,
            ),
        ];
        for (what, r) in got {
            let code = match r {
                Err(PortError::Refused(r)) => Some(r.code),
                Err(e) => panic!("{what} {i}: {e:?}"),
                Ok(_) => None,
            };
            let refused = (i == 0).then_some("record.forgotten");
            assert_eq!(
                code.as_deref(),
                refused,
                "WRITTEN BACK AFTER AN ERASE: {what} {i}"
            );
        }
        // What stays may still change: the session is the tutor's too.
        if i == 0 {
            let r = k.update(&staff, "occurrences", held, class).await;
            r.expect("a field that names nobody");
        }
    }
    let gone = w.sql.query_one("SELECT person_id FROM erasures", &[]);
    let gone: Uuid = gone.await.expect("an erase").get(0);
    let got = unit!(w.k, t, |s, _c| w
        .k
        .link_account(&s, t, ISSUER, "back", gone, None, true));
    assert!(
        matches!(&got, Err(KernelError::Refused(r)) if r.code == "record.forgotten"),
        "ERASED PERSON LINKED TO A LOGIN: {got:?}"
    );
}

impl World {
    fn at_due(&self) -> RequestCtx {
        RequestCtx::system(self.a.id, Cause::Timer)
    }

    pub(super) async fn session(
        &self,
        provider: Uuid,
        substitute: Option<Uuid>,
        starts_at: i64,
    ) -> Uuid {
        let o = Occ {
            site: self.a.org.sites[0][0],
            provider,
            beneficiary: Uuid::new_v4(),
            substitute,
            status: "planned",
            starts_at,
        };
        insert_occ(&self.sql, "public", self.a.id, &o).await
    }

    async fn joins(&self, who: Uuid, session: Uuid, role: &str, status: &str) {
        self.run(&format!(
            "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, status) \
             VALUES ('{}', '{}', '{session}', '{}', '{who}', '{role}', '{status}')",
            self.a.id.0,
            Uuid::new_v4(),
            self.a.org.sites[0][0]
        ))
        .await;
    }

    async fn pair(&self, provider: Uuid) {
        self.run(&format!(
            "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, \
             starts_on, status) VALUES ('{}', '{}', '{}', 'pair', '{}', '{provider}', '{}', DATE '2026-09-01', 'active')",
            self.a.id.0,
            Uuid::new_v4(),
            self.a.org.sites[0][0],
            Uuid::new_v4(),
            Uuid::new_v4()
        ))
        .await;
    }

    pub(super) async fn of(&self, table: &str, field: &str, who: Uuid) -> i64 {
        self.count(&format!(
            "SELECT count(*) FROM {table} WHERE {field} = '{who}'"
        ))
        .await
    }

    /// A worker holds a message to the sign-up of `who`.
    pub(super) async fn writes_to_a_sign_up(&self, who: Uuid) {
        let (t, unit) = (self.a.id, self.a.org.sites[0][0]);
        self.login(who, "writes").await;
        let signup = Uuid::new_v4();
        self.run(&format!(
        "INSERT INTO signups (tenant_id, id, org_unit_id, issuer, subject, email, name, account_type, \
         terms_version, terms_accepted_at, status) VALUES ('{}', '{signup}', '{unit}', '{ISSUER}', 'writes', \
         'ann@example.test', 'Ann', 'parent', '1', now(), 'requested'); \
         INSERT INTO deliveries (tenant_id, id, flow, step, recipient_id, channel, record_id, occurrence_key, template, \
         params, targets, state, next_at, lease_owner, lease_until) VALUES ('{}', '{}', 'f', 's', '{who}', 'email', '{signup}', 'k', 'x', \
         '{{}}', '[]', 'sending', now(), '{who}', now())",
        t.0,
        t.0,
        Uuid::new_v4()
    ))
    .await;
    }

    pub(super) async fn login(&self, who: Uuid, subject: &str) {
        let account = Uuid::new_v4();
        self.run(&format!(
            "INSERT INTO accounts (id, issuer, subject) VALUES ('{account}', '{ISSUER}', '{subject}'); \
             INSERT INTO account_links (tenant_id, id, account_id, actor_id) VALUES ('{}', '{}', '{account}', '{who}')",
            self.a.id.0,
            Uuid::new_v4()
        ))
        .await;
    }
}

/// Whoever they are at a session still to come, and whether or not they have a record.
#[tokio::test]
async fn whoever_is_awaited_somewhere_is_not_erased() {
    let Some(w) = world().await else { return };
    let someone = Uuid::new_v4;
    // More sessions behind them than a relation reads: none of them is to come.
    let who = someone();
    w.due(who).await;
    for day in 1..=i64::from(w.k.limits.related) + 1 {
        w.session(who, None, DUE - day * DAY).await;
    }
    let sub = w.session(someone(), Some(who), DUE + DAY).await;
    w.refused(who, "A SUBSTITUTE", "individual.erase_open_session", 1)
        .await;
    w.run(&format!(
        "UPDATE occurrences SET substitute_id = NULL WHERE id = '{sub}'"
    ))
    .await;
    // One who was taken off the list is awaited by nobody.
    let list = w.session(someone(), None, DUE + DAY).await;
    w.joins(who, list, "organiser", "removed").await;
    let old = w.session(someone(), None, DUE - DAY).await;
    w.joins(who, old, "organiser", "active").await;
    assert!(w.start(who).await.expect("start").is_some());
    let who = someone();
    w.due(who).await;
    w.joins(who, list, "beneficiary", "active").await;
    w.refused(who, "A PARTICIPANT", "individual.erase_open_session", 1)
        .await;

    // A role and no record.
    let who = someone();
    w.seat(w.a.id, who, "tutor", &[], &[]).await;
    w.ask(who).await;
    w.pair(who).await;
    w.refused(
        who,
        "A PAIR AND NO RECORD",
        "individual.archive_open_pair",
        1,
    )
    .await;
    w.run(&format!(
        "UPDATE engagements SET status = 'ended' WHERE provider_id = '{who}'"
    ))
    .await;
    let next = w.session(who, None, DUE + DAY).await;
    w.refused(
        who,
        "A SESSION AND NO RECORD",
        "individual.erase_open_session",
        1,
    )
    .await;
    w.run(&format!("DELETE FROM occurrences WHERE id = '{next}'"))
        .await;
    assert!(w.start(who).await.expect("start").is_some());
}

/// Asked for a record nobody signed in with, then linked to an account during the wait: the whole person goes.
#[tokio::test]
async fn a_person_linked_during_the_wait_is_erased_whole() {
    let Some(w) = world().await else { return };
    let t = w.a.id;
    for asked_twice in [true, false] {
        let who = Uuid::new_v4();
        let record = w.person(t, who, "tutor").await;
        w.run(&format!(
            "UPDATE individuals SET actor_id = NULL WHERE id = '{record}'"
        ))
        .await;
        w.ask(record).await;
        w.seat(t, who, "tutor", &[], &[]).await;
        w.login(who, &format!("late-{asked_twice}")).await;
        w.run(&format!(
            "UPDATE individuals SET actor_id = '{who}' WHERE id = '{record}'"
        ))
        .await;
        if asked_twice {
            // Another request, or a stop, of the same person.
            w.ask(who).await;
            let got = w.start(record).await;
            assert!(
                matches!(&got, Err(KernelError::Refused(r)) if r.code == "erase.asked_twice"),
                "TWO REQUESTS OF ONE PERSON: {got:?}"
            );
            assert_eq!(w.of("account_links", "actor_id", who).await, 1);
            continue;
        }
        let e = w.start(record).await.expect("start").expect("due");
        let live = w
            .count(&format!(
                "SELECT count(*) FROM memberships WHERE actor_id = '{who}' AND ends_at IS NULL"
            ))
            .await;
        assert_eq!(live, 0, "LINKED PERSON KEPT THEIR ROLE");
        let links = w.of("account_links", "actor_id", who).await;
        assert_eq!(links, 0, "LINKED PERSON KEPT THEIR LOGIN");
        assert_eq!(e.whom.person, who, "THE REQUEST IS STILL OF THE RECORD");
    }
}

/// A request covers every record the person had when it was asked. One that leads elsewhere since is neither left
/// behind in silence nor taken along: nothing starts, and the request says why.
#[tokio::test]
async fn a_record_that_left_the_person_during_the_wait_stops_the_erase() {
    let Some(w) = world().await else { return };
    let t = w.a.id;
    let other = Uuid::new_v4();
    w.seat(t, other, "tutor", &[], &[]).await;
    for (case, second, to) in [
        ("THE ONLY RECORD, UNLINKED", false, "NULL".to_string()),
        (
            "THE ONLY RECORD, OF ANOTHER NOW",
            false,
            format!("'{other}'"),
        ),
        ("A SECOND RECORD, UNLINKED", true, "NULL".to_string()),
        (
            "A SECOND RECORD, OF ANOTHER NOW",
            true,
            format!("'{other}'"),
        ),
    ] {
        let who = Uuid::new_v4();
        w.seat(t, who, "tutor", &[], &[]).await;
        let mut record = w.person(t, who, "tutor").await;
        if second {
            record = w.person(t, who, "tutor").await;
        }
        w.ask(who).await;
        w.run(&format!(
            "UPDATE individuals SET actor_id = {to} WHERE id = '{record}'"
        ))
        .await;
        w.refused(who, case, "erase.record_moved", 1).await;
        let kept = format!(
            "SELECT count(*) FROM individuals WHERE id = '{record}' AND status = 'active' AND first_name = 'Ann'"
        );
        assert_eq!(w.count(&kept).await, 1, "ANOTHER'S RECORD CLOSED, {case}");
        // Linked back, the request goes on.
        w.run(&format!(
            "UPDATE individuals SET actor_id = '{who}' WHERE id = '{record}'"
        ))
        .await;
        assert!(w.start(who).await.expect(case).is_some(), "{case}");
    }
}

/// A stop on a person is one on each record they had then: taken from their account, none is erased behind the stop.
#[tokio::test]
async fn a_stop_stays_on_a_record_that_left_the_person() {
    let Some(w) = world().await else { return };
    let t = w.a.id;
    let by = RequestCtx::user(t, ActorId(Uuid::new_v4()));
    for case in [
        "STOPPED",
        "STOPPED, THEN CALLED OFF",
        "STOPPED, THEN ASKED",
        "ASKED, LINKED, THEN STOPPED",
        "STOPPED, LINKED, STOPPED AGAIN",
    ] {
        let who = Uuid::new_v4();
        let whom = Whom {
            person: who,
            record: None,
        };
        // The record is linked after the first of them.
        match case {
            "ASKED, LINKED, THEN STOPPED" => w.ask(who).await,
            "STOPPED, LINKED, STOPPED AGAIN" => {
                unit!(w.k, t, |s, _c| w.k.erase_hold(&s, &by, whom)).expect("hold");
            }
            _ => {}
        }
        let record = w.person(t, who, "tutor").await;
        if case == "STOPPED, THEN CALLED OFF" {
            w.ask(who).await;
        }
        unit!(w.k, t, |s, _c| w.k.erase_hold(&s, &by, whom)).expect("hold");
        if case == "STOPPED, THEN CALLED OFF" {
            unit!(w.k, t, |s, _c| w.k.erase_call_off(&s, &by, who)).expect("call off");
        }
        w.run(&format!(
            "UPDATE individuals SET actor_id = NULL WHERE id = '{record}'"
        ))
        .await;
        if case == "STOPPED, THEN ASKED" {
            w.ask(who).await;
        }
        w.ask(record).await;
        let got = w.start(record).await;
        assert!(
            matches!(&got, Err(KernelError::Refused(r)) if r.code == "erase.asked_twice"),
            "ERASED BEHIND A STOP, {case}: {got:?}"
        );
        unit!(w.k, t, |s, _c| w.k.erase_let_go(&s, &by, who)).expect("let go");
        assert!(w.start(record).await.expect(case).is_some(), "{case}");
    }
}

/// A stop put on a record nobody signed in with stays a stop once it is linked, whoever asks and under which id.
#[tokio::test]
async fn a_stop_on_a_record_holds_the_erase_of_its_person() {
    let Some(w) = world().await else { return };
    let t = w.a.id;
    let who = Uuid::new_v4();
    let record = w.person(t, who, "tutor").await;
    w.run(&format!(
        "UPDATE individuals SET actor_id = NULL WHERE id = '{record}'"
    ))
    .await;
    let by = RequestCtx::user(t, ActorId(Uuid::new_v4()));
    let whom = Whom {
        person: record,
        record: Some(record),
    };
    unit!(w.k, t, |s, _c| w.k.erase_hold(&s, &by, whom)).expect("hold");
    w.ask(who).await;
    w.run(&format!(
        "UPDATE individuals SET actor_id = '{who}' WHERE id = '{record}'"
    ))
    .await;
    let got = w.start(who).await;
    assert!(
        matches!(&got, Err(KernelError::Refused(r)) if r.code == "erase.asked_twice"),
        "ERASED WHILE A RECORD OF THEIRS IS HELD: {got:?}"
    );
    unit!(w.k, t, |s, _c| w.k.erase_let_go(&s, &by, record)).expect("let go");
    assert!(w.start(who).await.expect("start").is_some());
}

/// The accounts are in the shared database, the tenant's rows in its own.
#[tokio::test]
async fn an_agency_in_its_own_database_forgets_the_login_too() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let eu = format!("{}_eu", db.name);
    db.create_database(&eu).await;
    let (shared, far) = (db.admin().await, db.admin_on(&eu).await);
    let a = seed_tenant(&far, "public").await;
    let t = a.id;
    for c in [&shared, &far] {
        add_tenant(c, t.0, "own_database", None, Some("eu")).await;
    }
    let (who, account, unit) = (Uuid::new_v4(), Uuid::new_v4(), a.org.sites[0][0]);
    far.batch_execute(&format!(
        "INSERT INTO account_links (tenant_id, id, account_id, actor_id) \
         VALUES ('{0}', gen_random_uuid(), '{account}', '{who}'); \
         INSERT INTO signups (tenant_id, id, org_unit_id, issuer, subject, email, name, account_type, terms_version, \
         terms_accepted_at, status) VALUES ('{0}', gen_random_uuid(), '{unit}', '{ISSUER}', 'far', \
         'ann@example.test', 'Ann', 'parent', '1', now(), 'requested'); \
         INSERT INTO signup_codes (tenant_id, id, account, channel, address, code_hash, expires_at, sent_at) \
         VALUES ('{0}', gen_random_uuid(), '{1}', 'email', 'ann@example.test', 'x', now(), now()); \
         INSERT INTO erasures (tenant_id, id, person_id, asked_by, asked_at, due_at) \
         VALUES ('{0}', gen_random_uuid(), '{who}', '{who}', to_timestamp({NOW}), to_timestamp({NOW}))",
        t.0,
        digest(&[ISSUER, "far"])
    ))
    .await
    .expect("rows");
    let k = db.kernel(
        Arc::new(StaticDirectory::default()),
        DUE,
        2,
        &[("eu", eu.as_str())],
    );
    let ctx = RequestCtx::system(t, Cause::Timer);
    let left = async |table: &str| -> i64 {
        let sql = format!("SELECT count(*) FROM {table}");
        far.query_one(&sql, &[]).await.expect("count").get(0)
    };
    // The account is nowhere: the link stays, or nothing would lead to the rest.
    let lost = k.erase_start(&ctx, who).await;
    assert!(lost.is_err(), "A LOGIN NOBODY FOUND WAS FORGOTTEN");
    assert_eq!(left("account_links").await, 1);
    shared
        .batch_execute(&format!(
            "INSERT INTO accounts (id, issuer, subject) VALUES ('{account}', '{ISSUER}', 'far')"
        ))
        .await
        .expect("account");
    assert!(k.erase_start(&ctx, who).await.expect("start").is_some());
    for table in ["account_links", "signups", "signup_codes"] {
        assert_eq!(left(table).await, 0, "LEFT IN ITS OWN DATABASE: {table}");
    }
    drop((k, shared, far));
    db.drop_all(&[&eu]).await;
}

/// Waits a moment for `f`: whether it is still waiting.
macro_rules! waits {
    ($f:expr) => {
        tokio::time::timeout(std::time::Duration::from_millis(700), &mut $f)
            .await
            .is_err()
    };
}

/// A write that is still open when the erase comes is waited for, and seen.
#[tokio::test]
async fn an_erase_waits_for_the_writes_about_the_person() {
    let Some(w) = world().await else { return };
    let (t, site) = (w.a.id, w.a.org.sites[0][0]);
    let who = Uuid::new_v4();
    let record = w.due(who).await;
    let ctx = w.at_due();
    let s = w.k.open(&ctx, true).await.expect("open");
    let linked = w.k.link_account(&s, t, ISSUER, "racer", who, None, true);
    linked.await.expect("a link before the start");
    let mut erase = Box::pin(w.start(who));
    assert!(waits!(erase), "THE ERASE PASSED AN OPEN WRITE");
    w.k.finish(s, Ok::<_, KernelError>(()))
        .await
        .expect("commit");
    assert!(erase.await.expect("start").is_some());
    let links = w.of("account_links", "actor_id", who).await;
    assert_eq!(links, 0, "WHAT AN OPEN WRITE LEFT WAS NOT SEEN");

    // The other way round, and by the id of the record: the write waits, then is refused.
    let (who, erased) = (Uuid::new_v4(), record);
    let record = w.due(who).await;
    let mut other = w.db.admin().await;
    let tx = other.transaction().await.expect("tx");
    let lock = format!(
        "SELECT pg_advisory_xact_lock(hashtextextended('{}/kernel/erase/{who}', 0))",
        t.0
    );
    tx.batch_execute(&lock).await.expect("lock");
    let s = w.k.open(&ctx, true).await.expect("open");
    let mut write = Box::pin(w.k.none_erased(&s, t, vec![record]));
    assert!(waits!(write), "A WRITE PASSED AN ERASE THAT WAS STARTING");
    tx.batch_execute(&format!(
        "UPDATE erasures SET started_at = due_at WHERE person_id = '{who}'"
    ))
    .await
    .expect("started");
    tx.commit().await.expect("commit");
    let got = write.await;
    assert!(got.is_err(), "A WRITE DID NOT SEE THE ERASE IT WAITED FOR");
    drop(s);

    // Rows a writer names by the record, through a session, or on a row that closed: all are of the erased person.
    let s = w.k.open(&ctx, true).await.expect("open");
    let id = |f: &str, v: Uuid| (f.to_string(), Value::Uuid(v));
    let table = |n: &str| w.k.catalog.table(n).expect("table");
    let gone = w.k.none_erased(&s, t, vec![erased]).await;
    assert!(gone.is_err(), "THE RECORD OF AN ERASED PERSON IS NOBODY'S");
    let taught = w.session(who, None, DUE - DAY).await;
    let board = Record::from([id("id", Uuid::new_v4()), id("occurrence_id", taught)]);
    let got =
        w.k.check_not_erased(&s, t, table("occurrence_boards"), None, &board);
    w.run(&format!(
        "UPDATE occurrences SET beneficiary_id = '{who}', provider_id = '{site}' WHERE id = '{taught}'"
    ))
    .await;
    assert!(got.await.is_err(), "WRITTEN BACK THROUGH A SESSION");
    let free = Record::from([id("id", Uuid::new_v4()), id("party_id", who)]);
    let mut open = free.clone();
    open.insert("status".into(), Value::Text("active".into()));
    let got =
        w.k.check_not_erased(&s, t, table("availabilities"), Some(&free), &open);
    assert!(
        got.await.is_err(),
        "WHAT CLOSED WITH THE PERSON OPENED AGAIN"
    );
    // A way that takes nothing still names them: the author of a report.
    let report = Record::from([id("id", Uuid::new_v4()), id("author_id", who)]);
    let got = w.k.check_not_erased(&s, t, table("reports"), None, &report);
    assert!(got.await.is_err(), "A NEW ROW NAMES AN ERASED AUTHOR");
}

/// Two administrators who leave together wait for one another, so one of them stays.
#[tokio::test]
async fn an_erase_takes_its_turn_among_the_ends_of_administrators() {
    let Some(w) = world().await else { return };
    let who = Uuid::new_v4();
    w.due(who).await;
    let mut other = w.db.admin().await;
    let tx = other.transaction().await.expect("tx");
    let lock = crate::identity::ends::ADMIN_END_LOCK;
    tx.query(lock, &[&w.a.id.0]).await.expect("lock");
    let mut erase = Box::pin(w.start(who));
    assert!(waits!(erase), "AN ERASE PASSED THE END OF AN ADMINISTRATOR");
    tx.commit().await.expect("commit");
    assert!(erase.await.expect("start").is_some());
}

#[tokio::test]
async fn a_guardian_about_to_leave_is_none_and_a_child_without_a_role_is_one() {
    let Some(w) = world().await else { return };
    let t = w.a.id;
    // The child has a record and never signed in.
    let (who, other, child) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    w.due(who).await;
    let parent = w.seat(t, who, "parent", &[], &[child]).await;
    w.person(t, child, "learner").await;
    w.refused(who, "A CHILD WITH NO ROLE", "erase.only_guardian", 2)
        .await;
    // The other guardian's role has an end.
    let seat = w.seat(t, other, "parent", &[], &[child]).await;
    w.run(&format!(
        "UPDATE memberships SET ends_at = to_timestamp({}) WHERE id = '{seat}'",
        DUE + 60
    ))
    .await;
    w.refused(who, "A GUARDIAN ABOUT TO LEAVE", "erase.only_guardian", 2)
        .await;
    // Whoever was a guardian once keeps nobody waiting.
    w.run(&format!(
        "UPDATE memberships SET ends_at = to_timestamp({NOW}) WHERE id = '{parent}'"
    ))
    .await;
    let r = w.start(who).await;
    assert!(r.is_ok(), "A GUARDIAN OF THE PAST WAS HELD BACK: {r:?}");
}

#[tokio::test]
async fn an_erase_waits_for_a_message_to_a_sign_up_and_never_takes_a_part() {
    let Some(mut w) = world().await else { return };
    let who = Uuid::new_v4();
    w.due(who).await;
    w.writes_to_a_sign_up(who).await;
    let r = w.start(who).await;
    assert!(
        matches!(r, Err(KernelError::Contended(_))),
        "A MESSAGE ON ITS WAY LOST ITS SIGN-UP: {r:?}"
    );
    w.run("UPDATE deliveries SET state = 'dead', lease_owner = NULL, lease_until = NULL")
        .await;
    // As many rows as one statement reads may not be all of them.
    let mut k =
        w.db.kernel(Arc::new(StaticDirectory::default()), DUE, 2, &[]);
    k.limits.list.max = 1;
    let whole = std::mem::replace(&mut w.k, Arc::new(k));
    let r = w.start(who).await;
    assert!(
        matches!(r, Err(KernelError::Config(_))),
        "PART OF A PERSON WAS TAKEN FOR ALL: {r:?}"
    );
    w.k = whole;
    assert!(w.start(who).await.expect("start").is_some());
}
