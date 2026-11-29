//! Row flags and reads by id, follow-ups (kernel review of row flags and of the planning reads):
//! - a lock over a single link the caller does not see reads as unknown (the flag is on, the write decides), the
//!   same on every row: a row whose link is hidden answers exactly like a row whose link is visible and unlocked;
//! - a command's flag is probed with the write the write path would make: a `set` value equal to the current one is
//!   no write, a `set` reading `inputs` is one (its value is the caller's to give);
//! - `records_by_ids` reads each id once, in list pages.
//!
//! Positive cases first on the same rows (GQ1).
use std::collections::BTreeMap;

use kernel_api::{Record, RecordId, Records, RequestCtx, Value};
use uuid::Uuid;

use super::commands::{OCC, World, pack_with, world};
use super::fixtures::*;
use crate::browse::Browse;

const RULES: &str = "# Record rules hold on every create, update and command";

/// A pack with `locks` (YAML list items) on occurrences.
fn with_locks(items: &str) -> &'static manifest::Manifest {
    pack_with(&[(OCC, RULES, &format!("locks:\n{items}\n{RULES}"))])
}

async fn flags(k: &crate::Kernel, ctx: &RequestCtx) -> BTreeMap<Uuid, BTreeMap<String, bool>> {
    let page = k
        .browse(ctx, "occurrences", Browse::default())
        .await
        .expect("the list answers");
    page.rows
        .iter()
        .zip(page.permits)
        .map(|(r, p)| match r.get("id") {
            Some(Value::Uuid(u)) => (*u, p),
            other => panic!("{other:?}"),
        })
        .collect()
}

async fn sql(w: &World, q: &str, id: RecordId, v: &(dyn tokio_postgres::types::ToSql + Sync)) {
    w.admin.execute(q, &[&id.0, v]).await.unwrap();
}

/// A lock over the single link `parent`: the coordinator sees both parents, and `edit` is off on the child of the
/// cancelled one only. The tutor sees the parent they deliver, not the cancelled one (another tutor's): the child
/// under the hidden parent answers exactly like the child under the visible, unlocked one (`edit` on, the write
/// decides), in the list and in the detail.
#[tokio::test]
async fn a_hidden_single_link_tells_nothing_about_it() {
    let Some(w) = world().await else { return };
    let k = w.kernel(
        with_locks("  - { when: \"related.parent.status == 'cancelled'\", refused: field.locked }"),
        NOW,
    );
    let visible_parent = w.occ("visible parent").await;
    let hidden_parent = w.occ("hidden parent").await;
    sql(
        &w,
        "UPDATE occurrences SET provider_id = $2, status = 'cancelled' WHERE id = $1",
        hidden_parent,
        &w.t.tutors[1],
    )
    .await;
    let (under_visible, under_hidden) = (w.occ("a").await, w.occ("b").await);
    for (row, parent) in [
        (under_visible, visible_parent),
        (under_hidden, hidden_parent),
    ] {
        sql(
            &w,
            "UPDATE occurrences SET parent_id = $2 WHERE id = $1",
            row,
            &parent.0,
        )
        .await;
    }
    let coord = flags(&k, &w.coord).await;
    assert!(coord[&under_visible.0]["edit"], "{coord:?}");
    assert!(
        !coord[&under_hidden.0]["edit"],
        "the coordinator sees the lock hold: {coord:?}"
    );
    let tutor = flags(&k, &w.tutor).await;
    assert!(
        !tutor.contains_key(&hidden_parent.0),
        "the tutor does not see the other tutor's session"
    );
    assert_eq!(
        tutor[&under_hidden.0], tutor[&under_visible.0],
        "a hidden single link changes the tutor's flags: {tutor:?}"
    );
    assert!(tutor[&under_hidden.0]["edit"], "{tutor:?}");
    let row = k.get(&w.tutor, "occurrences", under_hidden).await.unwrap();
    assert_eq!(
        k.record_permits(&w.tutor, "occurrences", &row)
            .await
            .unwrap(),
        tutor[&under_hidden.0],
        "detail and list"
    );
}

/// A `set` value equal to the current one is no write (as `command::changed` has it): under a lock that always holds
/// on `overridden`, `cancel` (which sets `overridden: true`) is on where the session is already overridden and off
/// where it is not, and the write agrees.
#[tokio::test]
async fn a_set_value_equal_to_the_current_one_is_no_write() {
    let Some(w) = world().await else { return };
    let k = w.kernel(
        with_locks("  - { fields: [overridden], when: \"true\", refused: field.locked }"),
        NOW,
    );
    let (already, not_yet) = (w.occ("already overridden").await, w.occ("not yet").await);
    sql(
        &w,
        "UPDATE occurrences SET overridden = $2 WHERE id = $1",
        already,
        &true,
    )
    .await;
    let coord = flags(&k, &w.coord).await;
    assert!(
        coord[&already.0]["cancel"],
        "cancel writes nothing under the lock where overridden is already true: {coord:?}"
    );
    assert!(
        !coord[&not_yet.0]["cancel"],
        "cancel changes overridden under the lock: {coord:?}"
    );
    let inputs = Record::from([("reason".into(), Value::Text("site_closed".into()))]);
    let run = |id| {
        k.command(
            &w.coord,
            "occurrences",
            id,
            "cancel",
            inputs.clone(),
            Record::new(),
        )
    };
    assert!(run(already).await.is_ok(), "the write agrees (on)");
    assert_eq!(
        run(not_yet).await.map(|_| ()).map_err(|e| e.reason().code),
        Err("field.locked".to_string()),
        "the write agrees (off)"
    );
}

/// A `set` reading `inputs` is a write (its value is the caller's to give): under a lock that always holds on
/// `starts_at`, `move` (which sets `starts_at: inputs.starts_at`) is off, while `cancel` on the same row is on.
#[tokio::test]
async fn a_set_reading_inputs_is_a_write() {
    let Some(w) = world().await else { return };
    let k = w.kernel(
        with_locks("  - { fields: [starts_at], when: \"true\", refused: field.locked }"),
        NOW,
    );
    let row = w.occ("planned").await;
    let coord = flags(&k, &w.coord).await;
    assert!(
        coord[&row.0]["cancel"],
        "cancel writes no locked field: {coord:?}"
    );
    assert!(
        !coord[&row.0]["move"],
        "move writes starts_at from its inputs: {coord:?}"
    );
}

/// `records_by_ids`: each id once, read in list pages. More than a page of ids, the visible session given twice
/// (first, and again past the first page): it comes back once; an unknown id is simply absent. A single query over
/// more than a page of ids is refused (H11), so the paging is load-bearing.
#[tokio::test]
async fn records_by_ids_reads_each_id_once_in_pages() {
    let Some(w) = world().await else { return };
    let k = w.kernel(manifest::tutoring(), NOW);
    let seen = w.occ("seen").await.0;
    let max = k.limits.list.max as usize;
    let mut ask = vec![seen];
    ask.extend((0..max + 3).map(|_| Uuid::now_v7()));
    ask.push(seen);
    let got: Vec<Uuid> = k
        .records_by_ids(&w.coord, "occurrences", &ask)
        .await
        .expect("records by ids")
        .iter()
        .map(|r| match r.get("id") {
            Some(Value::Uuid(u)) => *u,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        got,
        vec![seen],
        "the visible session, once, from {} ids",
        ask.len()
    );
}
