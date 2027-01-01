//! Command inputs, guards, related-record reads, field locks, `set` and dry-run through the real kernel path
//! (planning step 3a). Every refusal test first passes the same command on the same data with the rule satisfied
//! (a check that cannot fail does not count, GQ1), and every refusal is checked to have written nothing.
use std::sync::Arc;

use kernel_api::{
    ActorId, PortError, Record, RecordId, Records, RequestCtx, TenantId, Value, Write,
};
use manifest::{Manifest, Sources};
use tokio_postgres::Client;
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::{Kernel, PrincipalInfo, StaticDirectory};

pub(super) const OCC: &str = "packs/tutoring/blueprints/occurrence.yaml";

/// The tutoring pack with text replacements (same tables, so the generated migration still applies).
/// The occurrence's overlap rule (step 4). Tests about other rules whose fixtures book one tutor and child several
/// times at once load the pack without it ([`without_conflicts`]); `server/tests/conflicts.rs` tests the rule.
const CONFLICTS: &str = "conflicts:\n  starts: starts_at\n  ends: ends_at\n  over: [classroom_id, provider_id, beneficiary_id]\n  ignore_states: [cancelled, archived]\n  refused: occurrence.conflict\n  group: parent_id\n  group_shares: [classroom_id]\n  roster: { entity: participation, by: occurrence_id, party: party_id, field: role, values: [organiser], with: [provider_id, substitute_id], ignore_states: [removed] }\n";

/// `pack_with(edits)` without the occurrence's overlap rule.
pub(super) fn without_conflicts(edits: &[(&str, &str, &str)]) -> &'static Manifest {
    let mut all = edits.to_vec();
    all.push((OCC, CONFLICTS, ""));
    pack_with(&all)
}

pub(super) fn pack_with(edits: &[(&str, &str, &str)]) -> &'static Manifest {
    pack_of(shipped(), edits)
}

/// The files of the pack, by path.
fn shipped() -> Vec<(String, String)> {
    let files = manifest::tutoring_sources().files;
    let own = files.iter().map(|(p, t)| (p.to_string(), t.to_string()));
    own.collect()
}

/// The same without its message files (`messaging.d/`), and the audiences and countings only they use: for tests of the
/// engine, which count every job and message, so that a message the pack gains is none of theirs.
pub(super) fn without_message_files() -> Vec<(String, String)> {
    let mut files = shipped();
    files.retain(|(p, _)| !p.starts_with("packs/tutoring/messaging.d/"));
    for (path, text) in &mut files {
        match path.as_str() {
            "packs/tutoring/messaging.yaml" => drop_block(text, "audiences:"),
            "packs/tutoring/automations.yaml" => drop_block(text, "counting:"),
            _ => {}
        }
    }
    files
}

/// Takes the top-level `key` and its indented lines out of `text`, where it has them.
fn drop_block(text: &mut String, key: &str) {
    let mut inside = false;
    let kept = text.split_inclusive('\n').filter(|l| {
        let own = l.trim_end().is_empty() || l.starts_with(' ');
        inside = l.trim_end() == key || (inside && own);
        !inside
    });
    *text = kept.collect();
}

pub(super) fn pack_of(
    mut owned: Vec<(String, String)>,
    edits: &[(&str, &str, &str)],
) -> &'static Manifest {
    for (path, from, to) in edits {
        let f = owned.iter_mut().find(|(p, _)| p == path).expect("file");
        assert!(f.1.contains(from), "{path} does not contain {from:?}");
        if to.starts_with("form_rules:\n") {
            f.1 = manifest::form_rules::without_rules(&f.1);
        }
        f.1 = f.1.replacen(from, to, 1);
        if path.contains("/blueprints/") {
            f.1 = manifest::erase::decided(&f.1);
        }
    }
    // Without the rule nothing says when a session is, so such a pack has no calendar (ADR 049).
    if edits.iter().any(|(_, from, _)| *from == CONFLICTS) {
        owned.retain(|(p, _)| p != "packs/tutoring/calendar.yaml");
    }
    // A patch adding `locks` to a blueprint that declares some (the occurrence's provider lock) adds to its list.
    for (_, text) in &mut owned {
        *text = merge_locks(text);
    }
    let m = Manifest::from_sources(&Sources {
        files: owned
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .unwrap_or_else(|e| panic!("patched pack: {e}"));
    Box::leak(Box::new(m))
}

/// One top-level `locks:` list: the items of every later `locks:` block (its indented lines) join the first.
/// Relied on by the patches that add occurrence locks: `commands::related_pack`, `flags_followups::with_locks`,
/// `refusals::every_guard_lock_and_rule_refusal_is_answered_at_once`, `row_flags::a_lock_over_hidden_records_tells_nothing_about_them`.
fn merge_locks(text: &str) -> String {
    let mut out: Vec<&str> = vec![];
    let mut extra: Vec<&str> = vec![];
    let (mut seen, mut moving) = (false, false);
    for line in text.lines() {
        if line == "locks:" {
            moving = seen;
            seen = true;
            if moving {
                continue;
            }
        } else if moving && !line.starts_with(' ') {
            moving = false;
        }
        if moving {
            extra.push(line);
        } else {
            out.push(line);
        }
    }
    if extra.is_empty() {
        return text.to_string();
    }
    let at = out
        .iter()
        .position(|l| *l == "locks:")
        .expect("the first list")
        + 1;
    out.splice(at..at, extra);
    out.join("\n") + "\n"
}

pub(super) struct World {
    pub(super) db: TestDb,
    pub(super) admin: Client,
    pub(super) t: TenantFx,
    pub(super) coord: RequestCtx,
    pub(super) tutor: RequestCtx,
    pub(super) dir: Arc<StaticDirectory>,
}

pub(super) async fn world() -> Option<World> {
    let db = TestDb::new().await?;
    let admin = db.admin().await;
    let t = seed_tenant(&admin, "public").await;
    add_tenant(&admin, t.id.0, "shared", None, None).await;
    let (c, tutor) = (Uuid::new_v4(), t.tutors[0]);
    let dir = Arc::new(StaticDirectory::default());
    dir.insert(
        t.id,
        ActorId(c),
        PrincipalInfo::single("coordinator", vec![t.org.net], vec![]),
    );
    dir.insert(
        t.id,
        ActorId(tutor),
        PrincipalInfo {
            roles: vec!["tutor".into()],
            ..Default::default()
        },
    );
    Some(World {
        coord: ctx(t.id, c),
        tutor: ctx(t.id, tutor),
        db,
        admin,
        t,
        dir,
    })
}

impl World {
    pub(super) fn kernel(&self, m: &'static Manifest, now: i64) -> Kernel {
        self.db.kernel_for(self.dir.clone(), now, m)
    }
    /// A planned occurrence one hour after `NOW`, delivered by the world's tutor.
    pub(super) async fn occ(&self, title: &str) -> RecordId {
        let id = insert_occ(
            &self.admin,
            "public",
            self.t.id,
            &Occ {
                site: self.t.org.sites[0][0],
                provider: self.t.tutors[0],
                beneficiary: self.t.children[0],
                substitute: None,
                status: "planned",
                starts_at: NOW + 3600,
            },
        )
        .await;
        self.admin
            .execute(
                "UPDATE occurrences SET title = $2 WHERE id = $1",
                &[&id, &title],
            )
            .await
            .unwrap();
        RecordId(id)
    }
    pub(super) async fn report(&self, occ: RecordId, author: Uuid, status: &str) -> Uuid {
        let id = Uuid::new_v4();
        self.admin
            .execute(
                "INSERT INTO reports (tenant_id, id, occurrence_id, site_id, author_id, beneficiary_id, status)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)",
                &[&self.t.id.0, &id, &occ.0, &self.t.org.sites[0][0], &author, &self.t.children[0], &status],
            )
            .await
            .unwrap();
        id
    }
    async fn joined(&self, occ: RecordId, party: Uuid, role: &str) {
        self.admin
            .execute(
                "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, joined_at)
                 VALUES ($1, $2, $3, $4, $5, $6, now())",
                &[&self.t.id.0, &Uuid::new_v4(), &occ.0, &self.t.org.sites[0][0], &party, &role],
            )
            .await
            .unwrap();
    }
    pub(super) async fn status(&self, id: RecordId) -> (String, i64) {
        let r = self
            .admin
            .query_one(
                "SELECT status, (SELECT count(*) FROM trail WHERE record_id = $1) FROM occurrences WHERE id = $1",
                &[&id.0],
            )
            .await
            .unwrap();
        (r.get(0), r.get(1))
    }
}

pub(super) fn inputs(pairs: &[(&str, &str)]) -> Record {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), Value::Text(v.to_string())))
        .collect()
}

fn cancel(id: RecordId, i: Record) -> Write {
    Write::Command {
        entity: "occurrences".into(),
        id,
        command: "cancel".into(),
        inputs: i,
        fields: Record::new(),
    }
}

pub(super) fn code(r: Result<impl std::fmt::Debug, PortError>) -> String {
    match r {
        Err(PortError::Invalid(r)) | Err(PortError::Refused(r)) => r.code,
        other => format!("{other:?}"),
    }
}

#[tokio::test]
async fn cancel_needs_its_declared_inputs_and_guard() {
    let Some(w) = world().await else {
        return;
    };
    let m = manifest::tutoring();
    let k = w.kernel(m, NOW);
    let id = w.occ("Maths").await;
    let run = |i: Record| k.command(&w.coord, "occurrences", id, "cancel", i, Record::new());
    assert_eq!(code(run(Record::new()).await), "command.input_required");
    assert_eq!(
        code(run(inputs(&[("reason", "site_closed"), ("why", "x")])).await),
        "command.input_unknown"
    );
    assert_eq!(
        code(run(inputs(&[("reason", "other")])).await),
        "command.input_required"
    );
    assert_eq!(
        code(run(inputs(&[("reason", "weather")])).await),
        "field.not_an_option"
    );
    assert_eq!(
        w.status(id).await,
        ("planned".into(), 0),
        "refused inputs wrote nothing"
    );

    // The guard: once the end has passed (the end-of-session timer has not run yet), cancel is refused.
    let late = w.kernel(m, NOW + 2 * 3600);
    let r = late
        .command(
            &w.coord,
            "occurrences",
            id,
            "cancel",
            inputs(&[("reason", "site_closed")]),
            Record::new(),
        )
        .await;
    assert_eq!(code(r), "occurrence.already_ended");
    assert_eq!(
        w.status(id).await,
        ("planned".into(), 0),
        "a refused guard wrote nothing"
    );

    // The same command before the end passes: status, the declared `set` field and the inputs in the trail.
    let rec = run(inputs(&[("reason", "other"), ("detail", "flooded room")]))
        .await
        .expect("cancel with a reason and a detail");
    assert_eq!(rec["status"], Value::Text("cancelled".into()));
    assert_eq!(rec["overridden"], Value::Bool(true));
    let trail = w
        .admin
        .query_one(
            "SELECT action, inputs FROM trail WHERE record_id = $1",
            &[&id.0],
        )
        .await
        .unwrap();
    assert_eq!(trail.get::<_, String>(0), "cancel");
    assert_eq!(
        trail.get::<_, serde_json::Value>(1),
        serde_json::json!({ "reason": "other", "detail": "flooded room" })
    );
    drop((k, late));
    w.db.drop_all(&[]).await;
}

#[tokio::test]
async fn dry_run_checks_everything_and_writes_nothing() {
    let Some(w) = world().await else {
        return;
    };
    let k = w.kernel(manifest::tutoring(), NOW);
    let id = w.occ("Maths").await;
    let ok = inputs(&[("reason", "provider_unavailable")]);
    let out = k
        .dry_run(&w.coord, vec![cancel(id, ok.clone())])
        .await
        .expect("dry run");
    assert_eq!(out[0]["status"], Value::Text("cancelled".into()));
    assert_eq!(
        w.status(id).await,
        ("planned".into(), 0),
        "a dry run writes nothing, trail included"
    );
    // The same refusals as the real command: inputs, and access (the tutor delivers another occurrence only).
    assert_eq!(
        code(k.dry_run(&w.coord, vec![cancel(id, Record::new())]).await),
        "command.input_required"
    );
    let other = RequestCtx::user(w.t.id, ActorId(Uuid::new_v4()));
    w.dir.insert(
        w.t.id,
        other.actor,
        PrincipalInfo {
            roles: vec!["tutor".into()],
            ..Default::default()
        },
    );
    assert_eq!(
        k.dry_run(&other, vec![cancel(id, ok.clone())]).await,
        Err(PortError::NotFound)
    );
    // A real run of the same write then succeeds once.
    k.batch(&w.coord, vec![cancel(id, ok)])
        .await
        .expect("real run");
    assert_eq!(w.status(id).await, ("cancelled".into(), 1));
    drop(k);
    w.db.drop_all(&[]).await;
}

#[tokio::test]
async fn signed_report_is_locked_for_every_writer_and_sign_sets_its_stamp() {
    let Some(w) = world().await else {
        return;
    };
    let k = w.kernel(manifest::tutoring(), NOW);
    let occ = w.occ("Maths").await;
    let rid = RecordId(w.report(occ, w.t.tutors[0], "draft").await);
    let body = || {
        Record::from([(
            "body".to_string(),
            Value::Json(serde_json::json!({"note": "x"})),
        )])
    };
    // Draft: the coordinator may write the body; the author signs, and the kernel stamps `signed_at`.
    k.update(&w.coord, "reports", rid, at_version(body(), 1))
        .await
        .expect("draft is open");
    let signed = k
        .command(
            &w.tutor,
            "reports",
            rid,
            "sign",
            Record::new(),
            Record::new(),
        )
        .await
        .expect("sign");
    assert_eq!(
        signed["signed_at"],
        Value::Time(chrono::DateTime::from_timestamp(NOW, 0).unwrap())
    );
    // Signed: the same write is refused by the lock (409, the state), before the access rules (403).
    let r = k
        .update(
            &w.coord,
            "reports",
            rid,
            at_version(
                Record::from([("body".to_string(), Value::Json(serde_json::json!({})))]),
                version_of(&w.admin, "reports", rid.0).await,
            ),
        )
        .await;
    match r {
        Err(PortError::Refused(r)) => {
            assert_eq!(r.code, "field.locked");
            assert_eq!(r.params["field"], "body");
        }
        other => panic!("expected field.locked, got {other:?}"),
    }
    // A module cannot pass a field the command sets itself.
    let r2 = w
        .report(w.occ("Physics").await, w.t.tutors[0], "draft")
        .await;
    let stamp = Record::from([("signed_at".to_string(), Value::Null)]);
    assert_eq!(
        code(
            k.command(
                &w.tutor,
                "reports",
                RecordId(r2),
                "sign",
                Record::new(),
                stamp
            )
            .await
        ),
        "field.kernel_owned"
    );
    drop(k);
    w.db.drop_all(&[]).await;
}

/// Guards over related records (a to-one and a many relation), and a lock on the command path, declared in a
/// patched pack: the kernel code is the same for any pack.
fn related_pack(max: Option<i64>) -> &'static Manifest {
    let mut edits = vec![
        (
            OCC,
            "\nrelations:\n",
            "\nlocks:\n  - { when: \"record.title == 'frozen'\", refused: occurrence.already_ended }\nrelations:\n  report: { entity: report, on: id, to: occurrence_id }\n  parts: { entity: participation, on: id, to: occurrence_id, many: true }\n",
        ),
        (
            OCC,
            "      - { require: \"now < record.ends_at\", refused: occurrence.already_ended }",
            "      - { require: \"now < record.ends_at\", refused: occurrence.already_ended }\n      - { require: \"related.report == null || related.report.status != 'signed'\", refused: report.already_signed }\n      - { require: \"!related.parts.exists(p, p.role == 'beneficiary' && p.joined_at != null)\", refused: occurrence.already_ended }",
        ),
    ];
    // A pack overlay value for the read limit (the key allows the pack scope).
    let cfg = max.map(|n| format!("occurrence.late_alert_minutes: 5\n  command.related_max: {n}"));
    if let Some(c) = &cfg {
        edits.push((
            "packs/tutoring/config.yaml",
            "occurrence.late_alert_minutes: 5",
            c.as_str(),
        ));
    }
    pack_with(&edits)
}

#[tokio::test]
async fn guards_read_related_records_under_the_callers_access() {
    let Some(w) = world().await else {
        return;
    };
    let k = w.kernel(related_pack(None), NOW);
    let why = || inputs(&[("reason", "site_closed")]);
    let run = |c: RequestCtx, id: RecordId| {
        let k = &k;
        async move {
            k.command(&c, "occurrences", id, "cancel", why(), Record::new())
                .await
        }
    };
    // To-one: a draft report lets the cancel through, a signed one refuses it.
    let a = w.occ("A").await;
    w.report(a, w.t.tutors[0], "draft").await;
    run(w.coord, a).await.expect("draft report: cancel passes");
    let b = w.occ("B").await;
    w.report(b, w.t.tutors[0], "signed").await;
    assert_eq!(code(run(w.coord, b).await), "report.already_signed");
    assert_eq!(w.status(b).await, ("planned".into(), 0));
    // Many: a provider who joined does not block, a beneficiary who joined does.
    let c = w.occ("C").await;
    w.joined(c, w.t.tutors[0], "provider").await;
    run(w.coord, c).await.expect("only the provider joined");
    let d = w.occ("D").await;
    w.joined(d, w.t.children[0], "beneficiary").await;
    assert_eq!(code(run(w.coord, d).await), "occurrence.already_ended");
    // Same access as the caller: the tutor delivers E, whose report another tutor wrote (hidden from them).
    // The rule cannot be judged on a partial picture: 403, nothing written. Their own report lets it through.
    let e = w.occ("E").await;
    w.report(e, w.t.tutors[1], "draft").await;
    assert_eq!(run(w.tutor, e).await, Err(PortError::Forbidden));
    assert_eq!(w.status(e).await, ("planned".into(), 0));
    let f = w.occ("F").await;
    w.report(f, w.t.tutors[0], "draft").await;
    run(w.tutor, f).await.expect("own report is visible");
    // A lock with no field list covers the command's own state change, and plain updates.
    let g = w.occ("frozen").await;
    assert_eq!(code(run(w.coord, g).await), "occurrence.already_ended");
    let retitle = Record::from([("title".to_string(), Value::Text("thawed".into()))]);
    assert_eq!(
        code(
            k.update(&w.coord, "occurrences", g, at_version(retitle, 1))
                .await
        ),
        "occurrence.already_ended"
    );
    assert_eq!(w.status(g).await, ("planned".into(), 0));

    // A many relation over the declared read limit refuses rather than judging part of the rows.
    let k1 = w.kernel(related_pack(Some(1)), NOW);
    let h = w.occ("H").await;
    w.joined(h, w.t.tutors[0], "provider").await;
    k1.command(&w.coord, "occurrences", h, "cancel", why(), Record::new())
        .await
        .expect("one row is within the limit");
    let i = w.occ("I").await;
    w.joined(i, w.t.tutors[0], "provider").await;
    w.joined(i, w.t.tutors[2], "provider").await;
    assert_eq!(
        code(
            k1.command(&w.coord, "occurrences", i, "cancel", why(), Record::new())
                .await
        ),
        "command.related_too_many"
    );
    drop((k, k1));
    w.db.drop_all(&[]).await;
}

#[tokio::test]
async fn refusals_follow_the_declared_order() {
    let Some(w) = world().await else {
        return;
    };
    let k = w.kernel(manifest::tutoring(), NOW);
    let id = w.occ("Maths").await;
    // Malformed inputs need no record (422) even for a caller who cannot see it; a well-formed command on an
    // invisible record is 404, never a guard or lock answer that would reveal its state.
    let stranger = RequestCtx::user(TenantId(w.t.id.0), ActorId(Uuid::new_v4()));
    w.dir.insert(
        w.t.id,
        stranger.actor,
        PrincipalInfo {
            roles: vec!["tutor".into()],
            ..Default::default()
        },
    );
    let late = w.kernel(manifest::tutoring(), NOW + 2 * 3600);
    assert_eq!(
        code(
            late.command(
                &stranger,
                "occurrences",
                id,
                "cancel",
                Record::new(),
                Record::new()
            )
            .await
        ),
        "command.input_required"
    );
    assert_eq!(
        late.command(
            &stranger,
            "occurrences",
            id,
            "cancel",
            inputs(&[("reason", "other"), ("detail", "x")]),
            Record::new()
        )
        .await,
        Err(PortError::NotFound)
    );
    drop((k, late));
    w.db.drop_all(&[]).await;
}

fn sign(id: RecordId, fields: Record) -> Write {
    Write::Command {
        entity: "reports".into(),
        id,
        command: "sign".into(),
        inputs: Record::new(),
        fields,
    }
}

/// Sessions of this test's database waiting on a row lock.
async fn lock_waiters(admin: &Client) -> i64 {
    admin
        .query_one(
            "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock'",
            &[],
        )
        .await
        .unwrap()
        .get(0)
}

/// Waits until `n` sessions wait on a lock, or `stop()` holds; false on timeout or stop.
pub(super) async fn until_waiters(admin: &Client, n: i64, stop: impl Fn() -> bool) -> bool {
    for _ in 0..200 {
        if stop() {
            return false;
        }
        if lock_waiters(admin).await >= n {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    false
}

/// A second connection holding `occurrences` row `id` FOR UPDATE until it commits: a barrier that pauses a unit
/// of work which writes that row, after its earlier writes and before its commit.
async fn hold_row(w: &World, id: RecordId) -> Client {
    let c = w.db.admin().await;
    c.batch_execute("BEGIN").await.unwrap();
    c.query(
        "SELECT 1 FROM occurrences WHERE id = $1 FOR UPDATE",
        &[&id.0],
    )
    .await
    .unwrap();
    c
}

/// A retitle of a record not written since it was seeded (version 1).
fn retitle(id: RecordId, title: &str) -> Write {
    Write::Update {
        entity: "occurrences".into(),
        id,
        fields: at_version(
            Record::from([("title".to_string(), Value::Text(title.into()))]),
            1,
        ),
    }
}

/// S22: a related record a guard read stays share-locked until the command commits. Session A cancels an
/// occurrence (guard: its report is not signed) and pauses before commit; session B signs that report meanwhile.
/// B must wait for A, so the guard A checked still holds when A's write lands.
#[tokio::test]
async fn related_rows_stay_share_locked_until_commit() {
    let Some(w) = world().await else {
        return;
    };
    let k = w.kernel(related_pack(None), NOW);
    let (occ, pause) = (w.occ("A").await, w.occ("pause").await);
    let rid = RecordId(w.report(occ, w.t.tutors[0], "draft").await);
    let gate = hold_row(&w, pause).await;
    let order = std::sync::Mutex::new(vec![]);
    let (a_done, b_done) = (
        std::sync::atomic::AtomicBool::new(false),
        std::sync::atomic::AtomicBool::new(false),
    );
    let done = |f: &std::sync::atomic::AtomicBool| f.load(std::sync::atomic::Ordering::SeqCst);
    let set =
        |f: &std::sync::atomic::AtomicBool| f.store(true, std::sync::atomic::Ordering::SeqCst);
    let a = async {
        let r = k
            .batch(
                &w.coord,
                vec![
                    cancel(occ, inputs(&[("reason", "site_closed")])),
                    retitle(pause, "B"),
                ],
            )
            .await;
        order.lock().unwrap().push("cancel");
        set(&a_done);
        r
    };
    let b = async {
        assert!(
            until_waiters(&w.admin, 1, || done(&a_done)).await,
            "A did not pause on the barrier"
        );
        let r = k.batch(&w.tutor, vec![sign(rid, Record::new())]).await;
        order.lock().unwrap().push("sign");
        set(&b_done);
        r
    };
    let ctl = async {
        // A is paused before commit; B must queue behind A's share lock on the report, not pass it.
        assert!(until_waiters(&w.admin, 1, || false).await);
        let waited = until_waiters(&w.admin, 2, || done(&b_done)).await;
        gate.batch_execute("COMMIT").await.unwrap();
        waited
    };
    let (ra, rb, waited) = tokio::join!(a, b, ctl);
    ra.expect("cancel passes: the report was a draft");
    // The wait is checked first: without the share lock, B signs before A commits and the match below fails too,
    // with a message that does not name the missing lock.
    assert!(waited, "sign did not wait for the cancel's share lock");
    // B read the committed cancel: the report of a cancelled session is frozen (its lock, planning T5a).
    match rb {
        Err(kernel_api::PortError::Refused(r)) => {
            assert_eq!(r.code, "occurrence.cancelled", "{r:?}")
        }
        other => panic!("sign after the committed cancel: {other:?}"),
    }
    assert_eq!(*order.lock().unwrap(), ["cancel", "sign"]);
    assert_eq!(w.status(occ).await.0, "cancelled");
    drop(k);
    w.db.drop_all(&[]).await;
}

/// Rule R2: guards across entities in both directions. A holds an occurrence and then reads its report; B holds
/// the report and its lock reads the occurrence. Postgres aborts one (40P01); the kernel runs it again after the
/// winner, so each caller gets a result or a declared state refusal, never a 500.
#[tokio::test]
async fn cross_entity_guards_that_deadlock_are_retried() {
    let Some(w) = world().await else {
        return;
    };
    let both = pack_with(&[
        (
            OCC,
            "\nrelations:\n",
            "\nrelations:\n  report: { entity: report, on: id, to: occurrence_id }\n",
        ),
        (
            OCC,
            "      - { require: \"now < record.ends_at\", refused: occurrence.already_ended }",
            "      - { require: \"now < record.ends_at\", refused: occurrence.already_ended }\n      - { require: \"related.report == null || related.report.status != 'signed'\", refused: report.already_signed }",
        ),
        (
            "packs/tutoring/blueprints/report.yaml",
            "locks:\n",
            // The pack's report already relates to its occurrence.
            "locks:\n  - { when: \"related.occurrence.status == 'cancelled'\", refused: occurrence.already_ended }\n",
        ),
        // Without the report's cross-record rule: writing the occurrence would share-lock the report at once
        // (`check_dependents`), which orders the two writers and removes the deadlock this test needs.
        (
            "packs/tutoring/blueprints/report.yaml",
            "rules:\n  - require: \"related.occurrence.beneficiary_id == record.beneficiary_id && related.occurrence.site_id == record.site_id\"\n    refused: report.occurrence_mismatch\n",
            // The list keeps its other rules (the pair's, checked only when the report's own links are written).
            "rules:\n",
        ),
    ]);
    let k = w.kernel(both, NOW);
    let deadlocks = async || -> i64 {
        w.admin
            .query_one(
                "SELECT deadlocks FROM pg_stat_database WHERE datname = current_database()",
                &[],
            )
            .await
            .unwrap()
            .get(0)
    };
    let before = deadlocks().await;
    let (occ, pause) = (w.occ("A").await, w.occ("pause").await);
    let rid = RecordId(w.report(occ, w.t.tutors[0], "draft").await);
    let gate = hold_row(&w, pause).await;
    let body = Record::from([(
        "body".to_string(),
        Value::Json(serde_json::json!({"note": "x"})),
    )]);
    // A: lock the occurrence, pause, then cancel it (reads the report FOR SHARE).
    let a = k.batch(
        &w.coord,
        vec![
            retitle(occ, "A2"),
            retitle(pause, "B"),
            cancel(occ, inputs(&[("reason", "site_closed")])),
        ],
    );
    // B: lock the report, then its lock reads the occurrence FOR SHARE (waits on A).
    let b = async {
        assert!(
            until_waiters(&w.admin, 1, || false).await,
            "A did not pause"
        );
        k.update(&w.coord, "reports", rid, at_version(body.clone(), 1))
            .await
    };
    let ctl = async {
        assert!(
            until_waiters(&w.admin, 2, || false).await,
            "B did not wait on A"
        );
        gate.batch_execute("COMMIT").await.unwrap();
    };
    let (ra, rb, ()) = tokio::join!(a, b, ctl);
    // Whichever Postgres aborted ran again after the winner: A's cancel passes either way (the report stays a
    // draft); B's body update passes, or is refused by its declared lock when it ran after the cancel.
    ra.expect("cancel passes");
    match rb {
        Ok(_) => {}
        Err(PortError::Refused(r)) if r.code == "occurrence.already_ended" => {}
        other => panic!("body update: {other:?}"),
    }
    assert_eq!(w.status(occ).await.0, "cancelled");
    assert!(deadlocks().await > before, "the test did not deadlock");
    drop(k);
    w.db.drop_all(&[]).await;
}

/// S12: the `fields` of a command cannot rewrite the subject of any command of the entity (here `sign`'s
/// `author_id`, which would hand the signature to someone else), like a plain update cannot.
#[tokio::test]
async fn command_fields_cannot_rewrite_a_subject() {
    let Some(w) = world().await else {
        return;
    };
    // A second command on reports, open to the coordinator and without a subject of its own.
    // The module that provides reports lists its commands (gap 4): the new one too.
    let m = pack_with(&[
        (
            "packs/tutoring/blueprints/report.yaml",
            "commands:\n  sign:",
            "commands:\n  close:\n    label: command.report.sign\n    from: [draft]\n    to: signed\n    by: [user]\n    fields: [body]\n  sign:",
        ),
        (
            "packs/tutoring/modules/scheduling.yaml",
            "report.sign]",
            "report.sign, report.close]",
        ),
    ]);
    let k = w.kernel(m, NOW);
    let close = |id: Uuid, fields: Record| Write::Command {
        entity: "reports".into(),
        id: RecordId(id),
        command: "close".into(),
        inputs: Record::new(),
        fields,
    };
    let body = Record::from([(
        "body".to_string(),
        Value::Json(serde_json::json!({"note": "x"})),
    )]);
    let mine = w.report(w.occ("A").await, w.t.tutors[0], "draft").await;
    k.batch(&w.coord, vec![close(mine, at_version(body, 1))])
        .await
        .expect("close with ordinary fields passes");
    let other = Record::from([("author_id".to_string(), Value::Uuid(w.t.tutors[1]))]);
    let r2 = w.report(w.occ("B").await, w.t.tutors[0], "draft").await;
    assert_eq!(
        code(k.batch(&w.coord, vec![close(r2, other.clone())]).await),
        "field.immutable"
    );
    assert_eq!(
        code(k.batch(&w.tutor, vec![sign(RecordId(r2), other)]).await),
        "field.immutable"
    );
    let (status, author): (String, Uuid) = {
        let r = w
            .admin
            .query_one(
                "SELECT status, author_id FROM reports WHERE id = $1",
                &[&r2],
            )
            .await
            .unwrap();
        (r.get(0), r.get(1))
    };
    assert_eq!((status.as_str(), author), ("draft", w.t.tutors[0]));
    drop(k);
    w.db.drop_all(&[]).await;
}

/// A value a command writes through `set` is a write like any other: a reference it sets must point at a record
/// the caller may see (`check_refs` runs on the command's own fields too, not only the caller's).
#[tokio::test]
async fn set_values_pass_the_reference_check() {
    let Some(w) = world().await else {
        return;
    };
    let m = pack_with(&[(
        "packs/tutoring/blueprints/learner.yaml",
        "    fields: [group_id]",
        "    inputs:\n      - { name: group, type: uuid, required: true, label: field.learner.group }\n    set:\n      group_id: \"inputs.group\"",
    )]);
    let k = w.kernel(m, NOW);
    let site = w.t.org.sites[0][0];
    let (learner, cohort) = (Uuid::new_v4(), Uuid::new_v4());
    w.admin
        .execute(
            "INSERT INTO learners (tenant_id, id, site_id, first_name, last_name, level, status)
             VALUES ($1, $2, $3, 'Ada', 'Brook', 'high', 'active')",
            &[&w.t.id.0, &learner, &site],
        )
        .await
        .unwrap();
    w.admin
        .execute(
            "INSERT INTO cohorts (tenant_id, id, site_id, name) VALUES ($1, $2, $3, 'A')",
            &[&w.t.id.0, &cohort, &site],
        )
        .await
        .unwrap();
    let assign = |g: Uuid| {
        k.command(
            &w.coord,
            "learners",
            RecordId(learner),
            "assign_group",
            Record::from([("group".to_string(), Value::Uuid(g))]),
            Record::new(),
        )
    };
    let r = assign(cohort).await.expect("a visible group is set");
    assert_eq!(r["group_id"], Value::Uuid(cohort));
    match assign(Uuid::new_v4()).await {
        Err(PortError::Invalid(r)) => {
            assert_eq!(
                (r.code.as_str(), &r.params["field"]),
                ("field.ref_not_found", &serde_json::json!("group_id"))
            );
        }
        other => panic!("expected field.ref_not_found, got {other:?}"),
    }
    let g: Option<Uuid> = w
        .admin
        .query_one("SELECT group_id FROM learners WHERE id = $1", &[&learner])
        .await
        .unwrap()
        .get(0);
    assert_eq!(g, Some(cohort));
    drop(k);
    w.db.drop_all(&[]).await;
}

/// Cascades are one level deep (planning step 8): a cascaded write runs no cascade of its own. The tutoring pack
/// refuses a grandchild at write time (`occurrence.not_in_joint`), so the chain is set up in SQL: cancelling the top
/// cancels its child, never the child's child.
#[tokio::test]
async fn a_cascade_reaches_one_level_only() {
    let Some(w) = world().await else {
        return;
    };
    let k = w.kernel(manifest::tutoring(), NOW);
    let (top, mid, leaf) = (w.occ("Top").await, w.occ("Mid").await, w.occ("Leaf").await);
    for (sql, id, parent) in [
        (
            "UPDATE occurrences SET kind = 'joint' WHERE id = $1 AND $2::uuid IS NULL",
            top,
            None,
        ),
        (
            "UPDATE occurrences SET parent_id = $2 WHERE id = $1",
            mid,
            Some(top.0),
        ),
        (
            "UPDATE occurrences SET parent_id = $2 WHERE id = $1",
            leaf,
            Some(mid.0),
        ),
    ] {
        w.admin.execute(sql, &[&id.0, &parent]).await.unwrap();
    }
    k.command(
        &w.coord,
        "occurrences",
        top,
        "cancel",
        inputs(&[("reason", "site_closed")]),
        Record::new(),
    )
    .await
    .expect("the top is cancelled");
    assert_eq!(w.status(top).await.0, "cancelled");
    assert_eq!(w.status(mid).await.0, "cancelled", "its child follows");
    assert_eq!(
        w.status(leaf).await.0,
        "planned",
        "a cascade went more than one level deep"
    );
}

/// The cancel reasons with the session's own list per delivery mode (G66): the wiring that lands with the occurrence
/// blueprint (lane KD3): a key targeted by mode, its label, the pack's remote list and the reason's `choices`.
fn choices_pack() -> &'static Manifest {
    pack_with(&[
        (
            "packs/core/config-registry.yaml",
            "  - key: tenant.time_zone\n",
            "  - key: occurrence.cancel_reasons\n    owner: kernel\n    type: text_list\n    default: [provider_unavailable, beneficiary_unavailable, site_closed, other]\n    allowed: [provider_unavailable, beneficiary_unavailable, site_closed, other]\n    scopes: [platform, pack, tenant]\n    targets: [mode]\n    consumers: [kernel]\n    label: config.occurrence.cancel_reasons\n  - key: tenant.time_zone\n",
        ),
        (
            "packs/core/i18n/en.yaml",
            "config.occurrence.organiser_required_for:",
            "config.occurrence.cancel_reasons: \"Cancel reasons offered for a session\"\nconfig.occurrence.organiser_required_for:",
        ),
        (
            "packs/tutoring/config.yaml",
            "  test_api.roles: [test_admin]\n",
            "  test_api.roles: [test_admin]\ntargeted:\n  - { key: occurrence.cancel_reasons, applies_when: { mode: remote }, value: [provider_unavailable, beneficiary_unavailable, other] }\n",
        ),
        (
            OCC,
            "        options: [provider_unavailable, beneficiary_unavailable, site_closed, other]\n        label: input.occurrence.cancel.reason\n",
            "        options: [provider_unavailable, beneficiary_unavailable, site_closed, other]\n        label: input.occurrence.cancel.reason\n        choices: { setting: occurrence.cancel_reasons, dimension: mode, by: delivery_mode }\n",
        ),
    ])
}

fn not_an_option(r: Result<impl std::fmt::Debug, PortError>) -> (String, serde_json::Value) {
    match r {
        Err(PortError::Invalid(r)) => {
            (r.code, r.params.get("options").cloned().unwrap_or_default())
        }
        other => (format!("{other:?}"), serde_json::Value::Null),
    }
}

#[tokio::test]
async fn cancel_reasons_follow_the_sessions_mode_and_the_tenant_narrows_them() {
    let Some(w) = world().await else {
        return;
    };
    let k = w.kernel(choices_pack(), NOW);
    let (here, there) = (w.occ("In person").await, w.occ("Remote").await);
    w.admin
        .execute(
            "UPDATE occurrences SET delivery_mode = 'remote' WHERE id = $1",
            &[&there.0],
        )
        .await
        .unwrap();
    let dry = |id: RecordId, reason: &str| {
        k.dry_run(&w.coord, vec![cancel(id, inputs(&[("reason", reason)]))])
    };
    // The in-person list has the closed site; the remote one (the pack's targeted value) has not.
    dry(here, "site_closed")
        .await
        .expect("in person: a closed site");
    let (c, opts) = not_an_option(dry(there, "site_closed").await);
    assert_eq!(
        c, "field.not_an_option",
        "G66: a remote session refuses a reason of the in-person list"
    );
    assert_eq!(
        opts,
        serde_json::json!(["provider_unavailable", "beneficiary_unavailable", "other"])
    );
    // The real command is refused the same way and writes nothing; a reason of its list passes.
    let run = |id: RecordId, reason: &str| {
        k.command(
            &w.coord,
            "occurrences",
            id,
            "cancel",
            inputs(&[("reason", reason)]),
            Record::new(),
        )
    };
    assert_eq!(code(run(there, "site_closed").await), "field.not_an_option");
    assert_eq!(
        w.status(there).await,
        ("planned".into(), 0),
        "refused: nothing written"
    );
    dry(there, "provider_unavailable")
        .await
        .expect("remote: a reason of its list");
    // A tenant value narrows every mode's list, within the input's options; it never adds a reason.
    assert_eq!(
        code(
            k.set_tenant_setting(
                &w.coord,
                "occurrence.cancel_reasons",
                serde_json::json!(["weather"])
            )
            .await
        ),
        "config.bad_value"
    );
    // (The coordinator is no tenant-wide admin: the tenant's value is written as the settings write stores it.)
    w.admin
        .execute(
            "INSERT INTO config_values (tenant_id, id, key, value) VALUES ($1, $2, 'occurrence.cancel_reasons', $3)",
            &[&w.t.id.0, &Uuid::new_v4(), &serde_json::json!(["site_closed", "other"])],
        )
        .await
        .unwrap();
    let (c, opts) = not_an_option(dry(here, "provider_unavailable").await);
    assert_eq!(
        (c.as_str(), opts),
        (
            "field.not_an_option",
            serde_json::json!(["site_closed", "other"])
        )
    );
    let (c, opts) = not_an_option(dry(there, "site_closed").await);
    assert_eq!(
        (c.as_str(), opts),
        ("field.not_an_option", serde_json::json!(["other"])),
        "G66: a tenant list narrows the remote list, never adds to it"
    );
    // What the metadata serves for the form: the same lists, per mode.
    let reason = &choices_pack().blueprint("occurrence").unwrap().commands["cancel"].inputs[0];
    let served = k
        .choice_lists(&w.coord, reason, &["in_person".into(), "remote".into()])
        .await
        .unwrap();
    assert_eq!(
        serde_json::json!(served),
        serde_json::json!({ "in_person": ["site_closed", "other"], "remote": ["other"] }),
        "G66: the metadata serves the lists the command checks"
    );
    assert_eq!(
        code(run(there, "other").await),
        "command.input_required",
        "G66: the command refuses other without a detail, not only the form"
    );
    let rec = k
        .command(
            &w.coord,
            "occurrences",
            there,
            "cancel",
            inputs(&[("reason", "other"), ("detail", "no connection")]),
            Record::new(),
        )
        .await
        .expect("remote: other with a detail");
    assert_eq!(rec["status"], Value::Text("cancelled".into()));
    drop(k);
    w.db.drop_all(&[]).await;
}
