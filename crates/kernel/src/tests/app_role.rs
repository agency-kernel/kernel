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
