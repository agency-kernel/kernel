//! Row flags never vary with what the caller cannot see (P7, review of `fix/row-flags-locks`, kernel#9): a flag's
//! checks read related records only under the caller's view. Where the caller sees them all the flag is exact
//! (the coordinator here); a record hidden from the caller changes nothing (the tutor's row with the child's hidden
//! participation answers exactly like the row without one), in the list and in the detail alike. Positive case
//! first on the same rows (GQ1).
use std::collections::BTreeMap;

use kernel_api::{Record, RecordId, Records, Value};

use super::commands::{OCC, World, pack_with, world};
use super::fixtures::*;
use crate::browse::Browse;

/// The world's two planned sessions, one with its child's participation (which the tutor does not see: tutors see
/// their own participations only), one without.
async fn rows(w: &World, k: &crate::Kernel) -> (RecordId, RecordId) {
    let (with, without) = (w.occ("with").await, w.occ("without").await);
    k.create(
        &w.coord,
        "participations",
        Record::from([
            ("occurrence_id".to_string(), Value::Uuid(with.0)),
            ("site_id".to_string(), Value::Uuid(w.t.org.sites[0][0])),
            ("party_id".to_string(), Value::Uuid(w.t.children[0])),
            ("role".to_string(), Value::Text("beneficiary".into())),
        ]),
    )
    .await
    .expect("the child's participation");
    (with, without)
}

/// Flags of every listed occurrence, by id.
async fn flags(
    k: &crate::Kernel,
    ctx: &kernel_api::RequestCtx,
) -> BTreeMap<uuid::Uuid, BTreeMap<String, bool>> {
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

/// The tutor's flags on one row, from the detail route (`record_permits`, the read the detail edge makes).
async fn detail_flags(
    k: &crate::Kernel,
    ctx: &kernel_api::RequestCtx,
    id: RecordId,
) -> BTreeMap<String, bool> {
    let row = k.get(ctx, "occurrences", id).await.expect("visible");
    k.record_permits(ctx, "occurrences", &row)
        .await
        .expect("flags")
}

/// A lock over a relation whose answer would change with the hidden record: the coordinator sees the child's
/// participation, the lock holds and `edit` is off on that row only. The tutor does not see it: both rows answer
/// the same (`edit` on, the write decides), so the list tells them nothing, and the detail agrees with the list.
#[tokio::test]
async fn a_lock_over_hidden_records_tells_nothing_about_them() {
    let Some(w) = world().await else { return };
    let m = pack_with(&[(
        OCC,
        "# Record rules hold on every create, update and command",
        "locks:\n  - { when: \"related.attendance.size() > 0\", refused: field.locked }\n# Record rules hold on every create, update and command",
    )]);
    let k = w.kernel(m, NOW);
    let (with, without) = rows(&w, &k).await;
    let coord = flags(&k, &w.coord).await;
    assert!(
        !coord[&with.0]["edit"],
        "the coordinator sees the lock hold: {coord:?}"
    );
    assert!(coord[&without.0]["edit"], "{coord:?}");
    let tutor = flags(&k, &w.tutor).await;
    assert_eq!(
        tutor[&with.0], tutor[&without.0],
        "a hidden related record changes the tutor's flags: {tutor:?}"
    );
    assert!(tutor[&with.0]["edit"], "{tutor:?}");
    assert_eq!(
        detail_flags(&k, &w.tutor, with).await,
        tutor[&with.0],
        "detail and list"
    );
}

/// A guard over a relation on one command only: the coordinator's `cancel` follows the participation they see;
/// the tutor's flags are the same on both rows, the row with a hidden participation included.
#[tokio::test]
async fn a_guard_over_hidden_records_tells_nothing_about_them() {
    let Some(w) = world().await else { return };
    let m = pack_with(&[(
        OCC,
        "      - { require: \"now < record.ends_at\", refused: occurrence.already_ended }",
        "      - { require: \"now < record.ends_at\", refused: occurrence.already_ended }\n      - { require: \"related.attendance.size() == 0\", refused: occurrence.already_ended }",
    )]);
    let k = w.kernel(m, NOW);
    let (with, without) = rows(&w, &k).await;
    let coord = flags(&k, &w.coord).await;
    assert!(
        !coord[&with.0]["cancel"],
        "the coordinator sees the guard fail: {coord:?}"
    );
    assert!(
        coord[&without.0]["cancel"] && coord[&with.0]["move"],
        "{coord:?}"
    );
    let tutor = flags(&k, &w.tutor).await;
    assert_eq!(
        tutor[&with.0], tutor[&without.0],
        "a hidden related record changes the tutor's flags: {tutor:?}"
    );
    assert!(tutor[&with.0]["cancel"], "{tutor:?}");
    assert_eq!(
        detail_flags(&k, &w.tutor, with).await,
        tutor[&with.0],
        "detail and list"
    );
}
