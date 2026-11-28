//! Every refusal of a write at once (planning step 5, lesson C132): a write answers all the refusals of the stage
//! that refused it, each with its declared code, on the write and on its dry run (the preview) alike. Stages keep
//! ADR 024's order (422 fields and inputs before the record is read, 409 guards, locks, then record rules on the row
//! as written); within a stage nothing is cut short.
use kernel_api::{PortError, Reason, Record, RecordId, Records, Value, Write};

use super::commands::{OCC, World, inputs, pack_with, world};
use super::fixtures::*;

/// `(code, field or input)` of every refusal of a write, in the answer's order.
fn all(r: Result<impl std::fmt::Debug, PortError>) -> (u16, Vec<(String, String)>) {
    let (status, reason): (u16, Reason) = match r {
        Err(PortError::Invalid(r)) => (422, r),
        Err(PortError::Refused(r)) => (409, r),
        other => panic!("not a refusal: {other:?}"),
    };
    let each = reason
        .each()
        .into_iter()
        .map(|x| {
            let at = ["field", "input"]
                .iter()
                .find_map(|k| x.params.get(*k).and_then(|v| v.as_str()))
                .unwrap_or("")
                .to_string();
            (x.code, at)
        })
        .collect();
    (status, each)
}

fn pairs(p: &[(&str, &str)]) -> Vec<(String, String)> {
    p.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

async fn count(w: &World) -> i64 {
    w.admin
        .query_one(
            "SELECT count(*) FROM occurrences WHERE tenant_id = $1",
            &[&w.t.id.0],
        )
        .await
        .unwrap()
        .get(0)
}

fn time(s: i64) -> Value {
    Value::Time(chrono::DateTime::from_timestamp(s, 0).unwrap())
}

/// Fields, inputs and versions: every 422 of a create, an update and a command in one answer, on the write and on
/// its dry run; the same writes without the faults pass.
#[tokio::test]
async fn every_field_and_input_refusal_is_answered_at_once() {
    let Some(w) = world().await else {
        return;
    };
    let k = w.kernel(manifest::tutoring(), NOW);
    let start = NOW + 3600;
    let good = Record::from([
        ("site_id".to_string(), Value::Uuid(w.t.org.sites[0][0])),
        ("provider_id".to_string(), Value::Uuid(w.t.tutors[0])),
        ("beneficiary_id".to_string(), Value::Uuid(w.t.children[0])),
        ("title".to_string(), Value::Text("new".into())),
        ("starts_at".to_string(), time(start)),
        ("ends_at".to_string(), time(start + 3600)),
    ]);
    // Create: an unknown field, a wrong type and a missing field.
    let mut bad = good.clone();
    bad.insert("colour".into(), Value::Text("red".into()));
    bad.insert("title".into(), Value::Int(3));
    bad.remove("beneficiary_id");
    let want = pairs(&[
        ("field.unknown", "colour"),
        ("field.wrong_type", "title"),
        ("field.missing", "beneficiary_id"),
    ]);
    let n = count(&w).await;
    assert_eq!(
        all(k.create(&w.coord, "occurrences", bad.clone()).await),
        (422, want.clone()),
        "a create answered fewer than its three field refusals"
    );
    let preview = Write::Create {
        entity: "occurrences".into(),
        fields: bad,
    };
    assert_eq!(
        all(k.dry_run(&w.coord, vec![preview]).await),
        (422, want),
        "the preview answered fewer refusals than the write"
    );
    assert_eq!(count(&w).await, n, "a refused create kept something");
    k.create(&w.coord, "occurrences", good)
        .await
        .expect("the same create without the faults passes");
    // Update: two wrong types and no version.
    let o = w.occ("A").await;
    let upd = Record::from([
        ("title".to_string(), Value::Int(1)),
        ("starts_at".to_string(), Value::Text("soon".into())),
    ]);
    assert_eq!(
        all(k.update(&w.coord, "occurrences", o, upd).await),
        (
            422,
            pairs(&[
                ("field.wrong_type", "starts_at"),
                ("field.wrong_type", "title"),
                ("record.version_required", ""),
            ])
        ),
        "an update answered fewer than its three refusals"
    );
    // Command: an unknown input, a reason not in the list, and a field the command does not set.
    let mut i = inputs(&[("reason", "nope")]);
    i.insert("colour".into(), Value::Text("red".into()));
    let fields = at_version(
        Record::from([("title".to_string(), Value::Text("t".into()))]),
        1,
    );
    let r = k
        .command(&w.coord, "occurrences", o, "cancel", i, fields)
        .await;
    assert_eq!(
        all(r),
        (
            422,
            pairs(&[
                ("command.field_not_allowed", "title"),
                ("command.input_unknown", "colour"),
                ("field.not_an_option", "reason"),
            ])
        ),
        "a command answered fewer than its three refusals"
    );
    assert_eq!(
        w.status(o).await,
        ("planned".into(), 0),
        "a refused command kept something"
    );
    k.command(
        &w.coord,
        "occurrences",
        o,
        "cancel",
        inputs(&[("reason", "site_closed")]),
        Record::new(),
    )
    .await
    .expect("the same command without the faults passes");
    drop(k);
    w.db.drop_all(&[]).await;
}

/// Guards, locks and record rules: every one that refuses is in the answer, each with its declared code; a rule
/// answer puts its 422s first (ADR 024), so its status is that of the first.
#[tokio::test]
async fn every_guard_lock_and_rule_refusal_is_answered_at_once() {
    let Some(w) = world().await else {
        return;
    };
    let rule = "  - { require: \"record.ends_at > record.starts_at\", refused: occurrence.ends_before_start }";
    let m = pack_with(&[
        (
            OCC,
            "      - { require: \"now < record.ends_at\", refused: occurrence.already_ended }",
            "      - { require: \"now < record.ends_at\", refused: occurrence.already_ended }\n      - { require: \"record.title != 'g'\", refused: period.closed }",
        ),
        (
            OCC,
            &format!("rules:\n{rule}"),
            &format!(
                "locks:\n  - {{ when: \"record.title == 'frozen'\", fields: [starts_at, ends_at] }}\nrules:\n  - {{ require: \"record.title != 'x'\", refused: occurrence.already_ended }}\n{rule}"
            ),
        ),
    ]);
    let k = w.kernel(m, NOW);
    // Guards: an occurrence whose end has passed and that is titled `g` breaks both.
    let g = w.occ("g").await;
    w.admin
        .execute(
            "UPDATE occurrences SET starts_at = to_timestamp($2), ends_at = to_timestamp($3) WHERE id = $1",
            &[&g.0, &((NOW - 7200) as f64), &((NOW - 3600) as f64)],
        )
        .await
        .unwrap();
    let cancel = |id: RecordId| {
        k.command(
            &w.coord,
            "occurrences",
            id,
            "cancel",
            inputs(&[("reason", "site_closed")]),
            Record::new(),
        )
    };
    assert_eq!(
        all(cancel(g).await),
        (
            409,
            pairs(&[("occurrence.already_ended", ""), ("period.closed", "")])
        ),
        "a command answered fewer than its two guard refusals"
    );
    // Locks: both locked fields a write changes.
    let f = w.occ("frozen").await;
    let moved = at_version(
        Record::from([
            ("starts_at".to_string(), time(NOW + 7200)),
            ("ends_at".to_string(), time(NOW + 10800)),
        ]),
        1,
    );
    assert_eq!(
        all(k.update(&w.coord, "occurrences", f, moved.clone()).await),
        (
            409,
            pairs(&[("field.locked", "starts_at"), ("field.locked", "ends_at")])
        ),
        "an update answered fewer than its two lock refusals"
    );
    // Record rules: the row as written breaks a 409 rule and a 422 one; the 422 comes first.
    let x = w.occ("x").await;
    let back = at_version(Record::from([("ends_at".to_string(), time(NOW))]), 1);
    let preview = Write::Update {
        entity: "occurrences".into(),
        id: x,
        fields: back.clone(),
    };
    let want = (
        422,
        pairs(&[
            ("occurrence.ends_before_start", ""),
            ("occurrence.already_ended", ""),
        ]),
    );
    assert_eq!(
        all(k.update(&w.coord, "occurrences", x, back).await),
        want,
        "an update answered fewer than its two rule refusals"
    );
    assert_eq!(
        all(k.dry_run(&w.coord, vec![preview]).await),
        want,
        "the preview answered fewer rule refusals than the write"
    );
    assert_eq!(version_of(&w.admin, "occurrences", x.0).await, 1);
    // Each passes once its faults are gone.
    let ok = w.occ("ok").await;
    cancel(ok)
        .await
        .expect("cancel passes when the guards hold");
    let free = w.occ("free").await;
    k.update(&w.coord, "occurrences", free, moved)
        .await
        .expect("an unlocked record moves");
    drop(k);
    w.db.drop_all(&[]).await;
}

/// Review F3: subject fields, the writes of a batch, and a row's own rules with its dependents' are each answered
/// whole: two subject fields rewritten give two refusals; a batch with two refused writes answers both, each with its
/// position, and keeps nothing (a passing write between them included); an occurrence update that breaks its own
/// rule and its report's answers both rules.
#[tokio::test]
async fn subjects_batches_and_dependents_answer_every_refusal() {
    let Some(w) = world().await else {
        return;
    };
    let m = pack_with(&[
        (
            "packs/tutoring/modules/scheduling.yaml",
            "commands: [occurrence.cancel,",
            "commands: [occurrence.cancel, report.countersign,",
        ),
        (
            "packs/tutoring/blueprints/report.yaml",
            "    set:\n      signed_at: now\n",
            "    set:\n      signed_at: now\n  countersign:\n    label: command.report.sign\n    from: [signed]\n    to: signed\n    by: [user]\n    subject_only: true\n    subject_field: site_id\n",
        ),
    ]);
    let k = w.kernel(m, NOW);
    let occ = w.occ("A").await;
    let report = RecordId(w.report(occ, w.t.tutors[0], "draft").await);
    let both = at_version(
        Record::from([
            ("author_id".to_string(), Value::Uuid(w.t.tutors[1])),
            ("site_id".to_string(), Value::Uuid(w.t.org.sites[0][1])),
        ]),
        1,
    );
    assert_eq!(
        all(k.update(&w.coord, "reports", report, both).await),
        (
            422,
            pairs(&[
                ("field.immutable", "author_id"),
                ("field.immutable", "site_id")
            ])
        ),
        "an update answered fewer than its two subject refusals"
    );
    // A batch: a refused update, a passing one, a refused command.
    let other = w.occ("B").await;
    let writes = vec![
        Write::Update {
            entity: "occurrences".into(),
            id: occ,
            fields: at_version(Record::from([("title".to_string(), Value::Int(1))]), 1),
        },
        Write::Update {
            entity: "occurrences".into(),
            id: other,
            fields: at_version(
                Record::from([("title".to_string(), Value::Text("kept?".into()))]),
                1,
            ),
        },
        Write::Command {
            entity: "occurrences".into(),
            id: other,
            command: "cancel".into(),
            inputs: inputs(&[("reason", "nope")]),
            fields: Record::new(),
        },
    ];
    let positions = |r: Result<Vec<Record>, PortError>| -> Vec<(String, i64)> {
        let reason = match r {
            Err(PortError::Invalid(r)) | Err(PortError::Refused(r)) => r,
            other => panic!("not a refusal: {other:?}"),
        };
        reason
            .each()
            .into_iter()
            .map(|x| {
                let at = x.params.get("write").and_then(|v| v.as_i64()).unwrap_or(-1);
                (x.code, at)
            })
            .collect()
    };
    let want = vec![
        ("field.wrong_type".to_string(), 0),
        ("field.not_an_option".to_string(), 2),
    ];
    assert_eq!(
        positions(k.batch(&w.coord, writes.clone()).await),
        want,
        "a batch answered fewer refusals than its refused writes"
    );
    assert_eq!(
        positions(k.dry_run(&w.coord, writes).await),
        want,
        "a batch preview answered fewer refusals than the batch"
    );
    assert_eq!(
        version_of(&w.admin, "occurrences", other.0).await,
        1,
        "a refused batch kept its passing write"
    );
    // Own rule and dependent rule: the end before the start, and the beneficiary moved away from the report.
    let away = at_version(
        Record::from([
            ("ends_at".to_string(), time(NOW)),
            ("beneficiary_id".to_string(), Value::Uuid(w.t.children[1])),
        ]),
        1,
    );
    assert_eq!(
        all(k.update(&w.coord, "occurrences", occ, away).await),
        (
            422,
            pairs(&[
                ("occurrence.ends_before_start", ""),
                ("report.occurrence_mismatch", "")
            ])
        ),
        "an update answered fewer than its own and its dependent's rule refusals"
    );
    drop(k);
    w.db.drop_all(&[]).await;
}
