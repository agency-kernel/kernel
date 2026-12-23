//! Throwaway database per test, migrated as the owner; the kernel connects as `kernel_app` (no superuser, no
//! BYPASSRLS), so forced RLS is in force exactly as in production.
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use tokio_postgres::{Client, NoTls};
use uuid::Uuid;

use crate::{AccessEngine, Catalog, Directory, FixedClock, Kernel, KernelConfig};

/// The one migration list (`crate::migrate::MIGRATIONS`), as one script.
pub(crate) fn migration() -> String {
    crate::migrate::migration_sql()
}
const APP_USER: &str = "kernel_app";
const APP_PASSWORD: &str = "kernel_app"; // throwaway test container only

pub(crate) struct TestDb {
    pub name: String,
    admin_cfg: tokio_postgres::Config,
    host: String,
    port: u16,
}

pub(crate) async fn connect(cfg: &tokio_postgres::Config) -> Client {
    let (c, conn) = cfg
        .connect(NoTls)
        .await
        .unwrap_or_else(|e| panic!("connect: {e}"));
    tokio::spawn(async move {
        let _ = conn.await;
    });
    c
}

impl TestDb {
    /// `None` (skip) when no database is configured, unless `KERNEL_REQUIRE_DB` is set.
    pub(crate) async fn new() -> Option<Self> {
        let Ok(admin) = std::env::var("KERNEL_TEST_DB") else {
            if std::env::var("KERNEL_REQUIRE_DB").is_ok() {
                panic!("KERNEL_REQUIRE_DB is set but KERNEL_TEST_DB is not");
            }
            eprintln!("skipped: set KERNEL_TEST_DB to run database tests");
            return None;
        };
        let cfg: tokio_postgres::Config = admin.parse().expect("KERNEL_TEST_DB is a postgres URL");
        let host = match cfg.get_hosts().first() {
            Some(tokio_postgres::config::Host::Tcp(h)) => h.clone(),
            _ => "127.0.0.1".into(),
        };
        let port = cfg.get_ports().first().copied().unwrap_or(5432);
        let c = connect(&cfg).await;
        c.batch_execute(&format!(
            "DO $$ BEGIN CREATE ROLE {APP_USER} LOGIN PASSWORD '{APP_PASSWORD}' NOSUPERUSER NOBYPASSRLS;
             EXCEPTION WHEN duplicate_object OR unique_violation THEN NULL; END $$"
        ))
        .await
        .expect("create app role");
        let me = Self {
            name: format!("kt_{}", Uuid::new_v4().simple()),
            admin_cfg: cfg,
            host,
            port,
        };
        me.create_database(&me.name).await;
        Some(me)
    }

    /// A database of this test with nothing in it (migration runner tests).
    pub(crate) async fn create_empty_database(&self, name: &str) {
        let c = connect(&self.admin_cfg).await;
        c.batch_execute(&format!("CREATE DATABASE {name}"))
            .await
            .expect("create database");
    }

    pub(crate) async fn create_database(&self, name: &str) {
        let c = connect(&self.admin_cfg).await;
        c.batch_execute(&format!("CREATE DATABASE {name}"))
            .await
            .expect("create database");
        let mut a = self.admin_on(name).await;
        crate::migrate::apply(&mut a).await.expect("migration");
    }

    /// Owner connection to another database of this test.
    pub(crate) async fn admin_on(&self, db: &str) -> Client {
        let mut cfg = self.admin_cfg.clone();
        cfg.dbname(db);
        connect(&cfg).await
    }

    /// A URL of a database for another login role (role-property tests).
    pub(crate) fn url_as(&self, user: &str, password: &str, db: &str) -> String {
        format!(
            "postgres://{user}:{password}@{}:{}/{db}",
            self.host, self.port
        )
    }

    pub(crate) fn app_url(&self, db: &str) -> String {
        format!(
            "postgres://{APP_USER}:{APP_PASSWORD}@{}:{}/{db}",
            self.host, self.port
        )
    }

    /// The app role's URL of a database through the PgBouncer of `KERNEL_TEST_PGBOUNCER` (host:port, transaction
    /// mode, in front of `KERNEL_TEST_DB`). `None` (skip) when it is not set, unless `KERNEL_REQUIRE_PGBOUNCER` is.
    pub(crate) fn pooler_url(&self, db: &str) -> Option<String> {
        let Ok(at) = std::env::var("KERNEL_TEST_PGBOUNCER") else {
            if std::env::var("KERNEL_REQUIRE_PGBOUNCER").is_ok() {
                panic!("KERNEL_REQUIRE_PGBOUNCER is set but KERNEL_TEST_PGBOUNCER is not");
            }
            eprintln!("skipped: set KERNEL_TEST_PGBOUNCER to run the PgBouncer test");
            return None;
        };
        Some(format!("postgres://{APP_USER}:{APP_PASSWORD}@{at}/{db}"))
    }

    /// A kernel on the tutoring pack connecting to `url` (the shared database), with a pool of `pool_size`.
    pub(crate) fn kernel_at(
        &self,
        url: &str,
        dir: Arc<dyn Directory>,
        now: i64,
        pool_size: usize,
    ) -> Kernel {
        Kernel::new(
            KernelConfig {
                shared_url: url.to_string(),
                databases: BTreeMap::new(),
                pool_size,
                placement_ttl: Duration::from_secs(60),
            },
            Catalog::builtin(),
            AccessEngine::builtin().expect("policies"),
            dir,
            Arc::new(FixedClock(now)),
        )
        .expect("kernel")
        .with_manifest(manifest::tutoring())
    }

    /// Owner connection to this test's database (bypasses RLS: for seeding and checks only).
    pub(crate) async fn admin(&self) -> Client {
        self.admin_on(&self.name).await
    }

    pub(crate) fn kernel(
        &self,
        dir: Arc<dyn Directory>,
        now: i64,
        pool_size: usize,
        extra: &[(&str, &str)],
    ) -> Kernel {
        let databases: BTreeMap<String, String> = extra
            .iter()
            .map(|(k, db)| (k.to_string(), self.app_url(db)))
            .collect();
        let cfg = KernelConfig {
            shared_url: self.app_url(&self.name),
            databases,
            pool_size,
            placement_ttl: Duration::from_secs(60),
        };
        Kernel::new(
            cfg,
            Catalog::builtin(),
            AccessEngine::builtin().expect("policies"),
            dir,
            Arc::new(FixedClock(now)),
        )
        .expect("kernel")
        .with_manifest(manifest::tutoring())
    }

    /// A kernel for a pack with the tutoring tables (a patched copy of it, for example): its catalog, its
    /// declared config and pack overlay.
    pub(crate) fn kernel_for(
        &self,
        dir: Arc<dyn Directory>,
        now: i64,
        m: &manifest::Manifest,
    ) -> Kernel {
        let policies = AccessEngine::builtin().expect("policies");
        self.kernel_under(dir, now, m, policies)
    }

    /// The same under another policy set (a test's own pack policies).
    pub(crate) fn kernel_under(
        &self,
        dir: Arc<dyn Directory>,
        now: i64,
        m: &manifest::Manifest,
        policies: AccessEngine,
    ) -> Kernel {
        let cfg = KernelConfig {
            shared_url: self.app_url(&self.name),
            databases: BTreeMap::new(),
            pool_size: 4,
            placement_ttl: Duration::from_secs(60),
        };
        Kernel::new(
            cfg,
            Catalog::from_manifest(m),
            policies,
            dir,
            Arc::new(FixedClock(now)),
        )
        .expect("kernel")
        .with_manifest(m)
    }

    /// Drops this test's databases. Best effort: the container is thrown away anyway.
    pub(crate) async fn drop_all(self, extra: &[&str]) {
        let c = connect(&self.admin_cfg).await;
        for db in std::iter::once(self.name.as_str()).chain(extra.iter().copied()) {
            let _ = c
                .batch_execute(&format!("DROP DATABASE IF EXISTS {db} WITH (FORCE)"))
                .await;
        }
    }
}
