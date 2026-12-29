//! Placement router (ADR 003 §2.3 and §4): which pool serves a tenant. Placement is read from the control-plane
//! `tenants` table into an in-app cache, refreshed on a TTL. The cache only picks the database pool: the schema and
//! the write freeze come from the live row, read by `tenant_ctx` inside each transaction (spike S1c).
use std::collections::{BTreeMap, HashMap};
use std::sync::RwLock;
use std::time::{Duration, Instant};

use deadpool_postgres::Pool;
use kernel_api::TenantId;
use kernel_api::messaging::Environment;
use uuid::Uuid;

use crate::{DbResult, KernelError};

pub const SHARED: &str = "shared";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    Shared,
    /// Own schema in the shared database.
    Schema(String),
    /// Own database (pool key from configuration), optionally with its own schema.
    Database {
        key: String,
        schema: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub location: Location,
    /// False while the tenant is being moved: reads continue at the old location, writes are refused.
    pub writable: bool,
    /// A test tenant (ADR 023): the test API is allowed for it.
    pub test: bool,
    /// The tenant's environment: decides which channel modes it may reach (docs/messaging.md).
    pub environment: Environment,
    /// Suspended by the platform (ADR 029): background work skips it. The database refuses it in any case.
    pub suspended: bool,
}

impl Place {
    /// The `search_path` the database sets for this placement (`tenant_ctx`): the tenant's schema only, never
    /// with `public` as a fallback. Kept here for tests and reports; the kernel does not send it.
    pub fn search_path(&self) -> String {
        match &self.location {
            Location::Schema(s)
            | Location::Database {
                schema: Some(s), ..
            } => s.clone(),
            _ => "public".into(),
        }
    }
    pub(crate) fn pool_key(&self) -> &str {
        match &self.location {
            Location::Database { key, .. } => key,
            _ => SHARED,
        }
    }
}

fn ident(s: Option<String>, what: &str) -> Result<String, KernelError> {
    let s = s.ok_or_else(|| KernelError::Config(format!("placement needs {what}")))?;
    let ok = !s.is_empty()
        && s.len() < 64
        && s.chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if ok {
        Ok(s)
    } else {
        Err(KernelError::Config(format!("bad {what}: {s}")))
    }
}

/// Parses one `tenants` row. Unknown placements are an error, so the tenant is unreachable (fail closed).
pub(crate) fn parse_place(
    placement: &str,
    schema: Option<String>,
    database: Option<String>,
) -> Result<Place, KernelError> {
    let at = |schema: Option<String>, database: Option<String>| -> Result<Location, KernelError> {
        Ok(match (schema, database) {
            (None, None) => Location::Shared,
            (Some(s), None) => Location::Schema(ident(Some(s), "schema")?),
            (s, d) => Location::Database {
                key: ident(d, "database key")?,
                schema: s.map(|s| ident(Some(s), "schema")).transpose()?,
            },
        })
    };
    Ok(match placement {
        "shared" => Place {
            location: Location::Shared,
            writable: true,
            test: false,
            environment: Environment::Production,
            suspended: false,
        },
        "own_schema" => Place {
            location: Location::Schema(ident(schema, "schema")?),
            writable: true,
            test: false,
            environment: Environment::Production,
            suspended: false,
        },
        "own_database" => Place {
            location: Location::Database {
                key: ident(database, "database key")?,
                schema: schema.map(|s| ident(Some(s), "schema")).transpose()?,
            },
            writable: true,
            test: false,
            environment: Environment::Production,
            suspended: false,
        },
        "moving" => Place {
            location: at(schema, database)?,
            writable: false,
            test: false,
            environment: Environment::Production,
            suspended: false,
        },
        other => return Err(KernelError::Config(format!("unknown placement {other}"))),
    })
}

pub(crate) struct Router {
    pools: BTreeMap<String, Pool>,
    ttl: Duration,
    cache: RwLock<(Option<Instant>, HashMap<TenantId, Place>)>,
}

/// Control-plane read. `tenants` is not a tenant table; it is readable by the app role and holds no tenant data.
pub(crate) const LOAD_PLACEMENTS: &str = "SELECT id, placement, schema_name, database_key, environment, suspended_at IS NOT NULL FROM tenants";

impl Router {
    pub(crate) fn new(pools: BTreeMap<String, Pool>, ttl: Duration) -> Result<Self, KernelError> {
        if !pools.contains_key(SHARED) {
            return Err(KernelError::Config("the shared pool is required".into()));
        }
        Ok(Self {
            pools,
            ttl,
            cache: RwLock::new((None, HashMap::new())),
        })
    }

    pub(crate) async fn refresh(&self) -> Result<(), KernelError> {
        let c = self.pools[SHARED]
            .get()
            .await
            .map_err(|e| KernelError::Db(format!("pool: {e}")))?;
        let rows = c.query(LOAD_PLACEMENTS, &[]).await.db()?;
        let mut m = HashMap::with_capacity(rows.len());
        for r in rows {
            let id: Uuid = r.get(0);
            // A bad row makes that tenant unreachable, not the whole platform.
            if let Ok(mut p) = parse_place(r.get::<_, &str>(1), r.get(2), r.get(3)) {
                // An unknown environment makes the tenant unreachable (fail closed), never production by default.
                let Some(env) = Environment::parse(r.get::<_, &str>(4)) else {
                    continue;
                };
                p.test = env == Environment::Test;
                p.environment = env;
                p.suspended = r.get(5);
                m.insert(TenantId(id), p);
            }
        }
        *self
            .cache
            .write()
            .map_err(|_| KernelError::Db("placement cache poisoned".into()))? =
            (Some(Instant::now()), m);
        Ok(())
    }

    fn cached(&self, t: TenantId) -> Result<(bool, Option<Place>), KernelError> {
        let g = self
            .cache
            .read()
            .map_err(|_| KernelError::Db("placement cache poisoned".into()))?;
        let fresh = g.0.is_some_and(|at| at.elapsed() < self.ttl);
        Ok((fresh, g.1.get(&t).cloned()))
    }

    /// Pool, `search_path` and write permission for a tenant. Unknown tenants are refused.
    pub(crate) async fn route(&self, t: TenantId) -> Result<(&Pool, Place), KernelError> {
        let (fresh, place) = self.cached(t)?;
        let place = match (fresh, place) {
            (true, Some(p)) => p,
            _ => {
                self.refresh().await?;
                self.cached(t)?.1.ok_or(KernelError::UnknownTenant)?
            }
        };
        let pool = self.pools.get(place.pool_key()).ok_or_else(|| {
            KernelError::Config(format!("no pool for database key {}", place.pool_key()))
        })?;
        Ok((pool, place))
    }

    /// Whether the rows of a tenant with an open session live in the shared database, from the copy that session was
    /// opened by. Never asks the database: whoever holds a connection may not wait for a second one (check-own-1).
    pub(crate) fn in_shared_db(&self, t: TenantId) -> Result<bool, KernelError> {
        let place = self.cached(t)?.1.ok_or(KernelError::UnknownTenant)?;
        Ok(!matches!(place.location, Location::Database { .. }))
    }

    /// How old a server's copy of platform data may be.
    pub(crate) fn ttl(&self) -> Duration {
        self.ttl
    }

    /// Every open tenant the placement cache knows (dispatchers visit them one by one: no query crosses tenants).
    pub(crate) fn tenants(&self) -> Result<Vec<TenantId>, KernelError> {
        self.known(|p| !p.suspended)
    }

    /// [`Router::tenants`] with the suspended ones, for the platform operator.
    pub(crate) fn every(&self) -> Result<Vec<TenantId>, KernelError> {
        self.known(|_| true)
    }

    fn known(&self, keep: impl Fn(&Place) -> bool) -> Result<Vec<TenantId>, KernelError> {
        let g = self
            .cache
            .read()
            .map_err(|_| KernelError::Db("placement cache poisoned".into()))?;
        let mut v: Vec<TenantId> =
            g.1.iter()
                .filter(|(_, p)| keep(p))
                .map(|(t, _)| *t)
                .collect();
        v.sort();
        Ok(v)
    }

    /// The shared database's pool: platform data (`accounts`) lives there.
    pub(crate) fn shared(&self) -> &Pool {
        &self.pools[SHARED]
    }

    /// Every database pool (readiness checks each one).
    pub(crate) fn pools(&self) -> impl Iterator<Item = (&str, &Pool)> {
        self.pools.iter().map(|(k, p)| (k.as_str(), p))
    }

    #[cfg(test)]
    pub(crate) fn pool(&self, key: &str) -> &Pool {
        &self.pools[key]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_placements_and_fails_closed() {
        assert_eq!(
            parse_place("shared", None, None).unwrap().search_path(),
            "public"
        );
        let p = parse_place("own_schema", Some("tenant_big".into()), None).unwrap();
        assert_eq!(p.search_path(), "tenant_big");
        assert!(p.writable);
        let p = parse_place("own_database", None, Some("eu".into())).unwrap();
        assert_eq!(p.pool_key(), "eu");
        let p = parse_place("moving", Some("tenant_big".into()), None).unwrap();
        assert!(!p.writable);
        assert_eq!(p.location, Location::Schema("tenant_big".into()));
        assert!(parse_place("elsewhere", None, None).is_err());
        assert!(parse_place("own_schema", None, None).is_err());
        assert!(parse_place("own_schema", Some("x; drop table y".into()), None).is_err());
        assert!(parse_place("own_schema", Some("Public".into()), None).is_err());
    }
}
