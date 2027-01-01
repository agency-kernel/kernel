//! What must still be true of the rows around a message's record (`notify.still`), when it is queued and when it is sent.
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use kernel_api::ActorId;
use uuid::Uuid;

use super::notify_recipients::{Agency, Session, W, telling_on, world_on};
use crate::Dispatcher;

async fn world(still: &str) -> Option<W> {
    let still = format!("          still: {still}\n");
    world_on(telling_on(
        "[{ field: provider_id }]",
        "in_app",
        still.leak(),
    ))
    .await
}

/// A session whose tutor may see it.
async fn session(w: &W, a: &Agency) -> Session {
    let s = w.session(a).await;
    w.db.bootstrap_member(a.id, ActorId(s.provider), a.here, "tutor", &[])
        .await;
    s
}

/// A row of the agency `a` that says `party` is on the session, `joined` or not.
async fn on_it(w: &W, a: &Agency, s: &Session, party: Uuid, role: &str, joined: bool) {
    let at = if joined { "now()" } else { "NULL" };
    w.db.exec(&format!(
        "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, joined_at) \
         VALUES ('{}', '{}', '{}', '{}', '{party}', '{role}', {at})",
        a.id.0,
        Uuid::now_v7(),
        s.id,
        a.here
    ))
    .await;
}

/// How the one message of the agency ended.
async fn end(w: &W, a: &Agency) -> (String, Option<String>) {
    w.captured(a).await;
    let mut rows = w.db.deliveries(a.id).await;
    assert_eq!(rows.len(), 1, "one message: {rows:?}");
    let r = rows.remove(0);
    (r.state, r.reason)
}

fn dropped() -> (String, Option<String>) {
    ("refused".into(), Some("messaging.no_longer_due".into()))
}

const SENT: &str = "sent";

/// `none` with `party`: the message to join is dropped once its person has joined, not because somebody else has, nor
/// for a row of another agency.
#[tokio::test]
async fn a_message_is_dropped_once_its_person_has_arrived() {
    let none = "{ none: [{ entity: participation, by: occurrence_id, party: party_id, where: { joined_at: { set: true } } }] }";
    let Some(w) = world(none).await else { return };
    let (a, b, c, d) = (
        w.agency().await,
        w.agency().await,
        w.agency().await,
        w.agency().await,
    );
    let s = session(&w, &a).await;
    on_it(&w, &a, &s, s.provider, "provider", false).await;
    assert_eq!(w.told(&a).await, [s.provider], "it is queued before");
    w.db.exec("UPDATE participations SET joined_at = now()")
        .await;
    assert_eq!(end(&w, &a).await, dropped(), "sent AFTER THEY ARRIVED");

    let s = session(&w, &b).await;
    on_it(&w, &b, &s, s.beneficiary, "beneficiary", true).await;
    assert_eq!(w.told(&b).await, [s.provider], "SOMEBODY ELSE has arrived");
    assert_eq!(end(&w, &b).await.0, SENT, "and it is sent");

    let s = session(&w, &c).await;
    on_it(&w, &d, &s, s.provider, "provider", true).await;
    w.told(&c).await;
    assert_eq!(end(&w, &c).await.0, SENT, "a row of ANOTHER AGENCY counts");

    let s = session(&w, &d).await;
    on_it(&w, &d, &s, s.provider, "provider", true).await;
    assert!(
        w.told(&d).await.is_empty(),
        "QUEUED for who is there already"
    );
    w.db.drop_db().await;
}

/// Asked again in the transaction that sends it, about the same person: who joins while the message waits for its turn,
/// after it was prepared, is not told to join.
#[tokio::test]
async fn who_arrives_while_the_message_waits_for_its_turn_is_not_told() {
    let none = "{ none: [{ entity: participation, by: occurrence_id, party: party_id, where: { joined_at: { set: true } } }] }";
    let Some(w) = world(none).await else { return };
    let a = w.agency().await;
    let s = session(&w, &a).await;
    on_it(&w, &a, &s, s.provider, "provider", false).await;
    assert_eq!(w.told(&a).await, [s.provider]);
    // Another dispatcher holds the recipient's turn.
    let turn = format!(
        "SELECT pg_advisory_xact_lock(hashtextextended('{}/{}/in_app', 0))",
        a.id.0, s.provider
    );
    let held = w.db.hold(&turn).await;
    let d = Dispatcher::new(w.k.clone(), Arc::new(CaptureChannels::new())).unwrap();
    let id = a.id;
    let run = tokio::spawn(async move { d.drain(id).await.unwrap() });
    super::connection_gate::until_waiting(&w.db, &run).await;
    held.exec("UPDATE participations SET joined_at = now()")
        .await;
    held.release().await;
    let r = run.await.unwrap();
    assert_eq!((r.sent, r.refused), (0, 1), "JOINED MEANWHILE: {r:?}");
    assert_eq!(end(&w, &a).await, dropped());
    w.db.drop_db().await;
}

/// `some`: the message goes while such a row is there; `set: false` asks for an empty field.
#[tokio::test]
async fn a_message_waits_for_the_row_it_needs() {
    let some = "{ some: [{ entity: participation, by: occurrence_id, where: { role: [organiser], joined_at: { set: false } } }] }";
    let Some(w) = world(some).await else { return };
    let without = w.agency().await;
    let s = session(&w, &without).await;
    on_it(&w, &without, &s, Uuid::new_v4(), "observer", false).await;
    assert!(w.told(&without).await.is_empty(), "queued WITHOUT ITS ROW");

    let kept = w.agency().await;
    let s = session(&w, &kept).await;
    on_it(&w, &kept, &s, Uuid::new_v4(), "organiser", false).await;
    w.told(&kept).await;
    assert_eq!(end(&w, &kept).await.0, SENT, "its row is there");

    let changed = w.agency().await;
    let s = session(&w, &changed).await;
    on_it(&w, &changed, &s, Uuid::new_v4(), "organiser", false).await;
    w.told(&changed).await;
    w.db.exec("UPDATE participations SET joined_at = now()")
        .await;
    assert_eq!(end(&w, &changed).await, dropped(), "its row HAS CHANGED");
    w.db.drop_db().await;
}
