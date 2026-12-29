//! ADR 048 points 6 and 7: the request to erase a person, its wait, and the stop.
use std::sync::Arc;

use kernel_api::{ActorId, Cause, RequestCtx, TenantId};
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::erase::request::{Erasure, Whom};
use crate::session::Session;
use crate::{Kernel, KernelError, StaticDirectory};

const DAY: i64 = 86_400;
const DEFAULT_WAIT: i64 = 14;

/// Runs one change in a transaction of its own, as a person.
macro_rules! by {
    ($k:expr, $t:expr, $who:expr, |$s:ident, $c:ident| $do:expr) => {{
        let $c = RequestCtx::user($t, ActorId($who));
        let sys = RequestCtx::system($t, Cause::Timer);
        let $s: Session = $k.open(&sys, true).await.expect("open");
        let r: Result<_, KernelError> = $do.await;
        $k.finish($s, r).await
    }};
}

fn whom(person: Uuid) -> Whom {
    Whom {
        person,
        record: Some(person),
    }
}

fn code<T: std::fmt::Debug>(r: Result<T, KernelError>) -> String {
    match r.expect_err("a refusal") {
        KernelError::Refused(r) => r.code.to_string(),
        e => e.to_string(),
    }
}

async fn setup() -> Option<(TestDb, Arc<Kernel>, TenantId, TenantId)> {
    let db = TestDb::new().await?;
    let admin = db.admin().await;
    let (a, b) = (TenantId(Uuid::new_v4()), TenantId(Uuid::new_v4()));
    for t in [a, b] {
        add_tenant(&admin, t.0, "shared", None, None).await;
    }
    let k = db.kernel(Arc::new(StaticDirectory::default()), NOW, 4, &[]);
    Some((db, Arc::new(k), a, b))
}

async fn open(k: &Kernel, t: TenantId, person: Uuid) -> Option<Erasure> {
    by!(k, t, person, |s, _c| k.erase_open(&s, t, person)).expect("open")
}

#[tokio::test]
async fn a_request_waits_and_asking_again_changes_nothing() {
    let Some((db, k, a, b)) = setup().await else {
        return;
    };
    let (person, staff) = (Uuid::new_v4(), Uuid::new_v4());
    let first = by!(k, a, person, |s, c| k.erase_ask(&s, &c, whom(person))).expect("ask");
    let due = first.due_at.expect("due").timestamp();
    assert_eq!(
        due,
        NOW + DEFAULT_WAIT * DAY,
        "ERASE: NOT THE WAIT OF THE SETTING"
    );
    let again = by!(k, a, staff, |s, c| k.erase_ask(&s, &c, whom(person))).expect("again");
    assert_eq!(again, first, "ERASE: ASKING AGAIN CHANGED THE REQUEST");
    // The same person elsewhere is another request.
    assert_eq!(open(&k, b, person).await, None);

    let off = by!(k, a, staff, |s, c| k.erase_call_off(&s, &c, person)).expect("off");
    assert_eq!((off.id, off.ended_at.is_some()), (first.id, true));
    assert_eq!(
        open(&k, a, person).await,
        None,
        "ERASE: CALLED OFF AND STILL OPEN"
    );
    let off = by!(k, a, staff, |s, c| k.erase_call_off(&s, &c, person));
    assert_eq!(code(off), "erase.not_asked");
    let new = by!(k, a, person, |s, c| k.erase_ask(&s, &c, whom(person))).expect("anew");
    assert_ne!(new.id, first.id);
    drop(k);
    db.drop_all(&[]).await;
}

#[tokio::test]
async fn a_stop_is_of_the_person_and_outlives_the_request() {
    let Some((db, k, a, _)) = setup().await else {
        return;
    };
    let (person, staff, other) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let stop = by!(k, a, staff, |s, c| k.erase_hold(&s, &c, whom(person))).expect("stop");
    assert_eq!((stop.asked, stop.held.map(|h| h.0)), (None, Some(staff)));
    let twice = by!(k, a, other, |s, c| k.erase_hold(&s, &c, whom(person))).expect("twice");
    assert_eq!(twice, stop, "ERASE: A SECOND STOP CHANGED THE FIRST");
    let off = by!(k, a, person, |s, c| k.erase_call_off(&s, &c, person));
    assert_eq!(code(off), "erase.not_asked", "a stop is no request");

    let asked = by!(k, a, person, |s, c| k.erase_ask(&s, &c, whom(person))).expect("ask");
    assert_eq!(asked.held, stop.held, "ERASE: ASKING LIFTED THE STOP");
    assert!(asked.asked.is_some() && asked.due_at.is_some());
    by!(k, a, person, |s, c| k.erase_call_off(&s, &c, person)).expect("off");
    let left = open(&k, a, person)
        .await
        .expect("ERASE: THE STOP WENT WITH THE REQUEST");
    assert_eq!((left.asked, left.held), (None, stop.held));

    let free = by!(k, a, staff, |s, c| k.erase_let_go(&s, &c, person)).expect("let go");
    assert!(
        free.ended_at.is_some(),
        "ERASE: A STOP LET GO IS STILL OPEN"
    );
    let free = by!(k, a, staff, |s, c| k.erase_let_go(&s, &c, person));
    assert_eq!(code(free), "erase.not_held");

    // Let go with a request behind it: the request goes on, with its date.
    let asked = by!(k, a, person, |s, c| k.erase_ask(&s, &c, whom(person))).expect("ask");
    by!(k, a, staff, |s, c| k.erase_hold(&s, &c, whom(person))).expect("stop");
    by!(k, a, staff, |s, c| k.erase_let_go(&s, &c, person)).expect("let go");
    assert_eq!(
        open(&k, a, person).await,
        Some(asked),
        "ERASE: LETTING GO ENDED THE REQUEST"
    );
    drop(k);
    db.drop_all(&[]).await;
}

#[tokio::test]
async fn once_started_nobody_calls_it_off_or_stops_it() {
    let Some((db, k, a, _)) = setup().await else {
        return;
    };
    let person = Uuid::new_v4();
    by!(k, a, person, |s, c| k.erase_ask(&s, &c, whom(person))).expect("ask");
    let start = "UPDATE erasures SET started_at = due_at WHERE person_id = $1";
    let admin = db.admin().await;
    admin.execute(start, &[&person]).await.expect("start");
    let off = by!(k, a, person, |s, c| k.erase_call_off(&s, &c, person));
    assert!(off.is_err(), "ERASE CALLED OFF AFTER ITS START");
    assert_eq!(code(off), "erase.started");
    let stop = by!(k, a, person, |s, c| k.erase_hold(&s, &c, whom(person)));
    assert_eq!(code(stop), "erase.started", "ERASE STOPPED AFTER ITS START");
    drop((k, admin));
    db.drop_all(&[]).await;
}

/// Two who ask at once: one row, one answer.
#[tokio::test]
async fn two_who_ask_at_once_get_one_request() {
    let Some((db, k, a, _)) = setup().await else {
        return;
    };
    let person = Uuid::new_v4();
    let ask = || {
        let k = k.clone();
        async move {
            by!(k, a, Uuid::new_v4(), |s, c| k.erase_ask(
                &s,
                &c,
                whom(person)
            ))
        }
    };
    let (x, y) = tokio::join!(ask(), ask());
    assert_eq!(
        x.expect("one"),
        y.expect("other"),
        "ERASE: TWO REQUESTS FOR ONE PERSON"
    );
    drop(k);
    db.drop_all(&[]).await;
}

/// The database holds what no code may loosen.
#[tokio::test]
async fn the_database_refuses_a_request_that_makes_no_sense() {
    let Some((db, k, a, _)) = setup().await else {
        return;
    };
    let admin = db.admin().await;
    for (what, cols, vals) in [
        ("neither asked nor stopped", "id", "gen_random_uuid()"),
        (
            "asked by nobody",
            "id, asked_at, due_at",
            "gen_random_uuid(), now(), now()",
        ),
        (
            "started before it was due",
            "id, asked_by, asked_at, due_at, started_at",
            "gen_random_uuid(), gen_random_uuid(), now(), now() + interval '1 day', now()",
        ),
        (
            "started while stopped",
            "id, asked_by, asked_at, due_at, started_at, held_by, held_at",
            "gen_random_uuid(), gen_random_uuid(), now(), now(), now(), gen_random_uuid(), now()",
        ),
    ] {
        let sql = format!(
            "INSERT INTO erasures (tenant_id, person_id, {cols}) VALUES ('{}', gen_random_uuid(), {vals})",
            a.0
        );
        let e = admin.batch_execute(&sql).await;
        let e = e.expect_err(&format!("ERASE ROW ACCEPTED: {what}"));
        assert!(e.to_string().contains("db error"), "{what}: {e}");
        let e = e
            .as_db_error()
            .expect("db")
            .constraint()
            .unwrap_or_default()
            .to_string();
        assert!(e.starts_with("erasures_"), "{what}: {e}");
    }
    drop((k, admin));
    db.drop_all(&[]).await;
}
