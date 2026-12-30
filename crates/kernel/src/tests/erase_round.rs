//! ADR 048 points 7 and 8: what the worker does of an erase, from the day it is due to the day nothing is left.
use std::sync::Arc;

use chrono::Utc;
use kernel_api::{Cause, RequestCtx};
use uuid::Uuid;

use super::erase_close::{DAY, DUE, World, world};
use super::fixtures::NOW;
use crate::lease::Stop;
use crate::{Kernel, KernelError, StaticDirectory};

/// The look that ends an erase comes this long after its start.
const LAST: i64 = 3600;

impl World {
    /// A kernel `later` seconds after the day the wait is over.
    fn at(&self, later: i64) -> Kernel {
        let none = Arc::new(StaticDirectory::default());
        self.db.kernel(none, DUE + later, 4, &[])
    }

    /// One round `later`: how many requests it ended.
    async fn round(&self, later: i64) -> usize {
        let r = self
            .at(later)
            .erase_round(self.a.id, &Stop::default())
            .await;
        r.expect("a round")
    }

    /// The round that empties, and the one that ends what started `LAST` before.
    async fn rounds(&self) -> usize {
        assert_eq!(self.round(0).await, 0, "OVER BEFORE THE LAST LOOK");
        self.round(LAST).await
    }

    /// Of the request of `who`: `what`, as a yes or no.
    async fn is(&self, who: Uuid, what: &str) -> bool {
        let sql = format!("SELECT count(*) FROM erasures WHERE person_id = '{who}' AND {what}");
        self.count(&sql).await == 1
    }

    async fn emptied(&self, who: Uuid) -> i64 {
        let sql = format!("SELECT emptied::bigint FROM erasures WHERE person_id = '{who}'");
        self.count(&sql).await
    }

    async fn named(&self, record: Uuid) -> bool {
        let sql = format!(
            "SELECT count(*) FROM individuals WHERE id = '{record}' AND first_name = 'Ann'"
        );
        self.count(&sql).await == 1
    }

    async fn known_to(&self, table: &str, record: Uuid) {
        self.run(&format!(
            "INSERT INTO {table} (tenant_id, id, person_id, next_at) VALUES ('{}', '{}', '{record}', now())",
            self.a.id.0,
            Uuid::new_v4()
        ))
        .await;
    }
}

#[tokio::test]
async fn a_worker_starts_what_is_due_and_ends_it_when_nothing_is_left() {
    let Some(w) = world().await else { return };
    let (gone, held, never) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let (record, kept) = (w.due(gone).await, w.due(held).await);
    let other = w.person(w.a.id, never, "tutor").await;
    w.run(&format!(
        "UPDATE erasures SET held_at = asked_at, held_by = asked_by WHERE person_id = '{held}'"
    ))
    .await;

    // The day before, nobody is touched.
    assert_eq!(w.round(-2 * DAY).await, 0);
    assert!(w.named(record).await, "ERASED BEFORE ITS DATE");

    assert_eq!(w.rounds().await, 1, "A DUE ERASE DID NOT END");
    assert!(!w.named(record).await, "ENDED AND NOT EMPTIED");
    assert!(
        w.is(
            gone,
            "ended_at = started_at + interval '1 hour' AND ended_by IS NULL"
        )
        .await
    );
    assert!(w.is(gone, "emptied > 0").await, "NOBODY COUNTED THE ROWS");
    assert!(w.named(kept).await, "A HELD ERASE WENT ON");
    assert!(
        w.named(other).await,
        "SOMEONE NOBODY ASKED ABOUT WAS EMPTIED"
    );
    let told = "SELECT count(*) FROM trail WHERE entity = 'erasures' AND action = 'erase'";
    assert_eq!(w.count(told).await, 1, "THE END OF AN ERASE LEFT NO TRACE");

    // Over is over.
    assert_eq!(w.round(DAY).await, 0);
    assert_eq!(w.count(told).await, 1);
}

/// A crash, a stop: whatever was reached, the next worker finds the rest.
#[tokio::test]
async fn a_started_erase_is_gone_on_with() {
    let Some(w) = world().await else { return };
    let who = Uuid::new_v4();
    let record = w.due(who).await;
    assert!(w.start(who).await.expect("start").is_some());
    assert!(w.named(record).await);

    let stop = Stop::default();
    stop.request();
    let ctx = RequestCtx::system(w.a.id, Cause::Timer);
    let id = w.open(who).await.id;
    let r =
        w.k.erase_visit(&ctx, id, who, Some(Utc::now()), &stop)
            .await;
    assert!(!r.expect("a visit").0, "A STOPPED WORKER WENT ON");
    assert!(w.named(record).await, "A STOPPED WORKER WENT ON");
    let next = Uuid::new_v4();
    w.due(next).await;
    assert_eq!(w.k.erase_round(w.a.id, &stop).await.expect("a round"), 0);
    let begun = w.is(next, "started_at IS NOT NULL").await;
    assert!(!begun, "A STOPPED WORKER STARTED ANOTHER");
    w.run(&format!("DELETE FROM erasures WHERE person_id = '{next}'"))
        .await;

    // Another worker has it.
    let mut other = w.db.admin().await;
    let tx = other.transaction().await.expect("tx");
    let sql = format!("SELECT id FROM erasures WHERE person_id = '{who}' FOR UPDATE");
    tx.query(&sql, &[]).await.expect("lock");
    let round = tokio::time::timeout(std::time::Duration::from_secs(60), w.round(0));
    let ended = round.await.expect("TWO WORKERS AT ONE PERSON");
    assert_eq!(ended, 0);
    assert!(w.named(record).await, "TWO WORKERS EMPTIED ONE PERSON");
    tx.commit().await.expect("commit");

    assert_eq!(w.rounds().await, 1, "A STARTED ERASE WAS LEFT WHERE IT WAS");
    assert!(!w.named(record).await);
}

/// The CRM and the training platform still have the person: the request says so by staying open, and is not asked at
/// every round.
#[tokio::test]
async fn an_erase_ends_when_the_other_systems_let_go() {
    let Some(w) = world().await else { return };
    for table in ["crm_people", "training_people"] {
        let who = Uuid::new_v4();
        let record = w.due(who).await;
        w.known_to(table, record).await;
        let theirs = w.person(w.a.id, Uuid::new_v4(), "tutor").await;
        w.known_to(table, theirs).await;
        assert_eq!(w.rounds().await, 0, "OVER WHILE {table} STILL HAS THEM");
        assert!(!w.named(record).await, "THE REST WAITED FOR {table}");
        w.run(&format!("DELETE FROM {table} WHERE person_id = '{record}'"))
            .await;
        assert_eq!(w.round(LAST + 60).await, 0, "ASKED AGAIN AT ONCE");
        assert_eq!(w.round(LAST + 3600).await, 1, "NEVER ASKED AGAIN");
    }
}

/// One who cannot go yet keeps nobody else back, and is asked again later.
#[tokio::test]
async fn a_refused_erase_waits_and_lets_the_others_go() {
    let Some(w) = world().await else { return };
    let (busy, free) = (Uuid::new_v4(), Uuid::new_v4());
    let stays = w.due(busy).await;
    let goes = w.due(free).await;
    let next = w.session(busy, None, DUE + DAY).await;
    // The refused one comes first.
    w.run(&format!(
        "UPDATE erasures SET due_at = to_timestamp({}) WHERE person_id = '{busy}'",
        NOW + DAY
    ))
    .await;
    assert_eq!(w.round(0).await, 0);
    assert!(!w.named(goes).await, "ONE REFUSAL KEPT THE OTHERS BACK");
    assert!(w.named(stays).await);
    let why = "refused = 'individual.erase_open_session' AND started_at IS NULL";
    assert!(w.is(busy, why).await);
    w.run(&format!("DELETE FROM occurrences WHERE id = '{next}'"))
        .await;
    assert_eq!(w.round(60).await, 0);
    assert!(
        w.named(stays).await,
        "A REFUSED ERASE IS ASKED AT EVERY ROUND"
    );
    assert_eq!(w.round(3600).await, 1);
    assert!(
        !w.named(stays).await,
        "A REFUSED ERASE IS NEVER ASKED AGAIN"
    );
    assert_eq!(w.round(3600 + LAST).await, 1);
    assert!(w.is(busy, "refused IS NULL AND ended_at IS NOT NULL").await);
}

/// A message on its way to their sign-up when the erase would start: no reason to tell, and soon again.
#[tokio::test]
async fn an_erase_starts_once_a_message_to_their_sign_up_has_left() {
    let Some(w) = world().await else { return };
    let who = Uuid::new_v4();
    let record = w.due(who).await;
    w.writes_to_a_sign_up(who).await;
    let r = w.at(0).erase_round(w.a.id, &Stop::default()).await;
    assert!(
        matches!(r, Ok(0)),
        "A MESSAGE ON ITS WAY IS TOLD AS AN ERROR: {r:?}"
    );
    let soon = format!(
        "next_at = to_timestamp({}) AND refused IS NULL AND started_at IS NULL",
        DUE + 60
    );
    assert!(w.is(who, &soon).await, "NOT TRIED AGAIN SOON");
    w.run("UPDATE deliveries SET state = 'dead', lease_owner = NULL, lease_until = NULL")
        .await;
    assert_eq!(w.round(60).await, 0);
    assert!(!w.named(record).await, "NEVER STARTED");
    assert_eq!(w.round(60 + LAST).await, 1);
}

/// A message on its way when the work has started: soon again, and nothing is passed over.
#[tokio::test]
async fn an_erase_goes_on_once_a_message_has_left() {
    let Some(w) = world().await else { return };
    let who = Uuid::new_v4();
    let record = w.due(who).await;
    assert!(w.start(who).await.expect("start").is_some());
    w.run(&format!(
        "INSERT INTO deliveries (tenant_id, id, flow, step, recipient_id, channel, record_id, occurrence_key, template, \
         params, targets, state, next_at, lease_owner, lease_until) VALUES ('{}', '{}', 'f', 's', '{who}', 'email', \
         '{record}', 'k', 'x', '{{}}', '[]', 'sending', now(), '{who}', now())",
        w.a.id.0,
        Uuid::new_v4()
    ))
    .await;
    // Long enough ago for the last look.
    w.run("UPDATE erasures SET started_at = started_at - interval '1 hour'")
        .await;
    assert_eq!(w.round(0).await, 0, "OVER WITH A MESSAGE ON ITS WAY");
    w.run("UPDATE deliveries SET state = 'dead', lease_owner = NULL, lease_until = NULL")
        .await;
    assert_eq!(w.round(30).await, 0, "ASKED AGAIN AT ONCE");
    assert_eq!(
        w.round(60).await,
        1,
        "A MESSAGE THAT LEFT STILL HOLDS THE ERASE"
    );
}

/// It is over when a whole pass finds nothing, not when the first one is through.
#[tokio::test]
async fn what_comes_back_during_a_pass_is_found_by_the_next() {
    let Some(w) = world().await else { return };
    let who = Uuid::new_v4();
    let record = w.due(who).await;
    // The person's settings go after their records; with them the name comes back, once.
    w.run(&format!(
        "INSERT INTO user_prefs (tenant_id, id, owner_id, prefs) VALUES ('{}', '{}', '{who}', '{{}}'); \
         CREATE FUNCTION name_again() RETURNS trigger LANGUAGE plpgsql AS $f$ BEGIN \
         UPDATE individuals SET first_name = 'Ann' WHERE id = '{record}'; RETURN OLD; END $f$; \
         CREATE TRIGGER name_again AFTER DELETE ON user_prefs FOR EACH ROW EXECUTE FUNCTION name_again()",
        w.a.id.0,
        Uuid::new_v4()
    ))
    .await;
    assert!(w.start(who).await.expect("start").is_some());
    // Long enough ago for the last look.
    w.run("UPDATE erasures SET started_at = started_at - interval '1 hour'")
        .await;
    assert_eq!(w.round(0).await, 0, "OVER WITHOUT A LAST LOOK");
    // The record, the settings, and the name again.
    assert!(w.emptied(who).await > 2, "ONLY THE LAST ROWS ARE COUNTED");
    assert_eq!(w.round(1).await, 1);
    assert!(!w.named(record).await, "OVER WITH A NAME LEFT");
}

/// A write let in just before the start, by a writer that does not ask, is found before the erase is over.
#[tokio::test]
async fn what_was_let_in_before_the_start_is_found_by_the_last_look() {
    let Some(w) = world().await else { return };
    let who = Uuid::new_v4();
    w.due(who).await;
    assert_eq!(w.round(0).await, 0, "OVER THE MOMENT IT BEGAN");
    w.run(&format!(
        "INSERT INTO user_prefs (tenant_id, id, owner_id, prefs) VALUES ('{}', '{}', '{who}', '{{}}')",
        w.a.id.0,
        Uuid::new_v4()
    ))
    .await;
    assert_eq!(
        w.round(LAST - 1).await,
        0,
        "ENDED BEFORE A SLOW WRITE COULD LAND"
    );
    assert_eq!(w.round(LAST).await, 1);
    let left = format!("SELECT count(*) FROM user_prefs WHERE owner_id = '{who}'");
    assert_eq!(w.count(&left).await, 0, "OVER WITH A LATE WRITE LEFT");
}

/// A table that refuses the emptying is our error: it is told, and it keeps nobody else back.
#[tokio::test]
async fn a_started_erase_that_fails_is_told_and_lets_the_others_go() {
    let Some(w) = world().await else { return };
    let (stuck, free) = (Uuid::new_v4(), Uuid::new_v4());
    let stays = w.due(stuck).await;
    let goes = w.due(free).await;
    w.run(&format!(
        "UPDATE erasures SET due_at = to_timestamp({}) WHERE person_id = '{stuck}'; \
         ALTER TABLE individuals ADD CONSTRAINT keeps CHECK (id <> '{stays}' OR first_name <> '') NOT VALID",
        NOW + DAY
    ))
    .await;
    let r = w.at(0).erase_round(w.a.id, &Stop::default()).await;
    assert!(
        matches!(&r, Err(KernelError::Db(m)) if m.contains("record.constraint")),
        "A STARTED ERASE FAILED AND NOBODY KNOWS: {r:?}"
    );
    assert!(!w.named(goes).await, "ONE ERROR KEPT THE OTHERS BACK");
    assert!(
        w.is(stuck, "started_at IS NOT NULL AND ended_at IS NULL")
            .await
    );
    let later = format!("next_at = to_timestamp({})", DUE + 3600);
    assert!(
        w.is(stuck, &later).await,
        "AN ERROR IS TRIED AT EVERY ROUND"
    );
}

#[tokio::test]
async fn the_longest_waiting_is_first_and_a_stop_leaves_the_other_agencies() {
    let Some(w) = world().await else { return };
    let mut want = vec![];
    for day in 1..5 {
        let who = Uuid::new_v4();
        w.due(who).await;
        w.run(&format!(
            "UPDATE erasures SET due_at = to_timestamp({}) WHERE person_id = '{who}'",
            DUE - day * DAY
        ))
        .await;
        want.insert(0, who);
    }
    let ctx = RequestCtx::system(w.a.id, Cause::Timer);
    let s = w.k.open(&ctx, false).await.expect("open");
    let due = w.k.erases_due(&s, w.a.id).await.expect("due");
    let got: Vec<Uuid> = due.iter().map(|d| d.1).collect();
    assert_eq!(got, want, "THE LONGEST WAITING IS NOT FIRST");
    drop(s);

    let stop = Stop::default();
    stop.request();
    let asked = w.k.erase_all(&stop).await;
    assert!(asked.is_empty(), "A STOPPED WORKER WENT TO ANOTHER AGENCY");
}
