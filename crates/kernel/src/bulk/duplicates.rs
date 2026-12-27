//! The duplicate rule of an import (blueprint `import`): a row equal, in every field the agency lists, to an earlier row
//! of its file that passed, or to a record the importer sees. A row leaving one of them empty is no duplicate. A record
//! the importer does not see is never told of: the row is judged as if it did not exist.
use kernel_api::{Reason, RequestCtx, Uuid};
use serde_json::Value as J;

use super::{Item, Spec};
use crate::catalog::Table;
use crate::db::Param;
use crate::{Kernel, KernelError, Session, query};

/// What a row holds in `fields`, as compared: trimmed and without case. `None` when it leaves one empty.
fn key(item: &Item, fields: &[String]) -> Option<Vec<String>> {
    fields
        .iter()
        .map(|f| match item.fields.get(f) {
            Some(J::String(v)) if !v.trim().is_empty() => Some(v.trim().to_lowercase()),
            _ => None,
        })
        .collect()
}

impl Kernel {
    /// The fields the agency compares an import of `t` by; none when it compares nothing.
    pub(super) async fn duplicate_fields(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<Vec<String>, KernelError> {
        let Some(i) = &t.import else {
            return Ok(vec![]);
        };
        let v = self
            .setting_in_str(&s.tx, ctx.tenant, &i.duplicates)
            .await?;
        Ok(v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| f.as_str().map(String::from))
            .collect())
    }

    /// Refuses the row `at` of an import when it is a duplicate. `spec.results` holds the rows before it.
    pub(super) async fn check_duplicate(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        spec: &Spec,
        at: usize,
        fields: &[String],
    ) -> Result<(), KernelError> {
        let (Some(i), Some(mine)) = (&t.import, key(&spec.items[at], fields)) else {
            return Ok(());
        };
        if mine.is_empty() {
            return Ok(());
        }
        let earlier = spec
            .items
            .iter()
            .zip(&spec.results)
            .position(|(x, r)| r.refused.is_empty() && key(x, fields).as_ref() == Some(&mine));
        if let Some(first) = earlier {
            return Err(KernelError::Refused(
                Reason::new(&i.refused).with("like_item", first),
            ));
        }
        let mut b = query::Binder::new(ctx.tenant);
        let mut sql = format!(
            "SELECT p.{id} FROM {table} p WHERE p.{tenant} = {this}",
            id = t.id_column,
            table = t.name,
            tenant = t.tenant_column,
            this = query::Binder::TENANT,
        );
        for (f, v) in fields.iter().zip(&mine) {
            // The columns are the declaration's (`allowed` is checked against the blueprint at load), never a caller's.
            let c = t.column(f).ok_or(KernelError::NotFound)?.name;
            let v = b.bind(Param::Text(v.clone()));
            sql.push_str(&format!(
                " AND lower(btrim(p.{c}::text)) = lower({v}::text)"
            ));
        }
        let held: Vec<Uuid> =
            s.tx.query(&b.finish(sql))
                .await?
                .iter()
                .map(|r| r.get(0))
                .collect();
        let compared: Vec<&str> = fields.iter().map(String::as_str).collect();
        match self.sees_one(s, ctx, t, &held, &compared).await? {
            true => Err(KernelError::Refused(Reason::new(&i.refused))),
            false => Ok(()),
        }
    }
}
