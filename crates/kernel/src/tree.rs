//! The nodes of a kernel closure (blueprint `tree`, the org tree): a node created through the record paths gets
//! its closure rows in the same write, and its parent never changes afterwards.
//!
//! Walls (tier 1): the rows are added in the create's transaction, after the insert and before the create
//! condition is checked, so a policy on the closure judges the new node where it will sit, and a refused create
//! leaves no row behind. The ancestors are read from the caller's tenant only (RLS and the bound `$1`); a parent
//! the tenant's closure does not hold is "not found", like an unknown reference. The parent is fixed once created
//! for every writer (plain updates, commands, cascades): a move is refused, so the closure never needs a rewrite
//! and no chain can loop.
use kernel_api::{Reason, Record, RequestCtx, Value};
use uuid::Uuid;

use crate::catalog::Table;
use crate::db::Param;
use crate::query::Built;
use crate::{KernelError, Session};

/// The node's self link in the org closure.
const ORG_SELF: &str =
    "INSERT INTO org_closure (tenant_id, ancestor, descendant) VALUES ($1, $2, $2)";

/// Every ancestor of the parent `$2` (the parent's self link included).
const ORG_ANCESTORS: &str =
    "SELECT ancestor FROM org_closure WHERE tenant_id = $1 AND descendant = $2";

/// The node `$2` under the ancestor `$3`.
const ORG_LINK: &str =
    "INSERT INTO org_closure (tenant_id, ancestor, descendant) VALUES ($1, $3, $2)";

/// The org-unit table (the org closure's nodes) and the kind of its root, as in its blueprint: a network holds sites.
pub(crate) const UNITS: &str = "org_units";
pub(crate) const ROOT_KIND: &str = "network";
/// The unit without a parent, made with its tenant only: the record paths refuse one (`org_unit.parent_required`).
const ORG_ROOT: &str = "INSERT INTO org_units (tenant_id, id, kind, name) VALUES ($1, $2, $3, $4)";

/// Fixed statements of this module (lint test).
pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![ORG_ROOT, ORG_SELF, ORG_ANCESTORS, ORG_LINK]
}

fn built(ctx: &RequestCtx, sql: &str, rest: Vec<Param>) -> Built {
    let mut params = vec![Param::Uuid(ctx.tenant.0)];
    params.extend(rest);
    Built {
        sql: sql.to_string(),
        params,
    }
}

/// Adds the root of a new tenant's org tree, with its closure row (the platform's `create_tenant` only).
pub(crate) async fn add_root(
    s: &Session,
    ctx: &RequestCtx,
    t: &Table,
    id: Uuid,
    fields: &Record,
) -> Result<(), KernelError> {
    let part = |f: &str| Param::Text(crate::text_of(fields, f).unwrap_or_default());
    let rest = vec![Param::Uuid(id), part("kind"), part("name")];
    s.tx.query(&built(ctx, ORG_ROOT, rest)).await?;
    add_node(s, ctx, t, id, fields).await
}

/// Adds the closure rows of the node `id` just inserted into `t` (nothing for a table that is not a tree).
pub(crate) async fn add_node(
    s: &Session,
    ctx: &RequestCtx,
    t: &Table,
    id: Uuid,
    fields: &Record,
) -> Result<(), KernelError> {
    let Some(tree) = &t.tree else {
        return Ok(());
    };
    let (own, ancestors, link) = match tree.closure {
        "org_closure" => (ORG_SELF, ORG_ANCESTORS, ORG_LINK),
        other => {
            return Err(KernelError::Config(format!(
                "{}: no node statements for closure {other}",
                t.name
            )));
        }
    };
    s.tx.query(&built(ctx, own, vec![Param::Uuid(id)])).await?;
    match fields.get(tree.parent) {
        None | Some(Value::Null) => Ok(()),
        Some(Value::Uuid(p)) => {
            let rows =
                s.tx.query(&built(ctx, ancestors, vec![Param::Uuid(*p)]))
                    .await?;
            if rows.is_empty() {
                // A parent this tenant's tree does not hold: "not found", like an unknown reference.
                return Err(KernelError::NotFound);
            }
            for row in &rows {
                let a: Uuid = row.get(0);
                s.tx.query(&built(ctx, link, vec![Param::Uuid(id), Param::Uuid(a)]))
                    .await?;
            }
            Ok(())
        }
        Some(_) => Err(KernelError::Invalid(
            Reason::new("field.wrong_type")
                .with("field", tree.parent)
                .with("expected", "uuid"),
        )),
    }
}

/// Refuses a write that would change a node's parent (`field.not_updatable`), whoever writes it.
pub(crate) fn parent_fixed(t: &Table, cur: &Record, fields: &Record) -> Result<(), KernelError> {
    let Some(tree) = &t.tree else {
        return Ok(());
    };
    match fields.get(tree.parent) {
        Some(v) if cur.get(tree.parent).unwrap_or(&Value::Null) != v => Err(KernelError::Invalid(
            Reason::new("field.not_updatable").with("field", tree.parent),
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units() -> Table {
        crate::Catalog::from_manifest(manifest::tutoring())
            .table("org_units")
            .unwrap()
            .clone()
    }

    /// The guard every writer meets (`Kernel::apply`): a changed parent is refused, the same parent or no parent in
    /// the write passes, and a table that is not a tree is left alone.
    #[test]
    fn a_node_keeps_its_parent() {
        let t = units();
        assert!(
            t.tree.is_some(),
            "org_units is the org closure's node table"
        );
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let cur = Record::from([("parent_id".into(), Value::Uuid(a))]);
        let moved = Record::from([("parent_id".into(), Value::Uuid(b))]);
        match parent_fixed(&t, &cur, &moved) {
            Err(KernelError::Invalid(r)) => assert_eq!(r.code, "field.not_updatable"),
            other => panic!("a move must be refused: {other:?}"),
        }
        let to_root = Record::from([("parent_id".into(), Value::Null)]);
        assert!(parent_fixed(&t, &cur, &to_root).is_err(), "nor made a root");
        let root = Record::from([("parent_id".into(), Value::Null)]);
        assert!(parent_fixed(&t, &root, &moved).is_err(), "nor a root moved");
        let same = Record::from([("parent_id".into(), Value::Uuid(a))]);
        assert!(parent_fixed(&t, &cur, &same).is_ok());
        let rename = Record::from([("name".into(), Value::Text("x".into()))]);
        assert!(parent_fixed(&t, &cur, &rename).is_ok());
        let other = crate::Catalog::from_manifest(manifest::tutoring())
            .table("ref_items")
            .unwrap()
            .clone();
        assert!(parent_fixed(&other, &cur, &moved).is_ok(), "not a tree");
    }
}
