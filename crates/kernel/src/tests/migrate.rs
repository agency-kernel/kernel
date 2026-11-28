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
