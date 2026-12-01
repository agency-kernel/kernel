//! The migration runner of the `migrate` role (ADR 027) and the schema version the `api` role waits for
//! (`/readyz`).
//!
//! The owner runs [`migrate`]: under an advisory lock, each versioned migration not yet recorded in
//! `kernel_migrations` runs in its own transaction together with its record (name, SHA-256 of its text). A recorded
//! migration whose text changed, or a recorded name this build does not know (an older image migrating a newer
//! database), stops the run (GO2: applied migrations are immutable). The placement upgrade, last in the list, is
//! repeatable: it runs on every deploy and its record is refreshed.
//!
//! Every migration is frozen once it lands, 0002 included (it was generated from the blueprints before the first
//! deployed database). The blueprints' tenant schema is generated into `generated/tenant_tables.sql`, which is not a
//! migration: a schema change is a new migration numbered after the newest and below the placement upgrade
//! (`tests::migration_schema` checks the migrations give that schema, `tests::migration_lock` that a landed
//! migration's text never changes, before any deploy does).
//!
//! The app role only reads `kernel_migrations`: [`expected_version_in`] is ready when every migration of this build
//! is recorded with its checksum. Newer records are fine (expand → migrate → contract: during a rolling deploy the
//! old image runs on the new schema).
use std::collections::BTreeMap;

use kernel_api::Reason;
use sha2::{Digest, Sha256};
use tokio_postgres::{Client, NoTls};

use crate::{DbResult, KernelError};

/// The one migration list, applied in order by the owner: (file name, text). Every file of `migrations/` is here
/// and the placement upgrade is last (`migration_list_is_the_folder`, lesson msg-15). The placement upgrade is a
/// repeatable step: the runner runs it after every deploy, not once.
pub const MIGRATIONS: [(&str, &str); 17] = [
    (
        "0001_kernel.sql",
        include_str!("../migrations/0001_kernel.sql"),
    ),
    (
        "0002_tenant_tables.sql",
        include_str!("../migrations/0002_tenant_tables.sql"),
    ),
    (
        "0003_messaging.sql",
        include_str!("../migrations/0003_messaging.sql"),
    ),
    (
        "0004_automations.sql",
        include_str!("../migrations/0004_automations.sql"),
    ),
    (
        "0005_jobs_follow_ups.sql",
        include_str!("../migrations/0005_jobs_follow_ups.sql"),
    ),
    (
        "0006_bulk_jobs.sql",
        include_str!("../migrations/0006_bulk_jobs.sql"),
    ),
    (
        "0007_report_form.sql",
        include_str!("../migrations/0007_report_form.sql"),
    ),
    (
        "0008_session_feedback.sql",
        include_str!("../migrations/0008_session_feedback.sql"),
    ),
    (
        "0009_learner_person.sql",
        include_str!("../migrations/0009_learner_person.sql"),
    ),
    (
        "0010_participation_provider.sql",
        include_str!("../migrations/0010_participation_provider.sql"),
    ),
    (
        "0011_reference_data.sql",
        include_str!("../migrations/0011_reference_data.sql"),
    ),
    (
        "0012_individual_actor.sql",
        include_str!("../migrations/0012_individual_actor.sql"),
    ),
    (
        "0013_occurrence_details.sql",
        include_str!("../migrations/0013_occurrence_details.sql"),
    ),
    (
        "0014_people_profile.sql",
        include_str!("../migrations/0014_people_profile.sql"),
    ),
    (
        "0015_follow_up_data.sql",
        include_str!("../migrations/0015_follow_up_data.sql"),
    ),
    (
        "0016_report_pair.sql",
        include_str!("../migrations/0016_report_pair.sql"),
    ),
    (
        "9999_placement_schemas.sql",
        include_str!("../migrations/9999_placement_schemas.sql"),
    ),
];

/// The placement upgrade (last migration), run again on every deploy.
pub const PLACEMENT_UPGRADE: &str = MIGRATIONS[MIGRATIONS.len() - 1].1;

/// Every migration in order, as one script.
pub fn migration_sql() -> String {
    MIGRATIONS.iter().map(|(_, m)| *m).collect()
}

/// The record of what ran (`kernel_migrations`), created by the owner before the first migration, so it cannot
/// live in one. Platform data (no tenant, `crates/fitness/allow.yaml` `platform_tables`); the app role reads it for
/// readiness only. Its own file, so the GT1 migration scan reads it like a migration.
pub(crate) const TRACKING: &str = include_str!("migrate_ledger.sql");

/// One runner at a time per database (two pre-deploy jobs, a retried one): the second waits, then finds the work
/// done. A fixed key of this runner's own.
const LOCK_KEY: i64 = 0x6b65_726e_656c_6d67; // "kernelmg"

/// The hex SHA-256 of a migration's text.
pub fn checksum(sql: &str) -> String {
    Sha256::digest(sql.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn repeatable(name: &str) -> bool {
    name == MIGRATIONS[MIGRATIONS.len() - 1].0
}

/// What one run did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MigrateReport {
    /// Versioned migrations run now, in order.
    pub applied: Vec<String>,
    /// Repeatable steps run again.
    pub repeated: Vec<String>,
}

/// Connects with the owner's URL and brings the database to this build's version.
pub async fn migrate(owner_url: &str) -> Result<MigrateReport, KernelError> {
    let cfg: tokio_postgres::Config = owner_url
        .parse()
        .map_err(|e| KernelError::Config(format!("database url: {e}")))?;
    let (mut c, conn) = cfg.connect(NoTls).await.db()?;
    let task = tokio::spawn(async move {
        let _ = conn.await;
    });
    let r = apply(&mut c).await;
    drop(c);
    let _ = task.await;
    r
}

/// Runs the migrations on an owner connection (also what the test harnesses use, so every test database is
/// migrated by the production runner).
pub(crate) async fn apply(c: &mut Client) -> Result<MigrateReport, KernelError> {
    c.query("SELECT pg_advisory_lock($1)", &[&LOCK_KEY])
        .await
        .db()?;
    let r = apply_locked(c).await;
    let unlock = c
        .query("SELECT pg_advisory_unlock($1)", &[&LOCK_KEY])
        .await
        .db();
    let r = r?;
    unlock?;
    Ok(r)
}

async fn apply_locked(c: &mut Client) -> Result<MigrateReport, KernelError> {
    c.batch_execute(TRACKING).await.db()?;
    let recorded: BTreeMap<String, String> = c
        .query("SELECT name, checksum FROM kernel_migrations", &[])
        .await
        .db()?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    if let Some(unknown) = recorded
        .keys()
        .find(|n| !MIGRATIONS.iter().any(|(m, _)| m == n))
    {
        return Err(KernelError::Config(format!(
            "the database has migration {unknown}, which this build does not know: run a newer image"
        )));
    }
    out_of_order(&recorded)?;
    let mut report = MigrateReport::default();
    for (name, sql) in MIGRATIONS {
        let sum = checksum(sql);
        let again = repeatable(name);
        match recorded.get(name) {
            Some(s) if *s == sum && !again => continue,
            Some(_) if !again => {
                return Err(KernelError::Config(format!(
                    "migration {name} changed after it was applied: add a new migration instead"
                )));
            }
            _ => {}
        }
        let tx = c.transaction().await.db()?;
        tx.batch_execute(sql)
            .await
            .map_err(|e| KernelError::Db(format!("{name}: {e}")))?;
        tx.execute(
            "INSERT INTO kernel_migrations (name, checksum) VALUES ($1, $2)
             ON CONFLICT (name) DO UPDATE SET checksum = EXCLUDED.checksum, applied_at = now()",
            &[&name, &sum],
        )
        .await
        .db()?;
        tx.commit().await.db()?;
        if again {
            report.repeated.push(name.to_string());
        } else {
            report.applied.push(name.to_string());
        }
    }
    Ok(report)
}

/// A versioned migration that is not recorded while a later one is: the database's history has a hole (a migration
/// added below the newest applied one, a lost ledger row). Running it now would apply it out of order, on a schema
/// its later neighbours already changed, so the run stops instead.
fn out_of_order(recorded: &BTreeMap<String, String>) -> Result<(), KernelError> {
    let versioned = &MIGRATIONS[..MIGRATIONS.len() - 1];
    let Some(newest) = versioned
        .iter()
        .rposition(|(n, _)| recorded.contains_key(*n))
    else {
        return Ok(());
    };
    match versioned[..newest]
        .iter()
        .find(|(n, _)| !recorded.contains_key(*n))
    {
        Some((pending, _)) => Err(KernelError::Config(format!(
            "migration {pending} is pending but the later {} is already applied: a migration must sort after \
             every applied one (renumber it, or restore its kernel_migrations row if it did run)",
            versioned[newest].0
        ))),
        None => Ok(()),
    }
}

/// Readiness of one database for this build: every migration of the list is recorded, each versioned one with
/// this build's checksum (the repeatable step only needs to have run once). `ready.migrations_behind` names the
/// first one missing or different.
pub(crate) async fn expected_version_in(c: &Client) -> Result<(), KernelError> {
    let behind = |m: &str| {
        KernelError::Unavailable(Reason::new("ready.migrations_behind").with("migration", m))
    };
    let rows = c
        .query("SELECT name, checksum FROM kernel_migrations", &[])
        .await
        .map_err(|_| behind(MIGRATIONS[0].0))?;
    let recorded: BTreeMap<String, String> = rows.iter().map(|r| (r.get(0), r.get(1))).collect();
    for (name, sql) in MIGRATIONS {
        match recorded.get(name) {
            Some(_) if repeatable(name) => {}
            Some(s) if *s == checksum(sql) => {}
            _ => return Err(behind(name)),
        }
    }
    Ok(())
}

/// A dedicated database that is not ready: its key and why (`ready.database_unreachable`,
/// `ready.migrations_behind`). Only its tenants are affected, so it degrades readiness instead of failing it.
pub type Degraded = (String, Reason);

impl crate::Kernel {
    /// Readiness (`/readyz`): the shared database (placements, the control plane, every pooled tenant) is reachable
    /// as the app role and at this build's migration version; when it is not, the error is the answer
    /// (`ready.database_unreachable` names the database key). A dedicated database that is not ready is listed in the
    /// `Ok` value instead: one tenant's database must not take every instance out of rotation. A database reached
    /// as a role RLS does not hold (`check_app_role`) is `ready.app_role_refused` on any database, dedicated ones
    /// included: that is a misconfiguration to fix, never a degraded state to serve through.
    pub async fn ready(&self) -> Result<Vec<Degraded>, KernelError> {
        let mut degraded = vec![];
        for (key, pool) in self.router.pools() {
            match ready_one(key, pool).await {
                Ok(()) => {}
                Err(KernelError::Unavailable(r)) if r.code == APP_ROLE_REFUSED => {
                    return Err(KernelError::Unavailable(r));
                }
                Err(e) if key == crate::placement::SHARED => return Err(e),
                Err(KernelError::Unavailable(r)) => degraded.push((key.to_string(), r)),
                Err(_) => degraded.push((
                    key.to_string(),
                    Reason::new("ready.database_unreachable").with("database", key),
                )),
            }
        }
        Ok(degraded)
    }
}

async fn ready_one(key: &str, pool: &deadpool_postgres::Pool) -> Result<(), KernelError> {
    let c = pool.get().await.map_err(|_| {
        KernelError::Unavailable(Reason::new("ready.database_unreachable").with("database", key))
    })?;
    // Never ready as a role RLS does not hold, even if start-up could not check it (database down then).
    if crate::app_role::problems_in(&c).await?.is_some() {
        return Err(KernelError::Unavailable(
            Reason::new(APP_ROLE_REFUSED).with("database", key),
        ));
    }
    expected_version_in(&c).await
}

const APP_ROLE_REFUSED: &str = "ready.app_role_refused";
