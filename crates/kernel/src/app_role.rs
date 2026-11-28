//! The app role's properties (GT3, ADR 027 "Enforcement"): the role the api and worker connect as must not be a
//! superuser, must not have `BYPASSRLS`, must not own any relation, schema, function or the database (an owner is
//! exempt from RLS unless forced, can disable it and can change policies), and must not be able to `SET ROLE` to a
//! role that is any of these, and must not be able to create objects (`CREATE` on the database or on a schema,
//! itself or through a role it can `SET ROLE` to): what it creates it owns. [`Kernel::check_app_role`] runs at start-up of both roles: a misconfigured URL (the
//! owner's, say) stops the process instead of serving with RLS out of the way.
use kernel_api::Reason;

use crate::{DbResult, Kernel, KernelError};

/// One row for the connected role. Every count is over user objects only (no system catalogs). Ownership counts
/// through every role the connected one is a member of (`MEMBER`, not `USAGE`): a `NOINHERIT` member of an owner
/// inherits nothing but can still `SET ROLE` to it and turn RLS off.
pub(crate) const APP_ROLE_PROPERTIES: &str = "
SELECT r.rolname::text,
       r.rolsuper,
       r.rolbypassrls,
       (SELECT count(*) FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
         WHERE n.nspname <> 'information_schema' AND n.nspname NOT LIKE 'pg\\_%'
           AND pg_catalog.pg_has_role(r.oid, c.relowner, 'MEMBER')),
       (SELECT count(*) FROM pg_catalog.pg_namespace n
         WHERE n.nspname <> 'information_schema' AND n.nspname NOT LIKE 'pg\\_%'
           AND pg_catalog.pg_has_role(r.oid, n.nspowner, 'MEMBER')),
       (SELECT count(*) FROM pg_catalog.pg_proc p JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace
         WHERE n.nspname <> 'information_schema' AND n.nspname NOT LIKE 'pg\\_%'
           AND pg_catalog.pg_has_role(r.oid, p.proowner, 'MEMBER')),
       (SELECT pg_catalog.pg_has_role(r.oid, d.datdba, 'MEMBER') FROM pg_catalog.pg_database d
         WHERE d.datname = pg_catalog.current_database()),
       (SELECT count(*) FROM pg_catalog.pg_roles m
         WHERE m.oid <> r.oid AND pg_catalog.pg_has_role(r.oid, m.oid, 'MEMBER') AND (m.rolsuper OR m.rolbypassrls)),
       (SELECT count(*) FROM pg_catalog.pg_namespace n
         WHERE n.nspname <> 'information_schema' AND n.nspname NOT LIKE 'pg\\_%'
           AND EXISTS (SELECT 1 FROM pg_catalog.pg_roles m
                        WHERE pg_catalog.pg_has_role(r.oid, m.oid, 'MEMBER')
                          AND pg_catalog.has_schema_privilege(m.oid, n.oid, 'CREATE'))),
       EXISTS (SELECT 1 FROM pg_catalog.pg_roles m
                WHERE pg_catalog.pg_has_role(r.oid, m.oid, 'MEMBER')
                  AND pg_catalog.has_database_privilege(m.oid, pg_catalog.current_database(), 'CREATE'))
FROM pg_catalog.pg_roles r WHERE r.rolname = current_user";

/// What is wrong with a role, from its [`APP_ROLE_PROPERTIES`] row; empty when nothing is.
pub(crate) fn problems(
    superuser: bool,
    bypassrls: bool,
    owned: [i64; 3],
    owns_database: bool,
    privileged_member_of: i64,
    create_on_schemas: i64,
    create_on_database: bool,
) -> Vec<String> {
    let mut out = vec![];
    if superuser {
        out.push("is a superuser".to_string());
    }
    if bypassrls {
        out.push("has BYPASSRLS".to_string());
    }
    for (n, what) in owned.into_iter().zip(["relations", "schemas", "functions"]) {
        if n > 0 {
            out.push(format!(
                "owns {n} {what} (itself or through a role it can SET ROLE to)"
            ));
        }
    }
    if owns_database {
        out.push("owns the database (itself or through a role it can SET ROLE to)".to_string());
    }
    if privileged_member_of > 0 {
        out.push(format!(
            "can SET ROLE to {privileged_member_of} superuser or BYPASSRLS role(s)"
        ));
    }
    if create_on_schemas > 0 {
        out.push(format!(
            "has CREATE on {create_on_schemas} schema(s) (itself or through a role it can SET ROLE to)"
        ));
    }
    if create_on_database {
        out.push(
            "has CREATE on the database (itself or through a role it can SET ROLE to)".to_string(),
        );
    }
    out
}

/// The connected role's problems, as one message (`None`: none).
pub(crate) async fn problems_in(c: &tokio_postgres::Client) -> Result<Option<String>, KernelError> {
    let r = c.query_one(APP_ROLE_PROPERTIES, &[]).await.db()?;
    let name: String = r.get(0);
    let p = problems(
        r.get(1),
        r.get(2),
        [r.get(3), r.get(4), r.get(5)],
        r.get::<_, Option<bool>>(6).unwrap_or(false),
        r.get(7),
        r.get(8),
        r.get(9),
    );
    Ok((!p.is_empty()).then(|| format!("the app role {name} {}", p.join(", "))))
}

impl Kernel {
    /// Refuses to run as a role RLS does not hold (see the module), on every database this kernel routes to. A
    /// database that cannot be reached is `ready.database_unreachable` (retry later); a bad role is a
    /// configuration error.
    pub async fn check_app_role(&self) -> Result<(), KernelError> {
        for (key, pool) in self.router.pools() {
            let c = pool.get().await.map_err(|_| {
                KernelError::Unavailable(
                    Reason::new("ready.database_unreachable").with("database", key),
                )
            })?;
            if let Some(p) = problems_in(&c).await? {
                return Err(KernelError::Config(format!(
                    "database {key}: {p}; connect as the restricted app role (ADR 027)"
                )));
            }
        }
        Ok(())
    }
}
