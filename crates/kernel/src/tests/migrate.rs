//! The migration runner of the `migrate` role and the version check behind `/readyz` (ADR 027).
use std::sync::Arc;

use kernel_api::Reason;
use uuid::Uuid;

use super::fixtures::NOW;
use super::harness::TestDb;
use crate::KernelError;
use crate::StaticDirectory;
use crate::migrate::{MIGRATIONS, MigrateReport, apply};

fn versioned() -> Vec<String> {
    MIGRATIONS[..MIGRATIONS.len() - 1]
        .iter()
        .map(|(n, _)| n.to_string())
        .collect()
}

fn behind(m: &str) -> KernelError {
    KernelError::Unavailable(Reason::new("ready.migrations_behind").with("migration", m))
}

#[tokio::test]
async fn a_second_run_applies_nothing_and_repeats_only_the_placement_upgrade() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let mut a = db.admin().await;
    let r = apply(&mut a).await.unwrap();
    let last = MIGRATIONS[MIGRATIONS.len() - 1].0.to_string();
    assert_eq!(
        r,
        MigrateReport {
            applied: vec![],
            repeated: vec![last]
        }
    );
    let n: i64 = a
        .query_one("SELECT count(*) FROM kernel_migrations", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(n, MIGRATIONS.len() as i64);
    db.drop_all(&[]).await;
}

#[tokio::test]
async fn a_changed_or_unknown_migration_stops_the_run() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let mut a = db.admin().await;
    let name = MIGRATIONS[2].0;
    a.execute(
        "UPDATE kernel_migrations SET checksum = 'edited' WHERE name = $1",
        &[&name],
    )
    .await
    .unwrap();
    let e = apply(&mut a).await;
    assert!(
        matches!(&e, Err(KernelError::Config(m)) if m.contains(&format!("migration {name} changed after it was applied"))),
        "an applied migration whose text changed must stop the run: {e:?}"
    );
    // Put it back; a migration this build does not know (a newer image's) is refused too.
    a.execute(
        "UPDATE kernel_migrations SET checksum = $2 WHERE name = $1",
        &[&name, &crate::migrate::checksum(MIGRATIONS[2].1)],
    )
    .await
    .unwrap();
    a.batch_execute(
        "INSERT INTO kernel_migrations (name, checksum) VALUES ('0099_from_a_newer_build.sql', 'x')",
    )
    .await
    .unwrap();
    let e = apply(&mut a).await;
    assert!(
        matches!(&e, Err(KernelError::Config(m)) if m.contains("0099_from_a_newer_build.sql, which this build does not know")),
        "a newer build's migration must stop the run: {e:?}"
    );
    db.drop_all(&[]).await;
}

/// A hole in the history: 0004 is missing from the ledger while 0005 is recorded. The run must stop before
/// applying anything, not apply 0004 on top of 0005.
#[tokio::test]
async fn a_pending_migration_below_the_newest_applied_one_stops_the_run() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let mut a = db.admin().await;
    let hole = MIGRATIONS[3].0;
    let newest = MIGRATIONS[MIGRATIONS.len() - 2].0;
    a.execute("DELETE FROM kernel_migrations WHERE name = $1", &[&hole])
        .await
        .unwrap();
    let e = apply(&mut a).await;
    assert!(
        matches!(&e, Err(KernelError::Config(m))
            if m.contains(&format!("migration {hole} is pending but the later {newest} is already applied"))),
        "a migration below the newest applied one must stop the run: {e:?}"
    );
    let n: i64 = a
        .query_one(
            "SELECT count(*) FROM kernel_migrations WHERE name = $1",
            &[&hole],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(n, 0, "the run applied {hole} out of order");
    db.drop_all(&[]).await;
}

/// Two pre-deploy jobs at once on an empty database: the advisory lock makes the second wait; it then finds the
/// work done. Each versioned migration runs exactly once and both succeed.
#[tokio::test]
async fn concurrent_runs_apply_each_migration_once() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let fresh = format!("{}_fresh", db.name);
    db.create_empty_database(&fresh).await;
    let mut runs = vec![];
    for _ in 0..3 {
        let mut c = db.admin_on(&fresh).await;
        runs.push(tokio::spawn(async move { apply(&mut c).await }));
    }
    let mut applied = vec![];
    for r in runs {
        let r = r.await.unwrap().expect("every concurrent run succeeds");
        applied.extend(r.applied);
    }
    applied.sort();
    assert_eq!(applied, versioned(), "each versioned migration ran once");
    db.drop_all(&[&fresh]).await;
}

#[tokio::test]
async fn ready_needs_every_migration_of_this_build_with_its_checksum() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let a = db.admin().await;
    let k = db.kernel(Arc::new(StaticDirectory::default()), NOW, 1, &[]);
    assert_eq!(k.ready().await, Ok(vec![]));

    // A newer build's record is fine (rolling deploy: old image on the new schema).
    a.batch_execute(
        "INSERT INTO kernel_migrations (name, checksum) VALUES ('0099_newer.sql', 'x')",
    )
    .await
    .unwrap();
    assert_eq!(k.ready().await, Ok(vec![]));

    // The repeatable placement upgrade only needs to have run.
    let last = MIGRATIONS[MIGRATIONS.len() - 1].0;
    a.execute(
        "UPDATE kernel_migrations SET checksum = 'older text' WHERE name = $1",
        &[&last],
    )
    .await
    .unwrap();
    assert_eq!(k.ready().await, Ok(vec![]));

    // A versioned migration with another text, or missing: not ready, and the answer names it.
    let m = MIGRATIONS[3].0;
    a.execute(
        "UPDATE kernel_migrations SET checksum = 'other' WHERE name = $1",
        &[&m],
    )
    .await
    .unwrap();
    assert_eq!(
        k.ready().await,
        Err(behind(m)),
        "not ready: a migration with another text"
    );
    a.execute("DELETE FROM kernel_migrations WHERE name = $1", &[&m])
        .await
        .unwrap();
    assert_eq!(
        k.ready().await,
        Err(behind(m)),
        "not ready: a migration with another text"
    );
    a.execute("DELETE FROM kernel_migrations WHERE name = $1", &[&last])
        .await
        .unwrap();
    a.execute(
        "INSERT INTO kernel_migrations (name, checksum) VALUES ($1, $2)",
        &[&m, &crate::migrate::checksum(MIGRATIONS[3].1)],
    )
    .await
    .unwrap();
    assert_eq!(
        k.ready().await,
        Err(behind(last)),
        "not ready: the placement upgrade never ran"
    );
    drop(k);
    db.drop_all(&[]).await;
}

/// An unmigrated dedicated database degrades readiness (the shared one gates it); the app role reads the record but cannot write it.
#[tokio::test]
async fn an_unmigrated_database_is_not_ready_and_the_app_role_only_reads_the_record() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let fresh = format!("{}_fresh", db.name);
    db.create_empty_database(&fresh).await;
    let k = db.kernel(
        Arc::new(StaticDirectory::default()),
        NOW,
        1,
        &[("dedicated", fresh.as_str())],
    );
    // Shared database ready: the instance is ready, and the dedicated one is reported as degraded.
    assert_eq!(
        k.ready().await,
        Ok(vec![(
            "dedicated".to_string(),
            match behind(MIGRATIONS[0].0) {
                KernelError::Unavailable(r) => r,
                _ => unreachable!(),
            }
        )])
    );

    let app = super::harness::connect(&db.app_url(&db.name).parse().unwrap()).await;
    let n: i64 = app
        .query_one("SELECT count(*) FROM kernel_migrations", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(n, MIGRATIONS.len() as i64);
    let e = app
        .execute(
            "INSERT INTO kernel_migrations (name, checksum) VALUES ($1, 'x')",
            &[&Uuid::new_v4().to_string()],
        )
        .await
        .unwrap_err();
    assert_eq!(
        e.code(),
        Some(&tokio_postgres::error::SqlState::INSUFFICIENT_PRIVILEGE)
    );
    drop(k);
    db.drop_all(&[&fresh]).await;
}

/// Readiness is gated on the shared database only: a dedicated database that does not answer leaves the instance
/// ready and is listed as degraded; the shared one not answering makes it unready.
#[tokio::test]
async fn a_dedicated_database_that_is_down_degrades_readiness_and_the_shared_one_gates_it() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let gone = format!("{}_never_created", db.name);
    let k = db.kernel(
        Arc::new(StaticDirectory::default()),
        NOW,
        1,
        &[("dedicated", gone.as_str())],
    );
    assert_eq!(
        k.ready().await,
        Ok(vec![(
            "dedicated".to_string(),
            Reason::new("ready.database_unreachable").with("database", "dedicated")
        )]),
        "a dedicated database that is down must not make the instance unready"
    );
    drop(k);

    // The shared database down: not ready.
    let cfg = crate::KernelConfig {
        shared_url: db.app_url(&gone),
        databases: Default::default(),
        pool_size: 1,
        placement_ttl: std::time::Duration::from_secs(60),
    };
    let k = crate::Kernel::new(
        cfg,
        crate::Catalog::builtin(),
        crate::AccessEngine::builtin().unwrap(),
        Arc::new(StaticDirectory::default()),
        Arc::new(crate::FixedClock(NOW)),
    )
    .unwrap();
    assert_eq!(
        k.ready().await,
        Err(KernelError::Unavailable(
            Reason::new("ready.database_unreachable").with("database", "shared")
        ))
    );
    drop(k);
    db.drop_all(&[]).await;
}

/// Lane P1: a placeholder migration never ships. The build script refuses one in a release build or a build of main
/// (CI), the `migrate` role refuses one at run time; each with a local-only override.
#[allow(dead_code)]
#[path = "../../build.rs"]
mod build_script;

#[test]
fn a_placeholder_migration_never_ships() {
    use crate::migrate::refuse_placeholders;
    let numbered = ["0001_a.sql", "0002_b.sql", "9999_placement_schemas.sql"];
    assert!(refuse_placeholders(&numbered, false).is_ok());
    let with_next = ["0001_a.sql", "NEXT_c.sql", "9999_placement_schemas.sql"];
    let e = refuse_placeholders(&with_next, false)
        .expect_err("the migrate role must refuse a placeholder migration");
    assert!(
        e.to_string()
            .contains("migration NEXT_c.sql is a placeholder"),
        "{e}"
    );
    assert!(
        refuse_placeholders(&with_next, true).is_ok(),
        "the local override"
    );
    // The build: a release build or a build of main refuses one; a branch's debug build (its CI, a local test) runs it.
    assert!(
        build_script::shipped("release", "", false).is_some(),
        "a release build must refuse a placeholder migration"
    );
    assert!(
        build_script::shipped("debug", "refs/heads/main", false).is_some(),
        "a build of main must refuse a placeholder migration"
    );
    for (profile, git_ref) in [
        ("debug", ""),
        ("debug", "refs/tags/approved/x/0123"),
        ("debug", "refs/pull/1/merge"),
    ] {
        assert_eq!(
            build_script::shipped(profile, git_ref, false),
            None,
            "{profile} {git_ref}"
        );
    }
    assert_eq!(
        build_script::shipped("release", "refs/heads/main", true),
        None,
        "the local override"
    );
}

/// ADR 048: the row of an agency made before keeps everything but its first administrator's email, for every agency;
/// a second run changes nothing.
#[tokio::test]
async fn the_audit_migration_takes_the_email_out_of_old_rows() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let a = db.admin().await;
    let sql = MIGRATIONS
        .iter()
        .find(|(n, _)| n.contains("audit_names_nobody"))
        .expect("the audit migration")
        .1;
    for _ in 0..2 {
        let t = Uuid::new_v4();
        a.execute("INSERT INTO tenants (id, name) VALUES ($1, 'old')", &[&t])
            .await
            .unwrap();
        a.execute(
            "INSERT INTO audit_log (id, tenant_id, by_operator, actor_id, actor_email, action, object, to_value, \
             reason, reason_generated) VALUES ($1, $1, true, $1, 'op@example.test', 'tenant.create', 'tenant', \
             '{\"name\": \"old\", \"admin_email\": \"first@example.test\"}', 'signed', false)",
            &[&t],
        )
        .await
        .unwrap();
    }
    // Row-level security holds for who runs it, as for the owner of a hosted database: a superuser would pass it.
    a.batch_execute("GRANT SELECT, UPDATE ON audit_log TO kernel_app")
        .await
        .unwrap();
    for _ in 0..2 {
        let as_app = format!("BEGIN; SET LOCAL ROLE kernel_app; {sql}; COMMIT");
        a.batch_execute(&as_app).await.unwrap();
        let rows = a
            .query("SELECT to_value, reason FROM audit_log", &[])
            .await
            .unwrap();
        assert_eq!(rows.len(), 2);
        for r in rows {
            assert_eq!(
                (r.get::<_, serde_json::Value>(0), r.get::<_, &str>(1)),
                (serde_json::json!({ "name": "old" }), "signed"),
                "AN OLD AUDIT ROW STILL HOLDS AN EMAIL"
            );
        }
    }
}

/// ADR 048: the words typed for an assisted look go from the rows of `assisted.ask`, for every agency. Nothing else of
/// a row changes, no row goes, and a second run changes nothing.
#[tokio::test]
async fn the_audit_migration_takes_the_typed_words_out_of_old_requests() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let a = db.admin().await;
    let sql = MIGRATIONS
        .iter()
        .find(|(n, _)| n.contains("audit_assist_words"))
        .expect("the audit migration")
        .1;
    for _ in 0..2 {
        let t = Uuid::new_v4();
        a.execute("INSERT INTO tenants (id, name) VALUES ($1, 'old')", &[&t])
            .await
            .unwrap();
        for (action, reason, generated) in [
            ("assisted.ask", "Lea Example cannot find her lesson", false),
            ("assisted.ask", "Changed: assisted-access/1", true),
            ("settings.put", "typed for a setting", false),
        ] {
            a.execute(
                "INSERT INTO audit_log (id, tenant_id, by_operator, actor_id, action, object, to_value, reason, \
                 reason_generated) VALUES ($1, $2, false, $2, $3, 'o', '{\"minutes\": 15}', $4, $5)",
                &[&Uuid::new_v4(), &t, &action, &reason, &generated],
            )
            .await
            .unwrap();
        }
    }
    let rows = async |what: &str| {
        let q = format!("SELECT ({what})::text FROM audit_log l ORDER BY id");
        let rows = a.query(&q, &[]).await.unwrap();
        rows.iter()
            .map(|r| r.get::<_, String>(0))
            .collect::<Vec<_>>()
    };
    let rest = "to_jsonb(l) - 'reason'";
    let before = rows(rest).await;
    // Row-level security holds for who runs it, as for the owner of a hosted database: a superuser would pass it.
    a.batch_execute("GRANT SELECT, UPDATE ON audit_log TO kernel_app")
        .await
        .unwrap();
    for _ in 0..2 {
        let as_app = format!("BEGIN; SET LOCAL ROLE kernel_app; {sql}; COMMIT");
        a.batch_execute(&as_app).await.unwrap();
        let said = rows("action || ': ' || reason").await;
        let n = |x: &str| said.iter().filter(|r| *r == x).count();
        assert_eq!(
            n("settings.put: typed for a setting"),
            2,
            "WHAT WAS TYPED FOR SOMETHING ELSE WENT TOO"
        );
        assert_eq!(
            (
                n(&format!(
                    "assisted.ask: {}",
                    crate::platform::audit::FORGOTTEN
                )),
                n("assisted.ask: Changed: assisted-access/1")
            ),
            (2, 2),
            "THE LOG KEEPS THE WORDS TYPED FOR A LOOK"
        );
        assert_eq!(
            rows(rest).await,
            before,
            "MORE THAN THE WORDS OF A ROW CHANGED"
        );
    }
}

/// G11: a database that already holds online occurrences keeps their links in `data.video`, readable by every viewer.
/// The occurrence-rooms migration moves each link to its room record and takes `video` out of `data`, in the shared
/// tables and in an own-schema placement alike; a second run changes nothing.
#[tokio::test]
async fn the_room_migration_moves_old_links_out_of_the_occurrence() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let a = db.admin().await;
    let sql = MIGRATIONS
        .iter()
        .find(|(n, _)| n.contains("occurrence_rooms"))
        .expect("the occurrence-rooms migration")
        .1;
    let shared = Uuid::new_v4();
    let placed = Uuid::new_v4();
    let schema = format!("p_{}", placed.simple());
    a.execute(
        "INSERT INTO tenants (id, name) VALUES ($1, 'shared')",
        &[&shared],
    )
    .await
    .unwrap();
    a.execute(
        "INSERT INTO tenants (id, name, placement, schema_name) VALUES ($1, 'placed', 'own_schema', $2)",
        &[&placed, &schema],
    )
    .await
    .unwrap();
    a.execute("SELECT kernel_create_tenant_schema($1)", &[&schema])
        .await
        .unwrap();
    let plant = |s: &str| {
        format!(
            "INSERT INTO {s}.occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title, starts_at, \
             ends_at, data) VALUES ($1, $2, $3, $3, $3, 'planned', 'old', now(), now(), $4)"
        )
    };
    let (o_shared, o_placed, o_none) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let video = |room: &str| serde_json::json!({ "video": { "room_id": room, "join_url": format!("https://video.example.test/{room}") }, "cancel_requested": false });
    for (s, t, o, data) in [
        ("public", shared, o_shared, video("r-shared")),
        (schema.as_str(), placed, o_placed, video("r-placed")),
        ("public", shared, o_none, serde_json::json!({})),
    ] {
        a.execute(&plant(s), &[&t, &o, &Uuid::new_v4(), &data])
            .await
            .unwrap();
    }
    for run in 0..2 {
        a.batch_execute(sql).await.unwrap();
        for (s, o, room) in [
            ("public", o_shared, "r-shared"),
            (schema.as_str(), o_placed, "r-placed"),
        ] {
            let rows = a
                .query(
                    &format!("SELECT room_id, join_url FROM {s}.occurrence_rooms WHERE occurrence_id = $1"),
                    &[&o],
                )
                .await
                .unwrap();
            assert_eq!(
                rows.len(),
                1,
                "run {run}: the old link has no room record in {s}"
            );
            assert_eq!(rows[0].get::<_, String>(0), room);
            assert_eq!(
                rows[0].get::<_, String>(1),
                format!("https://video.example.test/{room}")
            );
            let data: serde_json::Value = a
                .query_one(
                    &format!("SELECT data FROM {s}.occurrences WHERE id = $1"),
                    &[&o],
                )
                .await
                .unwrap()
                .get(0);
            assert_eq!(
                data,
                serde_json::json!({ "cancel_requested": false }),
                "run {run}: the old link stays in the occurrence's data in {s}"
            );
        }
        let none: i64 = a
            .query_one(
                "SELECT count(*) FROM occurrence_rooms WHERE occurrence_id = $1",
                &[&o_none],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(none, 0, "an occurrence without a link gets a room");
    }
    db.drop_all(&[]).await;
}
