//! The app role's properties at the database (GT3, ADR 027 pilot gate): the role the kernel connects as is not a
//! superuser, has no `BYPASSRLS`, owns nothing, cannot create objects and cannot `SET ROLE` to a role that could;
//! RLS is forced on every tenant table in every schema, own-schema placements included. The start-up check refuses each kind of
//! misconfigured role.
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use kernel_api::Reason;
use uuid::Uuid;

use super::fixtures::NOW;
use super::harness::{TestDb, connect};
use crate::{
    AccessEngine, Catalog, FixedClock, Kernel, KernelConfig, KernelError, StaticDirectory,
};

fn kernel_as(url: String) -> Kernel {
    Kernel::new(
        KernelConfig {
            shared_url: url,
            databases: BTreeMap::new(),
            pool_size: 1,
            placement_ttl: Duration::from_secs(60),
        },
        Catalog::builtin(),
        AccessEngine::builtin().expect("policies"),
        Arc::new(StaticDirectory::default()),
        Arc::new(FixedClock(NOW)),
    )
    .expect("kernel")
}

/// An independent oracle: the catalog read directly, not through the kernel's own query.
#[tokio::test]
async fn the_app_role_is_not_superuser_bypassrls_or_an_owner() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let app = connect(&db.app_url(&db.name).parse().unwrap()).await;
    let r = app
        .query_one(
            "SELECT rolsuper, rolbypassrls, rolcreaterole, rolcreatedb FROM pg_roles WHERE rolname = current_user",
            &[],
        )
        .await
        .unwrap();
    let flags: (bool, bool, bool, bool) = (r.get(0), r.get(1), r.get(2), r.get(3));
    assert_eq!(
        flags,
        (false, false, false, false),
        "superuser, bypassrls, createrole, createdb"
    );
    let owned: i64 = app
        .query_one(
            "SELECT (SELECT count(*) FROM pg_class WHERE relowner = r.oid)
                  + (SELECT count(*) FROM pg_namespace WHERE nspowner = r.oid)
                  + (SELECT count(*) FROM pg_proc WHERE proowner = r.oid)
                  + (SELECT count(*) FROM pg_database WHERE datdba = r.oid)
             FROM pg_roles r WHERE r.rolname = current_user",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(owned, 0, "the app role owns objects");
    let k = db.kernel(Arc::new(StaticDirectory::default()), NOW, 1, &[]);
    assert_eq!(k.check_app_role().await, Ok(()));
    drop(k);
    db.drop_all(&[]).await;
}

/// Each kind of role RLS does not hold is refused at start-up, with what is wrong.
#[tokio::test]
async fn the_start_up_check_refuses_roles_that_rls_does_not_hold() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let tag = Uuid::new_v4().simple().to_string();
    let role = |what: &str| format!("probe_{what}_{}", &tag[..12]);
    let (bypass, owner, member, privileged, owner_member) = (
        role("bypass"),
        role("owner"),
        role("member"),
        role("priv"),
        role("ownmem"),
    );
    let (schema_creator, db_creator, creator, creator_member) = (
        role("schcreate"),
        role("dbcreate"),
        role("creator"),
        role("cremem"),
    );
    let dbname = &db.name;
    admin
        .batch_execute(&format!(
            "CREATE ROLE {bypass} LOGIN PASSWORD 'probe' BYPASSRLS;
             CREATE ROLE {owner} LOGIN PASSWORD 'probe';
             CREATE ROLE {privileged} NOLOGIN BYPASSRLS;
             CREATE ROLE {member} LOGIN PASSWORD 'probe' IN ROLE {privileged};
             CREATE TABLE probe_owned (id int); ALTER TABLE probe_owned OWNER TO {owner};
             CREATE ROLE {owner_member} LOGIN PASSWORD 'probe' NOINHERIT IN ROLE {owner};
             CREATE ROLE {schema_creator} LOGIN PASSWORD 'probe'; GRANT CREATE ON SCHEMA public TO {schema_creator};
             CREATE ROLE {db_creator} LOGIN PASSWORD 'probe'; GRANT CREATE ON DATABASE {dbname} TO {db_creator};
             CREATE ROLE {creator} NOLOGIN; GRANT CREATE ON SCHEMA public TO {creator};
             CREATE ROLE {creator_member} LOGIN PASSWORD 'probe' NOINHERIT IN ROLE {creator};"
        ))
        .await
        .unwrap();
    let admin_url = {
        let u = std::env::var("KERNEL_TEST_DB").unwrap();
        format!("{}/{}", u.rsplit_once('/').unwrap().0, db.name)
    };
    for (url, want) in [
        (admin_url, "is a superuser"),
        (db.url_as(&bypass, "probe", &db.name), "has BYPASSRLS"),
        (db.url_as(&owner, "probe", &db.name), "owns 1 relations"),
        // A NOINHERIT member of an owner inherits nothing, but can SET ROLE to it and turn RLS off.
        (
            db.url_as(&owner_member, "probe", &db.name),
            "owns 1 relations",
        ),
        (
            db.url_as(&member, "probe", &db.name),
            "can SET ROLE to 1 superuser or BYPASSRLS role(s)",
        ),
        // What a role creates it owns: CREATE on a schema or on the database is refused too.
        (
            db.url_as(&schema_creator, "probe", &db.name),
            "has CREATE on 1 schema(s)",
        ),
        (
            db.url_as(&db_creator, "probe", &db.name),
            "has CREATE on the database",
        ),
        (
            db.url_as(&creator_member, "probe", &db.name),
            "has CREATE on 1 schema(s)",
        ),
    ] {
        let k = kernel_as(url);
        let r = k.check_app_role().await;
        assert!(
            matches!(&r, Err(KernelError::Config(m)) if m.contains(want)),
            "a role that {want} must be refused: {r:?}"
        );
        // And never ready, even when start-up could not check it.
        assert_eq!(
            k.ready().await,
            Err(KernelError::Unavailable(
                Reason::new("ready.app_role_refused").with("database", "shared")
            )),
            "a role that {want} must never be ready"
        );
    }
    admin
        .batch_execute(&format!(
            "REVOKE CREATE ON SCHEMA public FROM {schema_creator}, {creator};
             REVOKE CREATE ON DATABASE {dbname} FROM {db_creator};
             DROP ROLE {creator_member}; DROP ROLE {creator}; DROP ROLE {db_creator}; DROP ROLE {schema_creator};
             DROP TABLE probe_owned; DROP ROLE {owner_member}; DROP ROLE {member}; DROP ROLE {privileged}; DROP ROLE {owner}; DROP ROLE {bypass};"
        ))
        .await
        .unwrap();
    db.drop_all(&[]).await;
}

/// In every schema the app role can reach, public and own-schema placements alike: each table with a `tenant_id`
/// has RLS enabled and forced and the tenant policy; a table without one is a listed platform table.
#[tokio::test]
async fn rls_is_forced_on_every_tenant_table_in_every_schema() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    admin
        .batch_execute("SELECT kernel_create_tenant_schema('t_probe_placement')")
        .await
        .unwrap();
    let allow: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(include_str!("../../../fitness/allow.yaml")).expect("allow.yaml");
    let platform: Vec<String> = allow["platform_tables"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|e| e["table"].as_str().unwrap().to_string())
        .collect();
    let rows = admin
        .query(
            "SELECT n.nspname::text, c.relname::text, c.relrowsecurity, c.relforcerowsecurity,
                    EXISTS (SELECT 1 FROM pg_attribute a WHERE a.attrelid = c.oid AND a.attname = 'tenant_id' AND NOT a.attisdropped),
                    EXISTS (SELECT 1 FROM pg_policy p WHERE p.polrelid = c.oid AND p.polname = 'tenant_isolation'),
                    has_table_privilege('kernel_app', c.oid, 'SELECT, INSERT, UPDATE, DELETE')
             FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE c.relkind IN ('r', 'p') AND NOT c.relispartition
               AND n.nspname <> 'information_schema' AND n.nspname NOT LIKE 'pg\\_%'",
            &[],
        )
        .await
        .unwrap();
    let in_placement = rows
        .iter()
        .filter(|r| r.get::<_, String>(0) == "t_probe_placement")
        .count();
    assert!(
        in_placement >= 8,
        "the placement schema's tables were not read"
    );
    let mut bad = vec![];
    for r in &rows {
        let (schema, name, rls, forced, tenant, policy, reach): (
            String,
            String,
            bool,
            bool,
            bool,
            bool,
            bool,
        ) = (
            r.get(0),
            r.get(1),
            r.get(2),
            r.get(3),
            r.get(4),
            r.get(5),
            r.get(6),
        );
        if !reach || (schema == "public" && platform.contains(&name)) {
            continue;
        }
        if !(tenant && rls && forced && policy) {
            bad.push(format!(
                "{schema}.{name}: tenant_id={tenant} rls={rls} forced={forced} policy={policy}"
            ));
        }
    }
    db.drop_all(&[]).await;
    assert!(
        bad.is_empty(),
        "tables the app role reaches without forced RLS:\n  {}",
        bad.join("\n  ")
    );
}

/// The functions the app role may execute (PUBLIC by default for every function): the tenant context, the fail-closed
/// predicate, and two owner-side helpers that run as the caller (`SECURITY INVOKER`), so the app role gains nothing
/// by calling them. A new function the app role can execute is a tier-1 decision: list it here.
const APP_EXECUTE: &[&str] = &[
    "current_tenant()",
    "tenant_ctx(uuid,boolean)",
    "tenant_ctx_for(uuid,boolean,boolean)",
    "kernel_protect(regclass)",
    "kernel_create_tenant_schema(text)",
];

/// What the app role can reach around the tenant policy, in every user schema: a policy other than the exact
/// fail-closed one (name, permissive, every role, every command, `tenant_id = current_tenant()` in USING and WITH
/// CHECK), any privilege on a view or materialized view (a view runs as its owner, past RLS), a `SECURITY DEFINER`
/// function, EXECUTE on a function not in [`APP_EXECUTE`], and table privileges other than exactly the ones the app
/// needs (no TRUNCATE, which ignores RLS; no grant option; no column grant but the
/// platform operator's own on `tenants`, ADR 029).
async fn wall_problems(c: &tokio_postgres::Client) -> Vec<String> {
    let user = "n.nspname <> 'information_schema' AND n.nspname NOT LIKE 'pg\\_%'";
    let q = |sql: String| async move {
        c.query(sql.as_str(), &[])
            .await
            .unwrap()
            .iter()
            .map(|r| r.get::<_, String>(0))
            .collect::<Vec<_>>()
    };
    // The audit log's own rows (no tenant), only where no tenant is set (ADR 029): the one other policy.
    let platform_rows = "((tenant_id IS NULL) AND (current_tenant() IS NULL))";
    let mut out = q(format!(
        "SELECT 'policy ' || n.nspname || '.' || t.relname || ': ' || p.polname || ' permissive=' || p.polpermissive
                || ' roles=' || p.polroles::text || ' cmd=' || p.polcmd::text
                || ' using=' || coalesce(pg_get_expr(p.polqual, p.polrelid), '-')
                || ' check=' || coalesce(pg_get_expr(p.polwithcheck, p.polrelid), '-')
         FROM pg_policy p JOIN pg_class t ON t.oid = p.polrelid JOIN pg_namespace n ON n.oid = t.relnamespace
         WHERE {user} AND NOT (n.nspname = 'public' AND t.relname = 'audit_log' AND p.polname = 'platform_rows'
           AND pg_get_expr(p.polqual, p.polrelid) = '{platform_rows}'
           AND pg_get_expr(p.polwithcheck, p.polrelid) = '{platform_rows}')
           AND NOT (p.polname = 'tenant_isolation' AND p.polpermissive AND p.polroles = '{{0}}'
           AND p.polcmd = '*' AND pg_get_expr(p.polqual, p.polrelid) = '(tenant_id = current_tenant())'
           AND pg_get_expr(p.polwithcheck, p.polrelid) = '(tenant_id = current_tenant())')"
    ))
    .await;
    // Exactly these table privileges (effective: direct, through PUBLIC or a role it belongs to): S/I/U/D on a
    // tenant table, SELECT on tenants, kernel_migrations and platform_operators, SELECT/INSERT on accounts, audit_log, platform_values, support_grants,
    // operator_requests and assisted_requests, nothing
    // elsewhere (a partition is reached only through its parent, under the parent's policy). TRUNCATE
    // ignores RLS; REFERENCES and TRIGGER are not the app's business.
    out.extend(
        q(format!(
            "SELECT 'privileges of the app role on ' || n.nspname || '.' || c.relname || ': ' || x.have
                    || ' (want: ' || x.want || ')'
             FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
             CROSS JOIN LATERAL (SELECT
               coalesce((SELECT string_agg(p, ',' ORDER BY p) FROM unnest(ARRAY['DELETE', 'INSERT', 'REFERENCES',
                 'SELECT', 'TRIGGER', 'TRUNCATE', 'UPDATE']) p
                 WHERE has_table_privilege('kernel_app', c.oid, p)), '-') AS have,
               CASE WHEN n.nspname = 'public' AND c.relname IN ('tenants', 'kernel_migrations', 'platform_operators') THEN 'SELECT'
                    WHEN n.nspname = 'public' AND c.relname IN ('accounts', 'audit_log', 'platform_values', 'support_grants', 'operator_requests', 'assisted_requests') THEN 'INSERT,SELECT'
                    WHEN c.relkind IN ('r', 'p') AND NOT c.relispartition AND EXISTS (SELECT 1 FROM pg_attribute a WHERE a.attrelid = c.oid
                      AND a.attname = 'tenant_id' AND NOT a.attisdropped) THEN 'DELETE,INSERT,SELECT,UPDATE'
                    ELSE '-' END AS want) x
             WHERE {user} AND c.relkind IN ('r', 'p', 'v', 'm', 'S', 'f') AND x.have <> x.want"
        ))
        .await,
    );
    out.extend(
        q(format!(
            "SELECT 'grant option for the app role on ' || n.nspname || '.' || c.relname || ': ' || x.privilege_type
             FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
             CROSS JOIN LATERAL aclexplode(c.relacl) x
             WHERE {user} AND x.is_grantable AND x.grantee IN (0, 'kernel_app'::regrole)"
        ))
        .await,
    );
    out.extend(
        q(format!(
            "SELECT 'column grant to the app role on ' || n.nspname || '.' || c.relname || '.' || a.attname || ': '
                    || x.privilege_type
             FROM pg_attribute a JOIN pg_class c ON c.oid = a.attrelid JOIN pg_namespace n ON n.oid = c.relnamespace
             CROSS JOIN LATERAL aclexplode(a.attacl) x
             WHERE {user} AND a.attacl IS NOT NULL AND x.grantee IN (0, 'kernel_app'::regrole)
               AND NOT (n.nspname = 'public' AND c.relname = 'tenants' AND a.attname = 'suspended_at'
                 AND x.privilege_type = 'UPDATE' AND x.grantee = 'kernel_app'::regrole)
               AND NOT (n.nspname = 'public' AND c.relname = 'tenants' AND a.attname IN ('id', 'name', 'environment')
                 AND x.privilege_type = 'INSERT' AND x.grantee = 'kernel_app'::regrole)
               AND NOT (n.nspname = 'public' AND c.relname = 'assisted_requests' AND a.attname IN ('answered_at',
                 'answered_by', 'accepted', 'ends_at', 'ended_at', 'ended_by', 'reason')
                 AND x.privilege_type = 'UPDATE' AND x.grantee = 'kernel_app'::regrole)
               AND NOT (n.nspname = 'public' AND c.relname = 'support_grants' AND a.attname IN ('approved_by',
                 'approved_email', 'starts_at', 'ends_at', 'ended_at', 'ended_by', 'ended_by_operator')
                 AND x.privilege_type = 'UPDATE' AND x.grantee = 'kernel_app'::regrole)
               AND NOT (n.nspname = 'public' AND c.relname = 'operator_requests' AND a.attname IN ('approved_by',
                 'approved_email', 'approved_at', 'lapses_at', 'ended_at', 'ended_by', 'used_at')
                 AND x.privilege_type = 'UPDATE' AND x.grantee = 'kernel_app'::regrole)
               AND NOT (n.nspname = 'public' AND c.relname = 'platform_operators' AND a.attname IN ('id', 'issuer',
                 'subject', 'email', 'role', 'request_id')
                 AND x.privilege_type = 'INSERT' AND x.grantee = 'kernel_app'::regrole)
               AND NOT (n.nspname = 'public' AND c.relname = 'platform_operators' AND a.attname = 'removed_at'
                 AND x.privilege_type = 'UPDATE' AND x.grantee = 'kernel_app'::regrole)"
        ))
        .await,
    );
    out.extend(
        q(format!(
            "SELECT 'view the app role reaches: ' || n.nspname || '.' || c.relname
             FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE {user} AND c.relkind IN ('v', 'm')
               AND has_table_privilege('kernel_app', c.oid, 'SELECT, INSERT, UPDATE, DELETE, TRUNCATE, REFERENCES, TRIGGER')"
        ))
        .await,
    );
    out.extend(
        q(format!(
            "SELECT CASE WHEN p.prosecdef THEN 'SECURITY DEFINER function: ' ELSE 'unlisted function the app role executes: ' END
                    || n.nspname || '.' || p.oid::regprocedure::text
             FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
             WHERE {user} AND (p.prosecdef OR (has_function_privilege('kernel_app', p.oid, 'EXECUTE')
               AND NOT (p.oid::regprocedure::text = ANY ($1))))"
        ).replace("$1", &format!("ARRAY[{}]", APP_EXECUTE.iter().map(|f| format!("'{f}'")).collect::<Vec<_>>().join(", "))))
        .await,
    );
    out
}

/// The app role reaches tenant rows only through the exact tenant policy: no other policy, view, `SECURITY DEFINER`
/// function or unlisted function, in public and in a placement (the schema-level twin of
/// `tests::migration_schema`, on the database as migrated). Planted cases prove each query reports.
#[tokio::test]
async fn the_app_role_reaches_rows_only_through_the_exact_tenant_policy() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    admin
        .batch_execute("SELECT kernel_create_tenant_schema('t_wall_probe')")
        .await
        .unwrap();
    let clean = wall_problems(&admin).await;
    admin
        .batch_execute(
            "CREATE POLICY open_rows ON t_wall_probe.jobs USING (true);
             DROP POLICY tenant_isolation ON trail;
             CREATE POLICY tenant_isolation ON trail USING (tenant_id = current_tenant()) WITH CHECK (true);
             DROP POLICY platform_rows ON audit_log;
             CREATE POLICY platform_rows ON audit_log USING (tenant_id IS NULL);
             CREATE VIEW jobs_all AS SELECT * FROM jobs; GRANT SELECT ON jobs_all TO kernel_app;
             CREATE FUNCTION peek() RETURNS bigint LANGUAGE sql SECURITY DEFINER AS $$ SELECT count(*) FROM jobs $$;
             REVOKE EXECUTE ON FUNCTION peek() FROM PUBLIC;
             CREATE FUNCTION helper() RETURNS int LANGUAGE sql AS $$ SELECT 1 $$;
             GRANT TRUNCATE ON jobs TO kernel_app;
             GRANT UPDATE (name) ON tenants TO kernel_app;
             GRANT SELECT ON t_wall_probe.trail TO kernel_app WITH GRANT OPTION;",
        )
        .await
        .unwrap();
    let planted = wall_problems(&admin).await;
    db.drop_all(&[]).await;
    assert!(
        clean.is_empty(),
        "the app role reaches rows around the tenant policy:\n  {}",
        clean.join("\n  ")
    );
    for want in [
        "policy t_wall_probe.jobs: open_rows",
        "policy public.trail: tenant_isolation",
        "policy public.audit_log: platform_rows",
        "view the app role reaches: public.jobs_all",
        "SECURITY DEFINER function: public.peek()",
        "unlisted function the app role executes: public.helper()",
        "privileges of the app role on public.jobs: DELETE,INSERT,SELECT,TRUNCATE,UPDATE",
        "column grant to the app role on public.tenants.name: UPDATE",
        "grant option for the app role on t_wall_probe.trail: SELECT",
    ] {
        assert!(
            planted.iter().any(|p| p.starts_with(want)),
            "planted {want:?} not reported: {planted:?}"
        );
    }
}
