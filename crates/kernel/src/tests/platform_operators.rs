//! A platform admin invites and removes operators, and a second one confirms (ADR 029 item 1). The database holds the
//! same rules against the app role. Refusals follow the positive case on the same data (GQ1).
use std::sync::Arc;

use kernel_api::PortResult;
use serde_json::json;
use uuid::Uuid;

use crate::platform::Operator;
use crate::platform::audit::{AuditPage, AuditScope};
use crate::platform::values::PlatformValuesChange;
use crate::testkit::TestDb;
use crate::{FixedClock, Kernel};

const ISS: &str = "https://id.example.test";
const NEW: &str = "new@example.test";

fn code<T: std::fmt::Debug>(r: PortResult<T>) -> String {
    r.map(|v| format!("allowed: {v:?}"))
        .unwrap_or_else(|e| e.reason().code)
}

async fn operator(db: &TestDb, k: &Kernel, name: &str, role: &str) -> Operator {
    db.exec(&format!(
        "INSERT INTO platform_operators (id, issuer, subject, email, role)
         VALUES (gen_random_uuid(), '{ISS}', '{name}', '{name}@example.test', '{role}')"
    ))
    .await;
    k.operator_sign_in(ISS, name).await.expect("operator")
}

struct W {
    db: TestDb,
    k: Kernel,
    ann: Operator,
    ben: Operator,
    sue: Operator,
}

/// Two platform admins, and a support operator.
async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let k = db.kernel(Arc::new(FixedClock(0)));
    Some(W {
        ann: operator(&db, &k, "ann", "platform_admin").await,
        ben: operator(&db, &k, "ben", "platform_admin").await,
        sue: operator(&db, &k, "sue", "support").await,
        db,
        k,
    })
}

impl W {
    /// An invitation both admins stand behind.
    async fn invited(&self, email: &str, role: &str) -> Uuid {
        let q = self
            .k
            .invite_operator(&self.ann, email, role, "joins us")
            .await
            .expect("asked");
        let q = self
            .k
            .countersign_operator(&self.ben, q.id, "known to me")
            .await
            .expect("confirmed");
        assert_eq!(q.state, "live");
        q.id
    }

    async fn join(&self, id: Uuid, sub: &str, email: Option<&str>) -> PortResult<Operator> {
        self.k.join_operators(id, ISS, sub, email).await
    }
}

#[tokio::test]
async fn an_operator_joins_by_an_invitation_two_admins_stand_behind() {
    let Some(w) = world().await else { return };
    let q =
        w.k.invite_operator(&w.ann, " New@Example.test ", "support", "joins us")
            .await
            .expect("asked");
    assert_eq!((q.state.as_str(), q.email.as_str()), ("waiting", NEW));
    assert_eq!(
        code(w.join(q.id, "new-1", Some(NEW)).await),
        "platform.no_invitation",
        "AN UNCONFIRMED INVITATION opens"
    );
    assert_eq!(
        code(w.k.countersign_operator(&w.ann, q.id, "me too").await),
        "platform.own_request",
        "AN ADMIN CONFIRMED their own request"
    );
    let live =
        w.k.countersign_operator(&w.ben, q.id, "known to me")
            .await
            .expect("confirmed");
    assert_eq!(
        (live.state.as_str(), live.approved_by),
        ("live", Some(w.ben.id()))
    );
    assert_eq!(
        code(w.k.countersign_operator(&w.ben, q.id, "again").await),
        "platform.grant_not_waiting"
    );
    for email in [None, Some("other@example.test")] {
        assert_eq!(
            code(w.join(q.id, "new-1", email).await),
            "platform.no_invitation",
            "SOMEONE NOT INVITED joined"
        );
    }
    assert_eq!(
        code(w.join(Uuid::new_v4(), "new-1", Some(NEW)).await),
        "platform.no_invitation"
    );
    let o = w
        .join(q.id, "new-1", Some("NEW@example.test"))
        .await
        .expect("joined");
    assert_eq!((o.email(), o.role()), (NEW, "support"));
    assert_eq!(
        w.k.operator_sign_in(ISS, "new-1").await.expect("signs in"),
        o
    );
    assert_eq!(
        code(w.join(q.id, "new-2", Some(NEW)).await),
        "platform.no_invitation",
        "AN INVITATION WAS USED TWICE"
    );
    assert_eq!(
        code(w.k.invite_operator(&w.ann, NEW, "read_only", "again").await),
        "platform.operator_exists"
    );
    let l = w.k.operator_requests(&w.sue).await.expect("the list");
    assert_eq!((l.len(), l[0].state.as_str()), (1, "used"));
    let log =
        w.k.platform_audit(&w.sue, AuditScope::Platform, AuditPage::default())
            .await
            .expect("the log");
    let seen: Vec<(&str, Uuid)> = log.iter().map(|e| (e.action.as_str(), e.actor)).collect();
    assert_eq!(
        seen,
        [
            ("operators.join", o.id()),
            ("operators.countersign", w.ben.id()),
            ("operators.request", w.ann.id())
        ],
        "THE LOG MISSES a change of the operators"
    );
    w.db.drop_db().await;
}

#[tokio::test]
async fn only_a_platform_admin_changes_the_operators() {
    let Some(w) = world().await else { return };
    let q =
        w.k.invite_operator(&w.ann, NEW, "read_only", "joins us")
            .await
            .expect("an admin asks");
    let looker = w.sue.clone().with_role("read_only");
    for o in [&w.sue, &looker] {
        for (what, got) in [
            (
                "asks",
                code(
                    w.k.invite_operator(o, "x@example.test", "platform_admin", "r")
                        .await,
                ),
            ),
            (
                "removes",
                code(w.k.remove_operator(o, w.ann.id(), "r").await),
            ),
            (
                "confirms",
                code(w.k.countersign_operator(o, q.id, "r").await),
            ),
            ("ends", code(w.k.end_operator_request(o, q.id, "r").await)),
        ] {
            assert_eq!(got, "platform.not_allowed", "NO ADMIN {what}: {}", o.role());
        }
    }
    assert_eq!(
        code(
            w.k.operator_requests(&w.sue.clone().with_role("owner"))
                .await
        ),
        "platform.not_allowed",
        "AN UNKNOWN ROLE lists the requests"
    );
    for (email, role, reason, want) in [
        ("", "support", "r", "field.missing"),
        ("x@example.test", "owner", "r", "field.not_an_option"),
        ("x@example.test", "support", " ", "field.missing"),
    ] {
        assert_eq!(
            code(w.k.invite_operator(&w.ann, email, role, reason).await),
            want
        );
    }
    w.db.drop_db().await;
}

#[tokio::test]
async fn an_invitation_dies_with_time_an_admin_or_a_word() {
    let Some(w) = world().await else { return };
    let cat = operator(&w.db, &w.k, "cat", "platform_admin").await;
    let late = w.invited("late@example.test", "support").await;
    w.db.exec(&format!(
        "UPDATE operator_requests SET lapses_at = now() - interval '1 minute' WHERE id = '{late}'"
    ))
    .await;
    assert_eq!(
        code(w.join(late, "late", Some("late@example.test")).await),
        "platform.no_invitation",
        "A LAPSED INVITATION opens"
    );
    let ended = w.invited("ended@example.test", "support").await;
    let q =
        w.k.end_operator_request(&cat, ended, "changed")
            .await
            .expect("ended");
    assert_eq!(q.state, "revoked");
    assert_eq!(
        code(w.join(ended, "ended", Some("ended@example.test")).await),
        "platform.no_invitation",
        "AN ENDED INVITATION opens"
    );
    // Both admins stand behind an invitation until it is used: the one who confirmed it too.
    let unbacked = w.invited("unbacked@example.test", "support").await;
    let ben = "UPDATE platform_operators SET removed_at";
    w.db.exec(&format!("{ben} = now() WHERE subject = 'ben'"))
        .await;
    assert_eq!(
        code(
            w.join(unbacked, "unbacked", Some("unbacked@example.test"))
                .await
        ),
        "platform.no_invitation",
        "A REMOVED CONFIRMER'S INVITATION opens"
    );
    w.db.exec(&format!("{ben} = NULL WHERE subject = 'ben'"))
        .await;
    // Two invitations for one address make one operator.
    let first = w.invited("twice@example.test", "support").await;
    let second = w.invited("twice@example.test", "read_only").await;
    w.join(first, "twice", Some("twice@example.test"))
        .await
        .expect("joined");
    assert_eq!(
        code(w.join(second, "twice-b", Some("twice@example.test")).await),
        "platform.operator_exists",
        "ONE ADDRESS joined twice"
    );
    let orphan = w.invited("orphan@example.test", "support").await;
    let waiting =
        w.k.invite_operator(&w.ann, "wait@example.test", "support", "r")
            .await
            .expect("asked");
    w.db.exec("UPDATE platform_operators SET removed_at = now() WHERE subject = 'ann'")
        .await;
    assert_eq!(
        code(w.join(orphan, "orphan", Some("orphan@example.test")).await),
        "platform.no_invitation",
        "A REMOVED ADMIN'S INVITATION opens"
    );
    assert_eq!(
        code(w.k.countersign_operator(&w.ben, waiting.id, "r").await),
        "platform.grant_not_waiting",
        "A REMOVED ADMIN'S REQUEST was confirmed"
    );
    w.db.drop_db().await;
}

#[tokio::test]
async fn an_operator_is_removed_and_two_admins_remain() {
    let Some(w) = world().await else { return };
    // Someone with less than an admin's rights: at once.
    let q =
        w.k.remove_operator(&w.ann, w.sue.id(), "left")
            .await
            .expect("removed");
    assert_eq!(q.state, "used");
    assert_eq!(
        code(w.k.operator_sign_in(ISS, "sue").await),
        "platform.not_operator"
    );
    for gone in [w.sue.id(), Uuid::new_v4()] {
        assert_eq!(
            code(w.k.remove_operator(&w.ann, gone, "r").await),
            "platform.unknown_operator"
        );
    }
    // Invited anew, the same account signs in again.
    let back = w.invited("sue@example.test", "read_only").await;
    let sue = w
        .join(back, "sue", Some("sue@example.test"))
        .await
        .expect("back");
    assert_eq!(sue.role(), "read_only");

    assert_eq!(
        code(w.k.remove_operator(&w.ann, w.ben.id(), "r").await),
        "platform.last_admins",
        "ONE ADMIN was left"
    );
    let cat = operator(&w.db, &w.k, "cat", "platform_admin").await;
    let asked = w.k.remove_operator(&w.ann, w.ben.id(), "left").await;
    let state = asked.as_ref().map(|q| q.state.as_str()).ok();
    assert_eq!(state, Some("waiting"), "AN ADMIN'S REMOVAL did not wait");
    let q = asked.expect("asked");
    let q2 =
        w.k.remove_operator(&w.ann, cat.id(), "left")
            .await
            .expect("asked");
    assert!(w.k.operator_sign_in(ISS, "ben").await.is_ok());
    assert_eq!(
        code(w.k.end_operator_request(&w.ben, q.id, "no").await),
        "platform.not_allowed",
        "AN ADMIN ENDED their own removal"
    );
    let done =
        w.k.countersign_operator(&cat, q.id, "agreed")
            .await
            .expect("confirmed");
    assert_eq!(done.state, "used");
    assert_eq!(
        code(w.k.operator_sign_in(ISS, "ben").await),
        "platform.not_operator"
    );
    // Asked while three remained, confirmed when it would leave one.
    assert_eq!(
        code(w.k.countersign_operator(&cat, q2.id, "r").await),
        "platform.last_admins",
        "A LATE CONFIRMATION left one admin"
    );
    let log =
        w.k.platform_audit(&w.ann, AuditScope::Platform, AuditPage::default())
            .await
            .expect("the log");
    assert_eq!(
        log.iter()
            .filter(|e| e.action == "operators.remove")
            .count(),
        2,
        "A REMOVAL left no row"
    );
    w.db.drop_db().await;
}

/// What the app role may do to the tables itself, whatever code runs as it.
#[tokio::test]
async fn the_database_adds_and_removes_no_operator_without_a_confirmed_request() {
    let Some(w) = world().await else { return };
    let (app, conn) = tokio_postgres::connect(&w.db.app_url(), tokio_postgres::NoTls)
        .await
        .expect("connects as the app role");
    tokio::spawn(conn);
    let add = |req: Uuid, role: &str| {
        format!(
            "INSERT INTO platform_operators (id, issuer, subject, email, role, request_id)
             VALUES (gen_random_uuid(), '{ISS}', 'forged', '{NEW}', '{role}', '{req}')"
        )
    };
    let refused = async |sql: &str| {
        app.batch_execute("BEGIN").await.unwrap();
        let r = app.batch_execute(sql).await;
        app.batch_execute("ROLLBACK").await.unwrap();
        r.err()
            .and_then(|e| {
                e.as_db_error()
                    .and_then(|d| d.constraint().map(str::to_string))
            })
            .unwrap_or_else(|| "taken".into())
    };
    let good = w.invited(NEW, "support").await;
    assert_eq!(
        refused(&add(good, "support")).await,
        "taken",
        "the invited one"
    );
    assert_eq!(
        refused(&add(good, "platform_admin")).await,
        "platform_operators_request",
        "THE DATABASE TOOK another role than the invited one"
    );
    let waiting =
        w.k.invite_operator(&w.ann, NEW, "read_only", "r")
            .await
            .expect("asked");
    assert_eq!(
        refused(&add(waiting.id, "read_only")).await,
        "platform_operators_second",
        "THE DATABASE TOOK an unconfirmed operator"
    );
    let gone = format!(
        "UPDATE platform_operators SET removed_at = now() WHERE id = '{}'",
        w.ben.id()
    );
    w.db.exec(&gone).await;
    assert_eq!(
        refused(&add(good, "support")).await,
        "platform_operators_second",
        "THE DATABASE TOOK a removed admin's confirmation"
    );
    w.db.exec(&gone.replace("now()", "NULL")).await;
    assert_eq!(
        refused(&format!(
            "UPDATE operator_requests SET approved_by = requested_by, approved_at = now() WHERE id = '{}'",
            waiting.id
        ))
        .await,
        "operator_requests_second",
        "THE DATABASE TOOK an admin's own confirmation"
    );
    let remove = |o: &Operator| {
        format!(
            "UPDATE platform_operators SET removed_at = now() WHERE id = '{}'",
            o.id()
        )
    };
    assert_eq!(
        refused(&remove(&w.sue)).await,
        "platform_operators_request",
        "THE DATABASE REMOVED an operator nobody asked to remove"
    );
    let ask = |target: &Operator, second: &str| {
        format!(
            "INSERT INTO operator_requests (id, operator_id, email, role, reason, requested_by, requested_email,
               lapses_at, approved_by, approved_at)
             VALUES (gen_random_uuid(), '{}', 'e', 'r', 'r', '{}', 'e', now() + interval '1 hour', {second}); {}",
            target.id(),
            w.ann.id(),
            remove(target)
        )
    };
    let ben = format!("'{}', now()", w.ben.id());
    assert_eq!(
        refused(&ask(&w.sue, "NULL, NULL")).await,
        "taken",
        "a support operator"
    );
    assert_eq!(
        refused(&ask(&w.ben, &ben)).await,
        "platform_operators_two_admins",
        "THE DATABASE LEFT one platform admin"
    );
    let cat = operator(&w.db, &w.k, "cat", "platform_admin").await;
    assert_eq!(
        refused(&ask(&cat, "NULL, NULL")).await,
        "platform_operators_second",
        "THE DATABASE REMOVED an admin on one word"
    );
    assert_eq!(
        refused(&ask(&cat, &ben)).await,
        "taken",
        "a confirmed removal"
    );
    drop(app);
    w.db.drop_db().await;
}

/// The time a request stays open is the platform's present one, on a server that has not read it since too.
#[tokio::test]
async fn a_changed_request_time_holds_at_once_on_every_server() {
    let Some(w) = world().await else { return };
    let other = w.db.kernel(Arc::new(FixedClock(0)));
    let hours = async |email: &str| {
        let q = other
            .invite_operator(&w.ann, email, "support", "r")
            .await
            .expect("asked");
        (q.lapses_at - q.requested_at).num_hours()
    };
    assert_eq!(hours("a@example.test").await, 72);
    let set = PlatformValuesChange {
        version: 0,
        values: [("operators.request_hours".to_string(), Some(json!(5)))].into(),
        reason: "shorter".into(),
    };
    w.k.set_platform_values(&w.ann, &set).await.expect("set");
    assert_eq!(hours("b@example.test").await, 5, "THE OLD TIME still holds");
    w.db.drop_db().await;
}

/// Two confirmations at once, each leaving two admins alone but one together.
#[tokio::test]
async fn two_removals_at_once_leave_two_admins() {
    let Some(w) = world().await else { return };
    let cat = operator(&w.db, &w.k, "cat", "platform_admin").await;
    let a =
        w.k.remove_operator(&w.ann, w.ben.id(), "r")
            .await
            .expect("asked");
    let b =
        w.k.remove_operator(&w.ann, cat.id(), "r")
            .await
            .expect("asked");
    let (x, y) = tokio::join!(
        w.k.countersign_operator(&cat, a.id, "r"),
        w.k.countersign_operator(&w.ben, b.id, "r")
    );
    let ok = [x.is_ok(), y.is_ok()].iter().filter(|k| **k).count();
    assert_eq!(ok, 1, "BOTH REMOVALS passed, or none: {x:?} {y:?}");
    assert_eq!(w.k.operators(&w.ann).await.expect("list").len(), 3);
    w.db.drop_db().await;
}
