//! The public residual renderer (`Residual::to_sql`, `Residual::to_text`): the same renderer as the kernel's own
//! builders, written into a caller's query. The rows it admits is checked against Cedar in `cedar_property`
//! (both paths, every case); these are the target's own rules, without a database.
use kernel_api::{ActorId, TenantId};
use uuid::Uuid;

use super::fixtures::NOW;
use crate::KernelError;
use crate::access::{
    AccessEngine, PrincipalInfo, Residual, SqlColumn, SqlParam, SqlTarget, render,
};
use crate::catalog::{AccessMap, Attr, Catalog};
use crate::db::Param;
use crate::query::Binder;

fn map() -> AccessMap {
    Catalog::builtin()
        .table("occurrences")
        .unwrap()
        .access
        .clone()
        .unwrap()
}

/// Residual of a policy set over the occurrence table, without TPE (bodies name only the resource and literals).
fn residual(policies: &str) -> Residual {
    let schema = crate::schema::cedar_schema(&Catalog::builtin());
    let eng = AccessEngine::unvalidated(&schema, policies).unwrap();
    eng.residual_without_tpe(&map()).unwrap()
}

const SITE: &str = "7d2c7a52-4c3e-4a43-9a56-0b6f1f4c5b11";
const TUTOR: &str = "1b0e0c55-5d2e-4f43-8a0a-3a1f2f6d9c22";

/// One policy set that reaches every rendered shape that binds a value or reads a closure.
fn mixed() -> Residual {
    residual(&format!(
        r#"permit (principal, action, resource) when {{ resource.site in OrgUnit::"{SITE}" && resource.status == "planned" }};
           permit (principal, action, resource) when {{ [User::"{TUTOR}"].contains(resource.provider) && resource.starts_at > 5 }};
           forbid (principal, action, resource) unless {{ resource.substitute != User::"{TUTOR}" }};"#
    ))
}

fn prefixed(a: &Attr) -> Result<SqlColumn, KernelError> {
    Ok(SqlColumn {
        sql: format!("b.{}", a.column),
        nullable: a.nullable,
    })
}

fn own_closure(t: &'static str) -> Result<String, KernelError> {
    Ok(t.to_string())
}

fn target(tenant: &str, before: usize) -> SqlTarget<'_> {
    SqlTarget {
        tenant,
        params_before: before,
        column: &prefixed,
        closure: &own_closure,
    }
}

/// Placeholders `$n` in order of first appearance.
fn placeholders(sql: &str) -> Vec<usize> {
    let mut out = vec![];
    let b = sql.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'$' {
            let j = (i + 1..b.len())
                .find(|&j| !b[j].is_ascii_digit())
                .unwrap_or(b.len());
            if let Ok(n) = sql[i + 1..j].parse::<usize>()
                && !out.contains(&n)
            {
                out.push(n);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

#[test]
fn identity_target_is_the_kernels_own_rendering() {
    let r = mixed();
    let Residual::Conditional(c) = &r else {
        panic!("expected a condition: {r:?}")
    };
    let t = TenantId(Uuid::new_v4());
    let mut b = Binder::new(t);
    let own = render(c, &mut b).unwrap();
    let own_params = b.into_params();
    let public = r.to_sql(&SqlTarget::identity("$1", 1)).unwrap();
    assert_eq!(public.sql, own);
    let as_param: Vec<Param> = public
        .params
        .into_iter()
        .map(|p| match p {
            SqlParam::Uuid(u) => Param::Uuid(u),
            SqlParam::Text(s) => Param::Text(s),
            SqlParam::Int8(n) => Param::Int8(n),
            SqlParam::UuidArray(v) => Param::UuidArray(v),
            SqlParam::TextArray(v) => Param::TextArray(v),
        })
        .collect();
    assert_eq!(format!("{:?}", &own_params[1..]), format!("{as_param:?}"));
}

#[test]
fn residual_placeholders_follow_the_targets_own() {
    let r = mixed();
    for before in [1, 3, 7] {
        let out = r.to_sql(&target("$1", before)).unwrap();
        let mut seen = placeholders(&out.sql);
        seen.retain(|n| *n != 1);
        let want: Vec<usize> = (before + 1..=before + out.params.len()).collect();
        assert_eq!(
            seen, want,
            "residual placeholder numbering ignores the {before} parameters bound before it: {}",
            out.sql
        );
    }
}

#[test]
fn tenant_placeholder_must_be_bound_before_the_residual() {
    let r = mixed();
    for bad in ["$4", "$0", "$01", "1", "$", "$1 OR true", "tenant_id", ""] {
        let res = r.to_sql(&target(bad, 3));
        assert!(
            matches!(res, Err(KernelError::AccessShape(_))),
            "tenant placeholder {bad:?} accepted: {res:?}"
        );
    }
    let ok = r.to_sql(&target("$2", 3)).unwrap();
    assert!(
        ok.sql.contains("WHERE tenant_id = $2 AND"),
        "closure sub-select without the target's tenant: {}",
        ok.sql
    );
    // Even a residual that needs no closure refuses a bad tenant: the rule does not depend on the shape.
    assert!(Residual::Always.to_sql(&target("$9", 1)).is_err());
}

#[test]
fn every_attribute_reads_the_targets_column() {
    let out = mixed().to_sql(&target("$1", 1)).unwrap();
    for col in [
        "site_id",
        "status",
        "provider_id",
        "substitute_id",
        "starts_at",
    ] {
        let bare = out.sql.matches(col).count();
        let mapped = out.sql.matches(&format!("b.{col}")).count();
        assert!(
            bare > 0 && bare == mapped,
            "{col} read unmapped: {}",
            out.sql
        );
    }
}

#[test]
fn an_attribute_without_a_column_refuses_the_residual() {
    let refuse = |a: &Attr| -> Result<SqlColumn, KernelError> {
        if a.column == "provider_id" {
            Err(KernelError::AccessShape("no column".into()))
        } else {
            prefixed(a)
        }
    };
    let empty = |_: &Attr| -> Result<SqlColumn, KernelError> {
        Ok(SqlColumn {
            sql: " ".into(),
            nullable: false,
        })
    };
    for column in [
        &refuse as &dyn Fn(&Attr) -> Result<SqlColumn, KernelError>,
        &empty,
    ] {
        let t = SqlTarget {
            tenant: "$1",
            params_before: 1,
            column,
            closure: &own_closure,
        };
        let res = mixed().to_sql(&t);
        assert!(
            matches!(res, Err(KernelError::AccessShape(_))),
            "a residual rendered with an attribute the target has no column for: {res:?}"
        );
    }
}

#[test]
fn an_optional_attribute_keeps_its_null_check_whatever_the_target_says() {
    let lying = |a: &Attr| -> Result<SqlColumn, KernelError> {
        Ok(SqlColumn {
            sql: format!("b.{}", a.column),
            nullable: false,
        })
    };
    let t = SqlTarget {
        tenant: "$1",
        params_before: 1,
        column: &lying,
        closure: &own_closure,
    };
    let r = residual(&format!(
        r#"permit (principal, action, resource) unless {{ resource.substitute == User::"{TUTOR}" }};"#
    ));
    let out = r.to_sql(&t).unwrap();
    assert!(
        out.sql.contains("b.substitute_id IS NULL"),
        "optional attribute rendered without its NULL check: {}",
        out.sql
    );
}

#[test]
fn always_and_never_are_constants() {
    let t = target("$1", 1);
    assert_eq!(
        Residual::Always.to_sql(&t).unwrap(),
        crate::access::ResidualSql {
            sql: "TRUE".into(),
            params: vec![]
        }
    );
    assert_eq!(Residual::Never.to_sql(&t).unwrap().sql, "FALSE");
    assert_eq!(Residual::Always.to_text(), "always");
    assert_eq!(Residual::Never.to_text(), "never");
}

#[test]
fn text_shows_what_the_residual_asks() {
    let txt = mixed().to_text();
    for part in [
        format!(r#"site_id in [OrgUnit::"{SITE}"] (through org_closure)"#),
        r#"status == "planned""#.to_string(),
        format!(r#"[User::"{TUTOR}"].contains(provider_id)"#),
        "starts_at > 5".to_string(),
        format!(r#"substitute_id != User::"{TUTOR}""#),
    ] {
        assert!(txt.contains(&part), "{part} missing from {txt}");
    }
    // The pack's coordinator: their scope, as text.
    let eng = AccessEngine::builtin().unwrap();
    let unit = Uuid::new_v4();
    let p = PrincipalInfo::single("coordinator", vec![unit], vec![]);
    let r = eng
        .residual(
            &map(),
            TenantId(Uuid::new_v4()),
            ActorId(Uuid::new_v4()),
            &p,
            "view",
            NOW,
        )
        .unwrap();
    assert!(r.to_text().contains(&unit.to_string()), "{}", r.to_text());
    // Strings are escaped: a value cannot close its quotes in the text.
    let r = residual(r#"permit (principal, action, resource) when { resource.status == "a\"b" };"#);
    assert!(r.to_text().contains(r#""a\"b""#), "{}", r.to_text());
}

/// A condition on another record (blueprint `access.readers`) belongs to the kernel's own queries: another renderer has
/// no such table, and refuses instead of leaving the condition out.
#[test]
fn a_condition_on_another_record_is_refused_outside_the_kernel() {
    use crate::access::Cond;
    let has = Cond::Option {
        column: "modes",
        value: "remote".into(),
        unset: true,
    };
    let c = Residual::Conditional(Cond::Parent {
        column: "person_id",
        table: "individuals",
        id: "id",
        tenant: "tenant_id",
        inner: Box::new(has.clone()),
    });
    for r in [c, Residual::Conditional(has)] {
        let res = r.to_sql(&target("$1", 1));
        let refused = matches!(res, Err(KernelError::AccessShape(_)));
        assert!(refused, "a condition LEFT OUT: {res:?}");
    }
}
