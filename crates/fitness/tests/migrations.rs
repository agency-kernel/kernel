//! GT1: every table the migrations create is a tenant table (a `tenant_id` column and `kernel_protect`, which
//! forces RLS with the fail-closed policy) or a platform table on the allow-list (`allow.yaml`
//! `platform_tables`). The database-level twin is `kernel::tests::catalogue` (pg_class, policies, grants).
//! GT12: migrations change schema only: no INSERT, UPDATE, DELETE, MERGE, TRUNCATE or COPY on a tenant table
//! outside a function body (data repairs are audited commands, not migrations).
use std::collections::BTreeSet;

use fitness::*;

/// Removes `$$ … $$` bodies of `CREATE [OR REPLACE] FUNCTION` (code defined, not run, by the migration);
/// `DO $$ … $$` blocks run, so they are kept.
fn without_function_bodies(sql: &str) -> String {
    let re = regex::Regex::new(r"(?is)CREATE\s+(OR\s+REPLACE\s+)?FUNCTION.*?\$\$.*?\$\$").unwrap();
    re.replace_all(sql, "CREATE FUNCTION /* body */")
        .to_string()
}

fn without_comments(sql: &str) -> String {
    regex::Regex::new(r"(?m)--.*$")
        .unwrap()
        .replace_all(sql, "")
        .to_string()
}

struct Tables {
    tenant: BTreeSet<String>,
    other: BTreeSet<String>,
    protected: BTreeSet<String>,
}

fn tables(migrations: &[(String, String)]) -> Tables {
    let create = regex::Regex::new(r"(?is)CREATE TABLE IF NOT EXISTS (\w+) \((.*?)\n\)").unwrap();
    let protect = regex::Regex::new(r"kernel_protect\('(\w+)'\)").unwrap();
    let tenant_col = regex::Regex::new(r"(?m)^\s*tenant_id uuid NOT NULL").unwrap();
    let mut t = Tables {
        tenant: BTreeSet::new(),
        other: BTreeSet::new(),
        protected: BTreeSet::new(),
    };
    for (_, sql) in migrations {
        let sql = without_comments(sql);
        for c in create.captures_iter(&sql) {
            if tenant_col.is_match(&c[2]) {
                t.tenant.insert(c[1].to_string());
            } else {
                t.other.insert(c[1].to_string());
            }
        }
        t.protected
            .extend(protect.captures_iter(&sql).map(|c| c[1].to_string()));
    }
    t
}

/// Every migration, and the migrate role's ledger table, which the runner creates before them.
fn migrations() -> Vec<(String, String)> {
    files(&root().join("crates/kernel/migrations"), &["sql"])
        .into_iter()
        .chain([root().join("crates/kernel/src/migrate_ledger.sql")])
        .map(|f| (rel(&f), read(&f)))
        .collect()
}

fn platform_tables() -> BTreeSet<String> {
    AllowList::load().extra["platform_tables"]
        .as_sequence()
        .expect("allow.yaml platform_tables")
        .iter()
        .map(|e| {
            assert!(
                e["reason"].as_str().is_some_and(|r| r.len() > 10),
                "platform table without a reason: {e:?}"
            );
            e["table"].as_str().unwrap().to_string()
        })
        .collect()
}

fn gt1_problems(m: &[(String, String)]) -> Vec<String> {
    let t = tables(m);
    let platform = platform_tables();
    let mut out = vec![];
    for x in t.other.difference(&platform) {
        out.push(format!("{x}: no tenant_id and not a listed platform table"));
    }
    for x in t.tenant.difference(&t.protected) {
        out.push(format!(
            "{x}: tenant table without kernel_protect (forced RLS, policy)"
        ));
    }
    for x in platform.difference(&t.other) {
        out.push(format!(
            "{x}: listed as a platform table but not created (stale)"
        ));
    }
    out
}

fn gt12_problems(m: &[(String, String)]) -> Vec<String> {
    let tenant = tables(m).tenant;
    let dml = regex::Regex::new(
        r"(?i)\b(INSERT\s+INTO|UPDATE|DELETE\s+FROM|MERGE\s+INTO|TRUNCATE(?:\s+TABLE)?|COPY)\s+(?:ONLY\s+)?(?:public\.)?(\w+)",
    )
    .unwrap();
    let mut out = vec![];
    for (file, sql) in m {
        let code = without_function_bodies(&without_comments(sql));
        for c in dml.captures_iter(&code) {
            if tenant.contains(&c[2]) {
                out.push(format!(
                    "{file}: {} {} changes tenant data",
                    c[1].to_uppercase(),
                    &c[2]
                ));
            }
        }
    }
    out
}

#[test]
fn gt1_every_table_is_a_protected_tenant_table_or_a_listed_platform_table() {
    let m = migrations();
    assert!(tables(&m).tenant.len() >= 8, "tables were not read");
    let p = gt1_problems(&m);
    assert!(p.is_empty(), "GT1:\n  {}", p.join("\n  "));
}

#[test]
fn gt1_reports_broken_migrations() {
    let mut m = migrations();
    m.push((
        "9999_broken.sql".into(),
        "CREATE TABLE IF NOT EXISTS notes (\n  id uuid NOT NULL,\n  body text\n);\n\
         CREATE TABLE IF NOT EXISTS tags (\n  tenant_id uuid NOT NULL,\n  id uuid NOT NULL\n);\n"
            .into(),
    ));
    let p = gt1_problems(&m);
    assert_eq!(
        p,
        [
            "notes: no tenant_id and not a listed platform table",
            "tags: tenant table without kernel_protect (forced RLS, policy)"
        ]
    );
}

#[test]
fn gt12_migrations_change_schema_only() {
    let p = gt12_problems(&migrations());
    assert!(p.is_empty(), "GT12:\n  {}", p.join("\n  "));
}

#[test]
fn gt12_reports_a_data_change_in_a_migration() {
    let mut m = migrations();
    m.push((
        "9999_backfill.sql".into(),
        "UPDATE occurrences SET status = 'done' WHERE ends_at < now();\n\
         DO $$ BEGIN DELETE FROM public.reports WHERE body = '{}'; END $$;\n\
         CREATE OR REPLACE FUNCTION f() RETURNS void LANGUAGE sql AS $$ DELETE FROM trail $$;\n"
            .into(),
    ));
    let p = gt12_problems(&m);
    assert_eq!(
        p,
        [
            "9999_backfill.sql: UPDATE occurrences changes tenant data",
            "9999_backfill.sql: DELETE FROM reports changes tenant data"
        ]
    );
}
