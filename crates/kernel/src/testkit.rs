//! Database test support for crates that may not touch a database driver themselves (ADR 023). Compiled only with
//! the `testkit` feature (and in the kernel's own tests). Each [`TestDb`] is a throwaway database migrated as the
//! owner; kernels connect as `kernel_app` (no superuser, no BYPASSRLS). Owner writes here are limited to what has
//! no command yet: the tenant row, the org tree and the first admin membership. Everything else goes through
//! real commands.
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use kernel_api::{ActorId, Clock, TenantId};
use tokio_postgres::NoTls;
use uuid::Uuid;

use crate::{AccessEngine, Catalog, Kernel, KernelConfig};

pub use crate::migrate::{MIGRATIONS, PLACEMENT_UPGRADE, migration_sql};

const APP_USER: &str = "kernel_app";
const APP_PASSWORD: &str = "kernel_app"; // throwaway test container only

pub struct TestDb {
    pub name: String,
    admin_cfg: tokio_postgres::Config,
    host: String,
    port: u16,
}

async fn connect(cfg: &tokio_postgres::Config) -> tokio_postgres::Client {
    let (c, conn) = cfg
        .connect(NoTls)
        .await
        .unwrap_or_else(|e| panic!("connect: {e}"));
    tokio::spawn(async move {
        let _ = conn.await;
    });
    c
}

/// A contact point to seed.
pub struct ContactPoint<'a> {
    pub party: Uuid,
    pub channel: &'a str,
    pub value: &'a str,
    pub verified: bool,
    pub purposes: &'a [&'a str],
    pub preferred: bool,
    pub opted_out: bool,
}

impl<'a> ContactPoint<'a> {
    /// A verified point for these purposes, not preferred, not opted out.
    pub fn verified(
        party: Uuid,
        channel: &'a str,
        value: &'a str,
        purposes: &'a [&'a str],
    ) -> Self {
        Self {
            party,
            channel,
            value,
            verified: true,
            purposes,
            preferred: false,
            opted_out: false,
        }
    }
}

/// One outbox row as tests read it.
#[derive(Debug, Clone, PartialEq)]
pub struct OutboxEntry {
    pub id: Uuid,
    pub step: String,
    pub recipient: Uuid,
    pub channel: String,
    pub state: String,
    pub attempts: i64,
    pub reached: Option<Uuid>,
    pub route: Option<String>,
    pub mode: Option<String>,
    pub variant: Option<String>,
    pub reason: Option<String>,
    pub next_at: chrono::DateTime<chrono::Utc>,
}

/// One job row as tests read it.
#[derive(Debug, Clone, PartialEq)]
pub struct JobEntry {
    pub id: Uuid,
    pub kind: String,
    pub flow: String,
    pub version: i64,
    pub key: String,
    pub record: Option<Uuid>,
    pub state: String,
    pub attempts: i64,
    pub depth: i64,
    pub reason: Option<String>,
    pub next_at: chrono::DateTime<chrono::Utc>,
    pub planned_at: chrono::DateTime<chrono::Utc>,
    /// The planned instant of a relative-time job or schedule firing (`event.at`).
    pub event_at: Option<String>,
}

/// One trail row: action, actor, subject, cause, from, to.
pub type TrailEntry = (String, Uuid, Uuid, String, Option<String>, Option<String>);

impl TestDb {
    /// `None` (skip) when no database is configured, unless `KERNEL_REQUIRE_DB` is set.
    pub async fn new() -> Option<Self> {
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
        c.batch_execute(&format!("CREATE DATABASE {}", me.name))
            .await
            .expect("create database");
        let mut a = me.owner().await;
        crate::migrate::apply(&mut a).await.expect("migration");
        Some(me)
    }

    /// A database with nothing in it, not even migrations (the `migrate` role's tests), and the app role in place.
    pub async fn empty() -> Option<Self> {
        let me = Self::new().await?;
        let c = connect(&me.admin_cfg).await;
        for sql in [
            format!("DROP DATABASE {} WITH (FORCE)", me.name),
            format!("CREATE DATABASE {}", me.name),
        ] {
            c.batch_execute(&sql).await.expect("recreate database");
        }
        Some(me)
    }

    /// The owner's URL of this database (`KERNEL_TEST_DB` with this database's name).
    pub fn owner_url(&self) -> String {
        let admin = std::env::var("KERNEL_TEST_DB").expect("KERNEL_TEST_DB");
        let (base, _) = admin
            .rsplit_once('/')
            .expect("KERNEL_TEST_DB has a database name");
        format!("{base}/{}", self.name)
    }

    async fn owner(&self) -> tokio_postgres::Client {
        let mut cfg = self.admin_cfg.clone();
        cfg.dbname(&self.name);
        connect(&cfg).await
    }

    pub fn app_url(&self) -> String {
        format!(
            "postgres://{APP_USER}:{APP_PASSWORD}@{}:{}/{}",
            self.host, self.port, self.name
        )
    }

    /// Registers a tenant (shared placement). `test` marks it a test tenant (ADR 023).
    pub async fn add_tenant(&self, tenant: TenantId, test: bool) {
        self.owner()
            .await
            .execute(
                "INSERT INTO tenants (id, name, environment) VALUES ($1, 'test', $2)",
                &[&tenant.0, &if test { "test" } else { "production" }],
            )
            .await
            .expect("tenant row");
    }

    /// Adds a platform operator (ADR 029), as the database owner adds the first one: `<subject>@example.test`.
    pub async fn add_operator(&self, issuer: &str, subject: &str, role: &str) -> Uuid {
        let id = Uuid::new_v4();
        self.owner()
            .await
            .execute(
                "INSERT INTO platform_operators (id, issuer, subject, email, role) VALUES ($1, $2, $3, $4, $5)",
                &[&id, &issuer, &subject, &format!("{subject}@example.test"), &role],
            )
            .await
            .expect("operator row");
        id
    }

    /// Switches a tenant between test and production (control plane), as an operator would.
    pub async fn set_test(&self, tenant: TenantId, test: bool) {
        self.owner()
            .await
            .execute(
                "UPDATE tenants SET environment = $2 WHERE id = $1",
                &[&tenant.0, &if test { "test" } else { "production" }],
            )
            .await
            .expect("tenant environment");
    }

    /// Sets a tenant's environment (`test`, `staging`, `production`), as an operator would.
    pub async fn set_environment(&self, tenant: TenantId, env: kernel_api::messaging::Environment) {
        self.owner()
            .await
            .execute(
                "UPDATE tenants SET environment = $2 WHERE id = $1",
                &[&tenant.0, &env.as_str()],
            )
            .await
            .expect("tenant environment");
    }

    /// A contact point (no command exists yet to add or verify one). Test values use reserved ranges (GQ6).
    pub async fn add_contact_point(&self, tenant: TenantId, cp: ContactPoint<'_>) -> Uuid {
        let id = Uuid::now_v7();
        let purposes = serde_json::json!(cp.purposes);
        self.owner()
            .await
            .execute(
                "INSERT INTO contact_points (tenant_id, id, party_id, channel, value, verified, purposes, preferred, opted_out) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
                &[
                    &tenant.0,
                    &id,
                    &cp.party,
                    &cp.channel,
                    &cp.value,
                    &cp.verified,
                    &purposes,
                    &cp.preferred,
                    &cp.opted_out,
                ],
            )
            .await
            .expect("contact point row");
        id
    }

    /// A guardian (legal authority) of `children`, through the core `memberships.children` contract.
    pub async fn add_guardian(
        &self,
        tenant: TenantId,
        guardian: ActorId,
        org_unit: Uuid,
        children: &[Uuid],
    ) {
        let c = serde_json::json!(children.iter().map(|u| u.to_string()).collect::<Vec<_>>());
        self.owner()
            .await
            .execute(
                "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, children) VALUES ($1, $2, $3, $4, 'parent', $5)",
                &[&tenant.0, &Uuid::now_v7(), &guardian.0, &org_unit, &c],
            )
            .await
            .expect("guardian membership");
    }

    /// Outbox rows of a tenant, oldest first (owner read, for assertions).
    pub async fn deliveries(&self, tenant: TenantId) -> Vec<OutboxEntry> {
        self.owner()
            .await
            .query(
                "SELECT id, step, recipient_id, channel, state, attempts, reached_id, route, mode, variant, reason->>'code', next_at \
                 FROM deliveries WHERE tenant_id = $1 ORDER BY created_at, id",
                &[&tenant.0],
            )
            .await
            .expect("deliveries")
            .iter()
            .map(|r| OutboxEntry {
                id: r.get(0),
                step: r.get(1),
                recipient: r.get(2),
                channel: r.get(3),
                state: r.get(4),
                attempts: r.get(5),
                reached: r.get(6),
                route: r.get(7),
                mode: r.get(8),
                variant: r.get(9),
                reason: r.get(10),
                next_at: r.get(11),
            })
            .collect()
    }

    /// Mutation check only: removes the outbox's unique key, so a test can show that exactly-once depends on it
    /// (the replay test must then fail).
    pub async fn drop_outbox_unique_key(&self) {
        self.owner()
            .await
            .batch_execute("DROP INDEX deliveries_once")
            .await
            .expect("drop index");
    }

    /// Lets every held outbox lease of a tenant run out (database time), as if the holder had died long ago.
    pub async fn expire_leases(&self, tenant: TenantId) {
        self.owner()
            .await
            .execute(
                "UPDATE deliveries SET lease_until = now() - interval '1 second' \
                 WHERE tenant_id = $1 AND lease_until IS NOT NULL",
                &[&tenant.0],
            )
            .await
            .expect("expire leases");
    }

    /// Job rows of a tenant, oldest first (owner read, for assertions).
    pub async fn jobs(&self, tenant: TenantId) -> Vec<JobEntry> {
        self.owner()
            .await
            .query(
                "SELECT id, kind, flow, version, job_key, record_id, state, attempts, depth, reason->>'code', next_at, planned_at, event->>'at' \
                 FROM jobs WHERE tenant_id = $1 ORDER BY created_at, id",
                &[&tenant.0],
            )
            .await
            .expect("jobs")
            .iter()
            .map(|r| JobEntry {
                id: r.get(0),
                kind: r.get(1),
                flow: r.get(2),
                version: r.get(3),
                key: r.get(4),
                record: r.get(5),
                state: r.get(6),
                attempts: r.get(7),
                depth: r.get(8),
                reason: r.get(9),
                next_at: r.get(10),
                planned_at: r.get(11),
                event_at: r.get(12),
            })
            .collect()
    }

    /// Lets every held job lease of a tenant run out (database time), as if the holder had died long ago.
    pub async fn expire_job_leases(&self, tenant: TenantId) {
        self.owner()
            .await
            .execute(
                "UPDATE jobs SET lease_until = now() - interval '1 second' \
                 WHERE tenant_id = $1 AND lease_until IS NOT NULL",
                &[&tenant.0],
            )
            .await
            .expect("expire job leases");
    }

    /// One integer from a query run as the database owner (test checks on the schema).
    /// Opens a transaction as the owner and runs `sql` in it (`SELECT ... FOR UPDATE`, an advisory lock), so a
    /// test can make two kernel calls overlap; [`Held::release`] commits it.
    pub async fn hold(&self, sql: &str) -> Held {
        let c = self.owner().await;
        c.batch_execute(&format!("BEGIN; {sql}"))
            .await
            .expect("hold");
        Held { conn: c }
    }

    pub async fn scalar(&self, sql: &str) -> i64 {
        self.owner()
            .await
            .query_one(sql, &[])
            .await
            .expect("scalar")
            .get(0)
    }

    /// Runs a statement as the database owner (test set-up that no command can do, such as simulating an old
    /// schema or a pack change).
    pub async fn exec(&self, sql: &str) {
        self.owner().await.batch_execute(sql).await.expect("exec");
    }

    /// Makes `set` the policies of `tenant`, stored as its next published version, for a test that is not about
    /// publishing. `publish_policies` first translates the whole set for every role it names: most of a minute in a
    /// test build. So nothing here says whether an agency could publish `set` (a person named by id, a rule that does
    /// not translate); one that does not compile refuses every read.
    pub async fn store_policies(&self, tenant: TenantId, set: &str) {
        let sql = "INSERT INTO access_policies (tenant_id, id, version, source) \
                   SELECT $1, gen_random_uuid(), coalesce(max(version), 0) + 1, $2 \
                   FROM access_policies WHERE tenant_id = $1";
        let n = self.owner().await.execute(sql, &[&tenant.0, &set]).await;
        assert_eq!(n.expect("store_policies"), 1);
    }

    /// Org tree as (node, parent) pairs, parents first; writes the closure (self links included).
    pub async fn add_org(&self, tenant: TenantId, nodes: &[(Uuid, Option<Uuid>)]) {
        let named: Vec<(Uuid, Option<Uuid>, String)> = nodes
            .iter()
            .map(|(n, p)| (*n, *p, format!("Unit {}", &n.to_string()[..8])))
            .collect();
        let refs: Vec<(Uuid, Option<Uuid>, &str)> =
            named.iter().map(|(n, p, s)| (*n, *p, s.as_str())).collect();
        self.add_org_named(tenant, &refs).await;
    }

    /// The org tree: closure rows (self links included) and, when the pack declares the org-unit table, one
    /// `org_units` row per node with its name (the record `ref: org_unit` points at).
    pub async fn add_org_named(&self, tenant: TenantId, nodes: &[(Uuid, Option<Uuid>, &str)]) {
        let c = self.owner().await;
        let units: bool = c
            .query_one("SELECT to_regclass('org_units') IS NOT NULL", &[])
            .await
            .expect("regclass")
            .get(0);
        let mut ancestors: BTreeMap<Uuid, Vec<Uuid>> = BTreeMap::new();
        for (n, parent, name) in nodes {
            let mut a = vec![*n];
            if let Some(p) = parent {
                a.extend(ancestors.get(p).cloned().unwrap_or_default());
            }
            for x in &a {
                c.execute(
                    "INSERT INTO org_closure (tenant_id, ancestor, descendant) VALUES ($1, $2, $3)",
                    &[&tenant.0, x, n],
                )
                .await
                .expect("closure row");
            }
            if units {
                let kind = if parent.is_some() { "site" } else { "network" };
                c.execute(
                    "INSERT INTO org_units (tenant_id, id, parent_id, kind, name) VALUES ($1, $2, $3, $4, $5)",
                    &[&tenant.0, n, parent, &kind, name],
                )
                .await
                .expect("org unit row");
            }
            ancestors.insert(*n, a);
        }
    }

    /// The first membership of a tenant (bootstrap: there is nobody yet who could grant it).
    pub async fn bootstrap_member(
        &self,
        tenant: TenantId,
        actor: ActorId,
        org_unit: Uuid,
        role: &str,
        scope: &[Uuid],
    ) {
        let scope = serde_json::json!(scope.iter().map(|u| u.to_string()).collect::<Vec<_>>());
        self.owner()
            .await
            .execute(
                "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) VALUES ($1, $2, $3, $4, $5, $6)",
                &[&tenant.0, &Uuid::now_v7(), &actor.0, &org_unit, &role, &scope],
            )
            .await
            .expect("membership row");
    }

    /// Seats the agency's admin: a manager (the tutoring pack's `admin.roles`), who also coordinates the same
    /// scope, as the tests' admin did when coordinators were the admin role. Two membership rows, one person.
    pub async fn bootstrap_admin(
        &self,
        tenant: TenantId,
        actor: ActorId,
        org_unit: Uuid,
        scope: &[Uuid],
    ) {
        self.bootstrap_member(tenant, actor, org_unit, "manager", scope)
            .await;
        self.bootstrap_member(tenant, actor, org_unit, "coordinator", scope)
            .await;
    }

    /// Trail of one record, oldest first (owner read, for assertions).
    pub async fn trail(&self, tenant: TenantId, record: Uuid) -> Vec<TrailEntry> {
        self.owner()
            .await
            .query(
                "SELECT action, actor_id, subject_id, cause, from_state, to_state FROM trail WHERE tenant_id = $1 AND record_id = $2 ORDER BY at, id",
                &[&tenant.0, &record],
            )
            .await
            .expect("trail")
            .iter()
            .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4), r.get(5)))
            .collect()
    }

    /// The `inputs` of a record's trail rows whose action starts with `prefix` (owner read).
    pub async fn trail_inputs(
        &self,
        tenant: TenantId,
        record: Uuid,
        prefix: &str,
    ) -> Vec<Option<serde_json::Value>> {
        self.owner()
            .await
            .query(
                "SELECT inputs FROM trail WHERE tenant_id = $1 AND record_id = $2 AND starts_with(action, $3) ORDER BY at, id",
                &[&tenant.0, &record, &prefix],
            )
            .await
            .expect("trail inputs")
            .iter()
            .map(|r| r.get(0))
            .collect()
    }

    /// Number of rows of a table for a tenant (owner read; `table` must be a catalog table).
    pub async fn count(&self, tenant: TenantId, table: &str) -> i64 {
        self.holding(tenant, table, "").await
    }

    /// Rows of a tenant in `table` that hold `word` in any column.
    pub async fn holding(&self, tenant: TenantId, table: &str, word: &str) -> i64 {
        assert!(
            Catalog::builtin().table(table).is_some(),
            "unknown table {table}"
        );
        self.owner()
            .await
            .query_one(
                &format!(
                    "SELECT count(*) FROM {table} r WHERE tenant_id = $1 AND strpos(r::text, $2) > 0"
                ),
                &[&tenant.0, &word],
            )
            .await
            .expect("count")
            .get(0)
    }

    /// A kernel on the tutoring pack with roles and policies as tenant data.
    pub fn kernel(&self, clock: Arc<dyn Clock>) -> Kernel {
        self.kernel_with(clock, BTreeMap::new())
    }

    /// [`TestDb::kernel`] with the addresses of tenants' own databases, by database key.
    pub fn kernel_with(
        &self,
        clock: Arc<dyn Clock>,
        databases: BTreeMap<String, String>,
    ) -> Kernel {
        let cfg = KernelConfig {
            shared_url: self.app_url(),
            databases,
            pool_size: 4,
            placement_ttl: Duration::from_secs(60),
        };
        Kernel::new(
            cfg,
            Catalog::builtin(),
            AccessEngine::builtin().expect("policies"),
            Arc::new(crate::StaticDirectory::default()),
            clock,
        )
        .expect("kernel")
        .with_manifest(manifest::tutoring())
        .roles_from_tenant_data()
        .expect("memberships blueprint")
    }

    /// A kernel on another pack (a test variant of the tutoring pack, for example a new automation version).
    pub fn kernel_on(&self, clock: Arc<dyn Clock>, m: &manifest::Manifest) -> Kernel {
        self.kernel_of(clock, m, 4)
    }

    /// [`TestDb::kernel_on`] with `pool_size` database connections. With one, work that asks for a second while it
    /// holds the first waits for ever: run it under a time limit.
    pub fn kernel_of(
        &self,
        clock: Arc<dyn Clock>,
        m: &manifest::Manifest,
        pool_size: usize,
    ) -> Kernel {
        let cfg = KernelConfig {
            shared_url: self.app_url(),
            databases: BTreeMap::new(),
            pool_size,
            placement_ttl: Duration::from_secs(60),
        };
        Kernel::new(
            cfg,
            Catalog::from_manifest(m),
            AccessEngine::from_manifest(m).expect("policies"),
            Arc::new(crate::StaticDirectory::default()),
            clock,
        )
        .expect("kernel")
        .with_manifest(m)
        .roles_from_tenant_data()
        .expect("memberships blueprint")
    }

    /// Drops the database. Best effort: the container is thrown away anyway.
    pub async fn drop_db(self) {
        let c = connect(&self.admin_cfg).await;
        let _ = c
            .batch_execute(&format!(
                "DROP DATABASE IF EXISTS {} WITH (FORCE)",
                self.name
            ))
            .await;
    }
}

/// A transaction opened by [`TestDb::hold`].
pub struct Held {
    conn: tokio_postgres::Client,
}

impl Held {
    /// Runs `sql` inside the held transaction (what a writer holding the same lock would do).
    pub async fn exec(&self, sql: &str) {
        self.conn.batch_execute(sql).await.expect("held exec");
    }

    /// Commits the transaction, releasing what it held.
    pub async fn release(self) {
        self.conn.batch_execute("COMMIT").await.expect("release");
    }
}
