//! Record rules (step 3b) and optimistic concurrency (step 3c) through the real kernel path, for every writer that
//! goes through `Records`: create, update, command, batch and dry run here; flows in
//! `automations::a_flow_write_is_held_to_the_record_rules`, module routes in `module_e2e`, the HTTP edge in the
//! server's `records` tests. Each refusal is preceded by the same writer passing with the rule satisfied (GQ1), and
//! each refusal is checked to have written nothing.
use kernel_api::{PortError, Record, RecordId, Records, Value, Write};
use uuid::Uuid;

use super::commands::{OCC, World, code, inputs, without_conflicts, world};
use super::fixtures::*;

const RULE: &str =
    "  - { require: \"record.ends_at > record.starts_at\", refused: occurrence.ends_before_start }";

fn time(s: i64) -> Value {
    Value::Time(chrono::DateTime::from_timestamp(s, 0).unwrap())
}

/// An occurrence one hour long starting at `start`, as a create sends it.
fn new_occ(w: &World, start: i64, end: i64) -> Record {
    Record::from([
        ("id".to_string(), Value::Uuid(Uuid::new_v4())),
        ("site_id".to_string(), Value::Uuid(w.t.org.sites[0][0])),
        ("provider_id".to_string(), Value::Uuid(w.t.tutors[0])),
        ("beneficiary_id".to_string(), Value::Uuid(w.t.children[0])),
        ("title".to_string(), Value::Text("new".into())),
        ("starts_at".to_string(), time(start)),
        ("ends_at".to_string(), time(end)),
    ])
}

fn update(id: RecordId, version: i64, f: &[(&str, Value)]) -> Write {
    Write::Update {
        entity: "occurrences".into(),
        id,
        fields: at_version(
            f.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
            version,
        ),
    }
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

async fn title(w: &World, id: RecordId) -> String {
    w.admin
        .query_one("SELECT title FROM occurrences WHERE id = $1", &[&id.0])
        .await
        .unwrap()
        .get(0)
}

/// The pack's rule (end after start, 422) on create, update, batch and dry run, and a 409 rule a command breaks
/// (here: a cancelled occurrence titled `keep`), each refused with its declared code.
#[tokio::test]
async fn record_rules_hold_for_every_writer() {
    let Some(w) = world().await else {
        return;
    };
    let m = without_conflicts(&[(
        OCC,
        RULE,
        &format!(
            "{RULE}\n  - {{ require: \"!(record.status == 'cancelled' && record.title == 'keep')\", refused: occurrence.already_ended }}"
        ),
    )]);
    let k = w.kernel(m, NOW);
    let start = NOW + 3600;
    // Create: the rule passes, then fails (an end on the start is not after it).
    let n = count(&w).await;
    k.create(&w.coord, "occurrences", new_occ(&w, start, start + 3600))
        .await
        .expect("a valid window is created");
    assert_eq!(
        code(
            k.create(&w.coord, "occurrences", new_occ(&w, start, start))
                .await
        ),
        "occurrence.ends_before_start"
    );
    assert_eq!(count(&w).await, n + 1, "the refused create kept nothing");
    // Update: the rule is checked on the row as written (only `ends_at` is sent; `starts_at` is the stored one).
    let o = w.occ("A").await;
    k.update(
        &w.coord,
        "occurrences",
        o,
        at_version(
            Record::from([("ends_at".to_string(), time(start + 7200))]),
            1,
        ),
    )
    .await
    .expect("a later end is accepted");
    let back = at_version(Record::from([("ends_at".to_string(), time(start - 1))]), 2);
    assert_eq!(
        code(k.update(&w.coord, "occurrences", o, back).await),
        "occurrence.ends_before_start"
    );
    assert_eq!(
        version_of(&w.admin, "occurrences", o.0).await,
        2,
        "the refused update kept nothing"
    );
    // Batch and dry run: a refused write undoes the writes before it.
    let refused = vec![
        update(o, 2, &[("title", Value::Text("B".into()))]),
        update(o, 3, &[("starts_at", time(start + 9000))]),
    ];
    assert_eq!(
        code(k.batch(&w.coord, refused.clone()).await),
        "occurrence.ends_before_start"
    );
    assert_eq!(
        code(k.dry_run(&w.coord, refused).await),
        "occurrence.ends_before_start"
    );
    assert_eq!(title(&w, o).await, "A", "the refused batch kept nothing");
    k.batch(
        &w.coord,
        vec![update(o, 2, &[("title", Value::Text("B".into()))])],
    )
    .await
    .expect("the same batch without the bad write passes");
    // Command: the row after the transition breaks the 409 rule; the same command passes on another title.
    let why = || inputs(&[("reason", "site_closed")]);
    let keep = w.occ("keep").await;
    let r = k
        .command(
            &w.coord,
            "occurrences",
            keep,
            "cancel",
            why(),
            Record::new(),
        )
        .await;
    assert!(
        matches!(&r, Err(PortError::Refused(x)) if x.code == "occurrence.already_ended"),
        "a 409 rule is a conflict: {r:?}"
    );
    assert_eq!(w.status(keep).await, ("planned".into(), 0));
    let other = w.occ("other").await;
    k.command(
        &w.coord,
        "occurrences",
        other,
        "cancel",
        why(),
        Record::new(),
    )
    .await
    .expect("cancel passes when the rule holds");
    drop(k);
    w.db.drop_all(&[]).await;
}

/// A cross-record rule (the pack's report rule): a report must have the beneficiary and site of its occurrence,
/// read under the caller's access, on create and on update.
#[tokio::test]
async fn cross_record_rules_read_the_related_record() {
    let Some(w) = world().await else {
        return;
    };
    let k = w.kernel(without_conflicts(&[]), NOW);
    // Reports are drafted by the timer principal (the only creator the policies allow).
    let timer = kernel_api::RequestCtx::system(w.t.id, kernel_api::Cause::Timer);
    let occ = w.occ("A").await;
    let report = |beneficiary: Uuid| {
        Record::from([
            ("occurrence_id".to_string(), Value::Uuid(occ.0)),
            ("site_id".to_string(), Value::Uuid(w.t.org.sites[0][0])),
            ("author_id".to_string(), Value::Uuid(w.t.tutors[0])),
            ("beneficiary_id".to_string(), Value::Uuid(beneficiary)),
        ])
    };
    assert_eq!(
        code(k.create(&timer, "reports", report(w.t.children[1])).await),
        "report.occurrence_mismatch"
    );
    let r = k
        .create(&timer, "reports", report(w.t.children[0]))
        .await
        .expect("a report on its occurrence's beneficiary");
    let id = match r["id"] {
        Value::Uuid(u) => RecordId(u),
        _ => panic!(),
    };
    let moved = at_version(
        Record::from([("beneficiary_id".to_string(), Value::Uuid(w.t.children[1]))]),
        1,
    );
    assert_eq!(
        code(k.update(&w.coord, "reports", id, moved).await),
        "report.occurrence_mismatch"
    );
    assert_eq!(version_of(&w.admin, "reports", id.0).await, 1);
    // The other side (review F1): writing the occurrence the report reads checks the report's rule again. A change
    // that keeps them consistent passes; moving the occurrence's beneficiary or site away is refused, by a plain
    // update and inside a batch, and nothing is kept.
    k.update(
        &w.coord,
        "occurrences",
        occ,
        at_version(
            Record::from([("title".to_string(), Value::Text("renamed".into()))]),
            1,
        ),
    )
    .await
    .expect("a change the report does not read passes");
    for (field, to) in [
        ("beneficiary_id", w.t.children[1]),
        ("site_id", w.t.org.sites[0][1]),
    ] {
        let away = at_version(Record::from([(field.to_string(), Value::Uuid(to))]), 2);
        let r = k.update(&w.coord, "occurrences", occ, away.clone()).await;
        assert_eq!(
            code(r),
            "report.occurrence_mismatch",
            "{field}: the occurrence moved away from its report"
        );
        let r = k
            .batch(
                &w.coord,
                vec![Write::Update {
                    entity: "occurrences".into(),
                    id: occ,
                    fields: away,
                }],
            )
            .await;
        assert_eq!(code(r), "report.occurrence_mismatch", "{field} in a batch");
    }
    assert_eq!(
        version_of(&w.admin, "occurrences", occ.0).await,
        2,
        "the refused writes kept nothing"
    );
    // An occurrence without a report moves freely.
    let free = w.occ("free").await;
    k.update(
        &w.coord,
        "occurrences",
        free,
        at_version(
            Record::from([("beneficiary_id".to_string(), Value::Uuid(w.t.children[1]))]),
            1,
        ),
    )
    .await
    .expect("no dependent, no rule to break");
    drop(k);
    w.db.drop_all(&[]).await;
}

/// Review F4: a dependent found by its related row's old key. A report whose rule needs an occurrence of its
/// beneficiary (a `many` relation on `beneficiary_id`, not on the id) is checked again when an occurrence's
/// beneficiary moves away from it: the new key finds no report, the old one does, and the move is refused. Moving it
/// back, or moving an occurrence when another one keeps the report's rule true, passes.
#[tokio::test]
async fn a_dependent_is_found_by_the_old_key_too() {
    let Some(w) = world().await else {
        return;
    };
    let m = without_conflicts(&[(
        "packs/tutoring/blueprints/report.yaml",
        "relations:\n  occurrence: { entity: occurrence, on: occurrence_id }\nrules:\n  - require: \"related.occurrence.beneficiary_id == record.beneficiary_id && related.occurrence.site_id == record.site_id\"\n",
        "relations:\n  occurrence: { entity: occurrence, on: occurrence_id }\n  peers: { entity: occurrence, on: beneficiary_id, to: beneficiary_id, many: true }\nrules:\n  - require: \"size(related.peers) > 0\"\n",
    )]);
    let k = w.kernel(m, NOW);
    let occ = w.occ("A").await;
    w.report(occ, w.t.tutors[0], "draft").await;
    let to = |c: Uuid, v: i64| {
        at_version(
            Record::from([("beneficiary_id".to_string(), Value::Uuid(c))]),
            v,
        )
    };
    assert_eq!(
        code(
            k.update(&w.coord, "occurrences", occ, to(w.t.children[1], 1))
                .await
        ),
        "report.occurrence_mismatch",
        "the occurrence moved away from the report that reads it by the old key"
    );
    assert_eq!(version_of(&w.admin, "occurrences", occ.0).await, 1);
    // Another occurrence of the same beneficiary keeps the report's rule true: the move passes.
    let second = w.occ("B").await;
    k.update(&w.coord, "occurrences", occ, to(w.t.children[1], 1))
        .await
        .expect("another occurrence of the beneficiary keeps the rule true");
    let _ = second;
    drop(k);
    w.db.drop_all(&[]).await;
}

/// GT13: every write moves the version on; an update must carry the version it was computed from; a stale one is
/// refused with `record.stale`, and two writers holding the same version get one success and one refusal.
#[tokio::test]
async fn stale_and_blind_writes_are_refused() {
    let Some(w) = world().await else {
        return;
    };
    let k = std::sync::Arc::new(w.kernel(manifest::tutoring(), NOW));
    let start = NOW + 3600;
    let made = k
        .create(&w.coord, "occurrences", new_occ(&w, start, start + 3600))
        .await
        .unwrap();
    assert_eq!(made["version"], Value::Int(1));
    let mut forged = new_occ(&w, start, start + 3600);
    forged.insert("version".into(), Value::Int(7));
    assert_eq!(
        code(k.create(&w.coord, "occurrences", forged).await),
        "field.kernel_owned"
    );
    let o = w.occ("A").await;
    let retitle = |t: &str| Record::from([("title".to_string(), Value::Text(t.into()))]);
    // No version: refused before the row is read.
    assert_eq!(
        code(k.update(&w.coord, "occurrences", o, retitle("blind")).await),
        "record.version_required"
    );
    let r = k
        .update(&w.coord, "occurrences", o, at_version(retitle("B"), 1))
        .await
        .unwrap();
    assert_eq!(r["version"], Value::Int(2));
    // The same version again is stale; the refusal names the stored version.
    match k
        .update(&w.coord, "occurrences", o, at_version(retitle("lost"), 1))
        .await
    {
        Err(PortError::Refused(x)) => {
            assert_eq!(x.code, "record.stale");
            assert_eq!(serde_json::json!(x.params)["current"], serde_json::json!(2));
        }
        other => panic!("a stale update was not refused: {other:?}"),
    }
    assert_eq!(title(&w, o).await, "B");
    // A version must be an integer.
    let mut bad = retitle("x");
    bad.insert("version".into(), Value::Text("2".into()));
    assert_eq!(
        code(k.update(&w.coord, "occurrences", o, bad).await),
        "field.wrong_type"
    );
    // A command moves the version on; without fields of its own it may omit it, a stale one is refused.
    let why = || inputs(&[("reason", "site_closed")]);
    let stale = at_version(Record::new(), 1);
    assert_eq!(
        code(
            k.command(&w.coord, "occurrences", o, "cancel", why(), stale)
                .await
        ),
        "record.stale"
    );
    let c = k
        .command(&w.coord, "occurrences", o, "cancel", why(), Record::new())
        .await
        .unwrap();
    assert_eq!(c["version"], Value::Int(3));
    // In one batch each write is computed from the version the one before left.
    let p = w.occ("P").await;
    k.batch(
        &w.coord,
        vec![
            update(p, 1, &[("title", Value::Text("P2".into()))]),
            update(p, 2, &[("title", Value::Text("P3".into()))]),
        ],
    )
    .await
    .expect("successive versions in one unit of work");
    assert_eq!(
        code(
            k.batch(
                &w.coord,
                vec![
                    update(p, 3, &[("title", Value::Text("P4".into()))]),
                    update(p, 3, &[("title", Value::Text("P5".into()))])
                ]
            )
            .await
        ),
        "record.stale"
    );
    assert_eq!(
        (
            title(&w, p).await,
            version_of(&w.admin, "occurrences", p.0).await
        ),
        ("P3".into(), 3)
    );
    // Two writers read version 1 and save at the same time: one wins, the other is stale (the row lock makes the
    // second read the first one's version), and the winner's value stays.
    for round in 0..5 {
        let q = w.occ("Q").await;
        let (a, b) = tokio::join!(
            k.update(&w.coord, "occurrences", q, at_version(retitle("from a"), 1)),
            k.update(&w.tutor, "occurrences", q, at_version(retitle("from b"), 1)),
        );
        let stale = [&a, &b]
            .iter()
            .filter(|r| matches!(r, Err(PortError::Refused(x)) if x.code == "record.stale"))
            .count();
        assert_eq!(
            (a.is_ok() as u8 + b.is_ok() as u8, stale),
            (1, 1),
            "round {round}: {a:?} {b:?}"
        );
        let won = if a.is_ok() { "from a" } else { "from b" };
        assert_eq!(
            title(&w, q).await,
            won,
            "round {round}: the loser's write is lost, not the winner's"
        );
        assert_eq!(version_of(&w.admin, "occurrences", q.0).await, 2);
    }
    drop(k);
    w.db.drop_all(&[]).await;
}

/// Of a record read as facts a rule sees what the relation shows and nothing else, even if the load check let a rule
/// name more (here the rule is added after it).
#[tokio::test]
async fn a_rule_reads_only_the_facts_shown() {
    let Some(w) = world().await else {
        return;
    };
    w.admin.batch_execute(&format!(
        "INSERT INTO background_checks (tenant_id, id, person_id, site_id, document, issued_on, sworn, status) \
         VALUES ('{}', gen_random_uuid(), '{}', '{}', 'criminal_record', '2026-09-01', true, 'to_check')",
        w.t.id.0, w.t.tutors[0], w.t.org.sites[0][0]
    ))
    .await
    .unwrap();
    let mut m = without_conflicts(&[]).clone();
    let b = m
        .blueprints
        .iter_mut()
        .find(|b| b.entity == "occurrence")
        .unwrap();
    b.rules.push(manifest::RuleDecl {
        require:
            "related.provider_check.in_force == false && related.provider_check.status == null"
                .into(),
        when: None,
        refused: "occurrence.already_ended".into(),
        on_set: vec!["title".into()],
        also_on: Default::default(),
        settings: Default::default(),
    });
    let k = w.kernel(Box::leak(Box::new(m)), NOW);
    let occ = w.occ("A").await;
    let titled = Record::from([("title".to_string(), Value::Text("B".into()))]);
    let done = k
        .update(&w.coord, "occurrences", occ, at_version(titled, 1))
        .await;
    assert!(done.is_ok(), "A FACT NOT SHOWN: {done:?}");
    drop(k);
    w.db.drop_all(&[]).await;
}
