//! Throwaway database per test environment, the app path (kernel tenant transaction as the app role, settings
//! through the kernel's config resolver) and the BI path (a mapped BI login role reading the analytics views).
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use kernel::access::{AccessEngine, PrincipalInfo, Residual};
use kernel::{Kernel, KernelConfig, StaticDirectory, SystemClock};
use kernel_api::{ActorId, ConfigKey, RequestCtx, Settings, TenantId};
use tokio_postgres::types::ToSql;
use tokio_postgres::{Client, Config, NoTls, Row as PgRow};
use uuid::Uuid;

use crate::catalogue::{Catalogue, Metric, Refusal, refuse};
use crate::model::Grain;
use crate::oracle::{Out, Row, TenantData, V};
use crate::sql::{self, Mutation, Param};

const APP: (&str, &str) = ("kernel_app", "kernel_app"); // throwaway container only
const BI_PASSWORD: &str = "s8_bi"; // throwaway container only

pub struct Env {
    pub db: String,
    admin: Config,
}

/// The app side: the app-role connection the compiled tile query runs on, the kernel (config resolver, and
/// its own list path for the differential check) and the pack's access engine.
pub struct AppPath {
    pub client: Client,
    pub kernel: Kernel,
    pub directory: Arc<StaticDirectory>,
    pub engine: AccessEngine,
}

async fn connect(cfg: &Config) -> Client {
    let (c, conn) = cfg
        .connect(NoTls)
        .await
        .unwrap_or_else(|e| panic!("connect: {e}"));
    tokio::spawn(async move {
        let _ = conn.await;
    });
    c
}

/// A caller of the app path: actor, roles and the org units each role manages (as memberships give them: a scope
/// belongs to its role, never to the caller's other roles).
#[derive(Debug, Clone)]
pub struct Caller {
    pub actor: Uuid,
    pub roles: Vec<String>,
    pub scopes: std::collections::BTreeMap<String, Vec<Uuid>>,
}

impl Caller {
    /// One membership: `role` managing `units`.
    pub fn single(actor: Uuid, role: &str, units: Vec<Uuid>) -> Self {
        Self {
            actor,
            roles: vec![role.to_string()],
            scopes: [(role.to_string(), units)].into(),
        }
    }

    /// The kernel principal: each role with its own scope, no children.
    pub fn principal(&self) -> PrincipalInfo {
        PrincipalInfo {
            roles: self.roles.clone(),
            scopes: self.scopes.clone(),
            children: Default::default(),
            units: Default::default(),
        }
    }
}

impl Env {
    /// `None` when `S8_DB` is unset (the test is skipped) unless `S8_REQUIRE_DB` is set.
    pub async fn new(cat: &Catalogue, mutations: &[Mutation]) -> Option<(Self, f64)> {
        let Ok(url) = std::env::var("S8_DB") else {
            assert!(
                std::env::var("S8_REQUIRE_DB").is_err(),
                "S8_REQUIRE_DB set but S8_DB is not"
            );
            eprintln!("skipped: set S8_DB");
            return None;
        };
        let t0 = Instant::now();
        let admin: Config = url.parse().expect("S8_DB is a postgres URL");
        let c = connect(&admin).await;
        c.batch_execute(&format!(
            "DO $$ BEGIN CREATE ROLE {} LOGIN PASSWORD '{}' NOSUPERUSER NOBYPASSRLS;
             EXCEPTION WHEN duplicate_object OR unique_violation THEN NULL; END $$",
            APP.0, APP.1
        ))
        .await
        .expect("app role");
        let db = format!("s8_{}", Uuid::new_v4().simple());
        c.batch_execute(&format!("CREATE DATABASE {db}"))
            .await
            .expect("create db");
        let env = Env { db, admin };
        let o = env.owner().await;
        let root = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/kernel/migrations/"
        );
        for f in ["0001_kernel.sql", "0002_tenant_tables.sql"] {
            let s = std::fs::read_to_string(format!("{root}{f}")).expect("kernel migration");
            o.batch_execute(&s).await.expect("kernel migration runs");
        }
        o.batch_execute(include_str!("../sql/spike_local.sql"))
            .await
            .expect("spike-local tables");
        o.batch_execute(include_str!("../sql/analytics_setup.sql"))
            .await
            .expect("analytics setup");
        // The owner must not bypass row security (the second BI wall); a role left from an older setup fails here.
        let bypass: bool = o
            .query_one(
                "SELECT rolbypassrls FROM pg_roles WHERE rolname = 'analytics_owner'",
                &[],
            )
            .await
            .expect("owner role")
            .get(0);
        assert!(!bypass, "analytics_owner has BYPASSRLS");
        o.batch_execute(&crate::seed::sql()).await.expect("seed");
        env.install(cat, mutations).await;
        Some((env, t0.elapsed().as_secs_f64()))
    }

    fn cfg(&self, user: &str, password: Option<&str>) -> Config {
        let mut c = self.admin.clone();
        c.dbname(&self.db).user(user);
        if let Some(p) = password {
            c.password(p);
        }
        c
    }

    pub async fn owner(&self) -> Client {
        let mut c = self.admin.clone();
        c.dbname(&self.db);
        connect(&c).await
    }

    /// Placement schemas this database's tenants live in.
    pub async fn placements(&self) -> Vec<String> {
        let o = self.owner().await;
        o.query(sql::PLACEMENTS, &[])
            .await
            .expect("placements")
            .iter()
            .map(|r| r.get(0))
            .collect()
    }

    /// (Re)install: row security for the owner on every placement schema (as the table owner), then the
    /// generated views for those schemas as the analytics owner.
    pub async fn install(&self, cat: &Catalogue, mutations: &[Mutation]) {
        let o = self.owner().await;
        let schemas = self.placements().await;
        for sc in &schemas {
            o.execute("SELECT analytics_protect($1)", &[sc])
                .await
                .unwrap_or_else(|e| panic!("protect {sc}: {e:?}"));
        }
        if mutations.contains(&Mutation::NoBiRls) {
            // The single-wall state: the owner reads every tenant (what BYPASSRLS gave before).
            o.batch_execute(
                "DO $$ DECLARE r record; BEGIN
                   FOR r IN SELECT schemaname, tablename FROM pg_policies WHERE policyname = 'bi_wall' LOOP
                     EXECUTE format('DROP POLICY bi_wall ON %I.%I', r.schemaname, r.tablename);
                     EXECUTE format('DROP POLICY bi_read ON %I.%I', r.schemaname, r.tablename);
                     EXECUTE format('CREATE POLICY bi_read ON %I.%I FOR SELECT TO analytics_owner USING (true)', r.schemaname, r.tablename);
                   END LOOP; END $$",
            )
            .await
            .expect("mutation NoBiRls");
        }
        let refs: Vec<&str> = schemas.iter().map(String::as_str).collect();
        let s = sql::analytics_sql(cat, &refs, mutations).expect("views compile");
        o.batch_execute(&format!("SET ROLE analytics_owner; {s} RESET ROLE;"))
            .await
            .unwrap_or_else(|e| panic!("install views: {e:?}"));
        // An install covers every placement it found: a tenant left without a branch is an install bug.
        let gaps = placement_gaps(&o).await.unwrap_or_else(|e| panic!("{e}"));
        assert!(gaps.is_empty(), "install left placement gaps: {gaps:?}");
    }

    /// Tenants the installed views have no placement branch for (must be empty).
    pub async fn placement_gaps(&self) -> Vec<Uuid> {
        placement_gaps(&self.owner().await)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// A BI login role mapped to `tenant` (and `units`, or the whole tenant). Roles are cluster-wide, the
    /// mapping and grants are per database.
    pub async fn bi_role(
        &self,
        name: &str,
        tenant: Option<Uuid>,
        units: Option<&[Uuid]>,
    ) -> Client {
        let o = self.owner().await;
        o.batch_execute(&format!(
            "DO $$ BEGIN CREATE ROLE {name} LOGIN PASSWORD '{BI_PASSWORD}' NOSUPERUSER NOBYPASSRLS;
             EXCEPTION WHEN duplicate_object OR unique_violation THEN NULL; END $$;
             GRANT CONNECT ON DATABASE {} TO {name};
             GRANT USAGE ON SCHEMA analytics TO {name};
             GRANT SELECT ON ALL TABLES IN SCHEMA analytics TO {name};
             REVOKE SELECT ON analytics.bi_access FROM {name};",
            self.db
        ))
        .await
        .expect("bi role");
        if let Some(t) = tenant {
            map_bi_role(&o, name, t, units)
                .await
                .unwrap_or_else(|e| panic!("bi mapping: {e}"));
        }
        connect(&self.cfg(name, Some(BI_PASSWORD))).await
    }

    pub async fn app(&self) -> AppPath {
        let c = self.cfg(APP.0, Some(APP.1));
        let host = match &c.get_hosts()[0] {
            tokio_postgres::config::Host::Tcp(h) => h.clone(),
            #[cfg(unix)]
            tokio_postgres::config::Host::Unix(p) => p.display().to_string(),
        };
        let url = format!(
            "host={host} port={} user={} password={} dbname={}",
            c.get_ports().first().copied().unwrap_or(5432),
            APP.0,
            APP.1,
            self.db
        );
        let directory = Arc::new(StaticDirectory::default());
        let m = manifest::tutoring();
        let kernel = Kernel::new(
            KernelConfig {
                shared_url: url,
                databases: BTreeMap::new(),
                pool_size: 2,
                placement_ttl: Duration::from_secs(60),
            },
            kernel::Catalog::from_manifest(m),
            AccessEngine::from_manifest(m).expect("pack policies"),
            directory.clone(),
            Arc::new(SystemClock),
        )
        .expect("kernel")
        .with_manifest(m);
        AppPath {
            client: connect(&c).await,
            kernel,
            directory,
            engine: AccessEngine::from_manifest(m).expect("pack policies"),
        }
    }

    /// Raw rows of one tenant, read by the owner, for the oracle.
    pub async fn tenant_data(&self, cat: &Catalogue, tenant: Uuid) -> TenantData {
        let o = self.owner().await;
        let sc: String = o
            .query_one(
                "SELECT coalesce(schema_name, 'public') FROM public.tenants WHERE id = $1",
                &[&tenant],
            )
            .await
            .expect("placement")
            .get(0);
        assert!(crate::catalogue::is_ident(&sc));
        let mut d = TenantData::default();
        let mut tables: Vec<String> = cat.entities.values().map(|e| e.table.clone()).collect();
        tables.dedup();
        for t in tables {
            let rows = o
                .query(
                    &format!("SELECT to_jsonb(x) FROM {sc}.{t} x WHERE x.tenant_id = $1"),
                    &[&tenant],
                )
                .await
                .expect("read rows");
            let ent = cat.entities.values().find(|e| e.table == t).unwrap();
            let mut out = Vec::new();
            for r in rows {
                let j: serde_json::Value = r.get(0);
                let mut row = Row::new();
                for (k, v) in j.as_object().unwrap() {
                    let ty = ent.columns.get(k).map(|c| c.ty);
                    let v = match (v, ty) {
                        (serde_json::Value::Null, _) => V::Null,
                        (serde_json::Value::String(s), Some(crate::catalogue::Ty::Ts)) => V::Int(
                            chrono::DateTime::parse_from_rfc3339(s)
                                .expect("timestamp")
                                .timestamp(),
                        ),
                        (serde_json::Value::String(s), _) => V::Str(s.clone()),
                        (serde_json::Value::Bool(b), _) => V::Bool(*b),
                        (serde_json::Value::Number(n), _) => V::Int(n.as_i64().unwrap_or_default()),
                        _ => continue, // json columns: no metric reads them
                    };
                    row.insert(k.clone(), v);
                }
                out.push(row);
            }
            d.tables.insert(t, out);
        }
        let z = o
            .query_opt(
                &format!("SELECT value #>> '{{}}' FROM {sc}.config_values WHERE tenant_id = $1 AND key = $2"),
                &[&tenant, &cat.zone_key],
            )
            .await
            .expect("zone");
        d.zone = z.map(|r| r.get(0));
        for r in o
            .query(
                &format!("SELECT ancestor, descendant FROM {sc}.org_closure WHERE tenant_id = $1"),
                &[&tenant],
            )
            .await
            .expect("closure")
        {
            d.closure.push((r.get(0), r.get(1)));
        }
        d
    }

    pub async fn drop(self) {
        let c = connect(&self.admin).await;
        let _ = c
            .batch_execute(&format!("DROP DATABASE IF EXISTS {} WITH (FORCE)", self.db))
            .await;
    }
}

/// Tenants of this database whose placement schema the installed views have no branch for.
pub async fn placement_gaps(owner: &Client) -> Result<Vec<Uuid>, Refusal> {
    Ok(owner
        .query(sql::PLACEMENT_GAPS, &[])
        .await
        .map_err(|e| refuse("metric.placement_unknown", format!("{e:?}")))?
        .iter()
        .map(|r| r.get(0))
        .collect())
}

/// Maps BI login role `name` to `tenant` (and `units`, or the whole tenant). Refused for a tenant this
/// database's views do not cover: one not placed here (`metric.unknown_tenant`; an own-database tenant gets its
/// own install), or one whose placement schema has no branch yet (`metric.placement_gap`), which would give the
/// role an empty dashboard instead of an error. Reinstall the views first.
pub async fn map_bi_role(
    owner: &Client,
    name: &str,
    tenant: Uuid,
    units: Option<&[Uuid]>,
) -> Result<(), Refusal> {
    let placed = owner
        .query_opt(
            "SELECT 1 FROM public.tenants WHERE id = $1 AND placement <> 'own_database'",
            &[&tenant],
        )
        .await
        .map_err(|e| refuse("metric.placement_unknown", format!("{e:?}")))?;
    if placed.is_none() {
        return Err(refuse("metric.unknown_tenant", tenant.to_string()));
    }
    if placement_gaps(owner).await?.contains(&tenant) {
        return Err(refuse("metric.placement_gap", tenant.to_string()));
    }
    owner
        .execute(
            "INSERT INTO analytics.bi_access (role_name, tenant_id, org_units) VALUES ($1, $2, $3)
             ON CONFLICT (role_name) DO UPDATE SET tenant_id = EXCLUDED.tenant_id, org_units = EXCLUDED.org_units",
            &[&name, &tenant, &units.map(|u| u.to_vec())],
        )
        .await
        .map_err(|e| refuse("metric.bi_mapping", format!("{e:?}")))?;
    Ok(())
}

fn out_of(rows: Vec<PgRow>) -> Out {
    let mut o = BTreeMap::new();
    for r in rows {
        let b: Option<NaiveDate> = r.get("bucket");
        let p: Option<String> = r.get("per_key");
        let d: Option<String> = r.try_get("dim").unwrap_or(None);
        let v: i64 = r.get("value");
        o.insert((b, p, d), (v, r.get("num"), r.get("den")));
    }
    o
}

/// The caller's residual for `view` on the metric's policy entity.
pub fn residual_for(engine: &AccessEngine, m: &Metric, tenant: Uuid, who: &Caller) -> Residual {
    let p = who.principal();
    engine
        .residual(
            &m.policy_map,
            TenantId(tenant),
            ActorId(who.actor),
            &p,
            "view",
            chrono::Utc::now().timestamp(),
        )
        .unwrap_or(Residual::Never)
}

fn bind_all(
    first: Vec<Box<dyn ToSql + Sync + Send>>,
    params: Vec<Param>,
) -> Vec<Box<dyn ToSql + Sync + Send>> {
    let mut bound = first;
    for p in params {
        bound.push(match p {
            Param::Uuid(u) => Box::new(u),
            Param::Text(s) => Box::new(s),
            Param::Int8(n) => Box::new(n),
            Param::Uuids(v) => Box::new(v),
        });
    }
    bound
}

/// Ids of the population rows the caller's residual admits, through the compiler's translator, in a kernel
/// tenant transaction as the app role (the differential check against the kernel's list path).
pub async fn residual_ids(
    app: &mut AppPath,
    cat: &Catalogue,
    m: &Metric,
    tenant: Uuid,
    who: &Caller,
) -> Result<Vec<Uuid>, Refusal> {
    let r = residual_for(&app.engine, m, tenant, who);
    let (q, params) = sql::residual_ids(cat, m, &r)?;
    let bound = bind_all(vec![Box::new(tenant)], params);
    let refs: Vec<&(dyn ToSql + Sync)> = bound
        .iter()
        .map(|b| b.as_ref() as &(dyn ToSql + Sync))
        .collect();
    let tx = app
        .client
        .build_transaction()
        .read_only(true)
        .start()
        .await
        .expect("tx");
    tx.execute("SELECT tenant_ctx($1, false)", &[&tenant])
        .await
        .expect("tenant ctx");
    let rows = tx
        .query(&q, &refs)
        .await
        .unwrap_or_else(|e| panic!("residual ids: {e:?}\n{q}"));
    tx.commit().await.expect("commit");
    Ok(rows.iter().map(|r| r.get(0)).collect())
}

/// The tile path: role check, Cedar residual for `view` on the metric's policy entity, the tenant's zone from
/// the kernel's config resolver (default, pack, tenant overlay), then the compiled query in a read-only kernel
/// tenant transaction as the app role.
#[allow(clippy::too_many_arguments)] // spike: one flat call per cut keeps the tests readable
pub async fn app_eval(
    app: &mut AppPath,
    cat: &Catalogue,
    m: &Metric,
    tenant: Uuid,
    who: &Caller,
    grain: Grain,
    dim: Option<&str>,
    mutations: &[Mutation],
) -> Result<Out, Refusal> {
    if !who.roles.iter().any(|r| m.def.access.roles.contains(r)) {
        return Err(refuse("metric.not_visible", m.def.id.clone()));
    }
    if !m.def.grains.contains(&grain) {
        return Err(refuse("metric.undeclared_grain", grain.as_str()));
    }
    let residual = residual_for(&app.engine, m, tenant, who);
    let (q, params) = sql::app_query(cat, m, &residual, dim, mutations)?;
    let zone = app
        .kernel
        .setting(
            &RequestCtx::user(TenantId(tenant), ActorId(who.actor)),
            ConfigKey(crate::catalogue::ZONE_KEY),
        )
        .await
        .map_err(|e| refuse("metric.zone_unresolved", format!("{e:?}")))?;
    let zone = zone
        .as_str()
        .ok_or_else(|| refuse("metric.zone_unresolved", zone.to_string()))?
        .to_string();
    let tx = app
        .client
        .build_transaction()
        .read_only(true)
        .start()
        .await
        .expect("tx");
    tx.execute("SELECT tenant_ctx($1, false)", &[&tenant])
        .await
        .expect("tenant ctx");
    let g = grain.as_str().to_string();
    let bound = bind_all(vec![Box::new(tenant), Box::new(g), Box::new(zone)], params);
    let refs: Vec<&(dyn ToSql + Sync)> = bound
        .iter()
        .map(|b| b.as_ref() as &(dyn ToSql + Sync))
        .collect();
    let rows = tx
        .query(&q, &refs)
        .await
        .unwrap_or_else(|e| panic!("app query {}: {e:?}\n{q}", m.def.id));
    tx.commit().await.expect("commit");
    Ok(out_of(rows))
}

/// The BI path: what a BI tool connected as `bi` sees for one grain (or one dimension cut).
pub async fn bi_eval(
    bi: &Client,
    m: &Metric,
    grain: Grain,
    dim: Option<&str>,
) -> Result<Out, String> {
    let rows = match dim {
        None => bi
            .query(
                &format!(
                    "SELECT bucket, per_key, value, num, den FROM analytics.{} WHERE grain = $1",
                    m.view_name()
                ),
                &[&grain.as_str()],
            )
            .await
            .map_err(|e| format!("{e:?}"))?,
        Some(d) => bi
            .query(&sql::bi_cut(m, grain, d), &[])
            .await
            .map_err(|e| format!("{e:?}"))?,
    };
    Ok(out_of(rows))
}
