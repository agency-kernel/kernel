//! The platform transaction reaches no tenant record, and only listed, active operators sign in. Every refusal comes
//! after the positive case on the same data (GQ1).
use std::collections::BTreeSet;
use std::sync::Arc;

use uuid::Uuid;

use super::tx::PlatformTx;
use super::{Operator, static_sql};
use crate::catalog::Catalog;
use crate::tests::fixtures::*;
use crate::tests::harness::TestDb;
use crate::{Kernel, StaticDirectory};

const ISS: &str = "https://id.example.test";

async fn add_operator(admin: &tokio_postgres::Client, subject: &str, role: &str) -> Uuid {
    let id = Uuid::new_v4();
    admin
        .execute(
            "INSERT INTO platform_operators (id, issuer, subject, email, role) VALUES ($1, $2, $3, $4, $5)",
            &[&id, &ISS, &subject, &format!("{subject}@example.test"), &role],
        )
        .await
        .expect("operator");
    id
}

fn kernel(db: &TestDb) -> Kernel {
    db.kernel(Arc::new(StaticDirectory::default()), NOW, 1, &[])
}

async fn code(k: &Kernel, issuer: &str, subject: &str) -> String {
    match k.operator_sign_in(issuer, subject).await {
        Ok(o) => format!("let in as {}", o.email()),
        Err(e) => e.reason().code,
    }
}

/// Every tenant table, read inside the platform transaction on a pooled connection a tenant just used, answers no rows.
#[tokio::test]
async fn a_platform_transaction_reads_no_tenant_row() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let a = seed_tenant(&admin, "public").await;
    add_tenant(&admin, a.id.0, "shared", None, None).await;
    let k = kernel(&db);
    let tables = Catalog::builtin().tenant_table_names();
    let mut seeded = 0;
    // One connection in the pool: the platform transaction gets the one this tenant read ran on.
    let tenant = k.begin(a.id, false).await.expect("tenant transaction");
    for t in &tables {
        let n: i64 = tenant
            .raw()
            .query_one(&format!("SELECT count(*) FROM {t}"), &[])
            .await
            .expect("count")
            .get(0);
        seeded += i64::from(n > 0);
    }
    tenant.commit().await.expect("commit");
    assert!(seeded >= 2, "the tenant has rows to find ({seeded} tables)");
    let tx = PlatformTx::read(k.router.shared()).await.expect("platform");
    for t in &tables {
        let sql: &'static str =
            Box::leak(format!("SELECT count(*) FROM public.{t}").into_boxed_str());
        let n: i64 = tx.query(sql, &[]).await.expect("count")[0].get(0);
        assert_eq!(n, 0, "PLATFORM TRANSACTION READ TENANT ROWS of {t}");
    }
    tx.commit().await.expect("commit");
    db.drop_all(&[]).await;
}

/// The statements a platform transaction runs name platform tables only.
#[test]
fn platform_statements_name_no_tenant_table() {
    let tables: BTreeSet<String> = Catalog::builtin().tenant_table_names();
    let named = |sql: &str| -> Vec<String> {
        let words: BTreeSet<&str> = sql
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .collect();
        tables
            .iter()
            .filter(|t| words.contains(t.as_str()))
            .cloned()
            .collect()
    };
    assert!(!named("SELECT 1 FROM public.trail").is_empty());
    for sql in static_sql() {
        assert_eq!(named(sql), Vec::<String>::new(), "{sql}");
    }
}

#[tokio::test]
async fn only_a_listed_active_operator_signs_in() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let id = add_operator(&admin, "op-1", "support").await;
    // A person with a tenant account is no operator.
    admin
        .execute(
            "INSERT INTO accounts (id, issuer, subject) VALUES ($1, $2, 'member-1')",
            &[&Uuid::new_v4(), &ISS],
        )
        .await
        .unwrap();
    let k = kernel(&db);
    let o = k.operator_sign_in(ISS, "op-1").await.expect("operator");
    assert_eq!((o.id(), o.role()), (id, "support"));
    for (iss, sub) in [
        (ISS, "member-1"),
        (ISS, "nobody"),
        ("https://other.example.test", "op-1"),
        ("", ""),
    ] {
        assert_eq!(
            code(&k, iss, sub).await,
            "platform.not_operator",
            "{iss} {sub} is no operator"
        );
    }
    admin
        .execute("UPDATE platform_operators SET removed_at = now()", &[])
        .await
        .unwrap();
    assert_eq!(
        code(&k, ISS, "op-1").await,
        "platform.not_operator",
        "a removed operator got in"
    );
    db.drop_all(&[]).await;
}

#[tokio::test]
async fn the_operators_list_needs_the_view_action() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    for (s, r) in [
        ("b", "read_only"),
        ("a", "platform_admin"),
        ("c", "support"),
    ] {
        add_operator(&admin, s, r).await;
    }
    admin
        .execute(
            "UPDATE platform_operators SET removed_at = now() WHERE subject = 'c'",
            &[],
        )
        .await
        .unwrap();
    let k = kernel(&db);
    let by = k.operator_sign_in(ISS, "b").await.unwrap();
    let emails: Vec<String> = k
        .operators(&by)
        .await
        .unwrap()
        .into_iter()
        .map(|o| o.email)
        .collect();
    assert_eq!(
        emails,
        ["a@example.test", "b@example.test"],
        "removed ones left out, by email"
    );
    let forged = Operator {
        role: "owner".into(),
        ..by
    };
    assert_eq!(
        k.operators(&forged).await.map_err(|e| e.reason().code),
        Err("platform.not_allowed".into()),
        "the operators list answered a role without the view action"
    );
    db.drop_all(&[]).await;
}

/// The app role holds no table-wide write on operators (the guard checks its column grants); the database refuses a
/// role the policies do not know.
#[tokio::test]
async fn the_app_role_has_no_free_write_on_operators() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let privileges: Vec<String> = admin
        .query(
            "SELECT privilege_type::text FROM information_schema.role_table_grants \
             WHERE grantee = 'kernel_app' AND table_name = 'platform_operators' ORDER BY 1",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(
        privileges,
        ["SELECT"],
        "app role privileges on the operators table"
    );
    let e = admin
        .execute(
            "INSERT INTO platform_operators (id, issuer, subject, email, role) \
             VALUES (gen_random_uuid(), 'i', 's', 'e', 'owner')",
            &[],
        )
        .await
        .expect_err("an unknown role is refused");
    assert_eq!(
        e.as_db_error().and_then(|d| d.constraint()),
        Some("platform_operators_role")
    );
    db.drop_all(&[]).await;
}
