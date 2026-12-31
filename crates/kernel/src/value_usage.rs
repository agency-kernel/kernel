//! Where a value a tenant owns (a record that other records name: an option, a reference item) or a field is used
//! (k-value-usage): read before it is renamed, retired or removed. The configuration's uses come from
//! [`manifest::usage`]; the records and saved views are counted here.
//!
//! - Asked only by who may edit the value (anyone else gets "not found", as for a missing one), or some record of
//!   the field's entity.
//! - A record counts only when the caller sees it, and one that names the value in an internal field only for who reads
//!   that field on every row: a count never tells what a list would not.
//! - A module that is off for the tenant is not there: asking about its entity is refused, and what its records hold
//!   is not counted (none, as for a hidden field), whatever rows it left behind.
//! - Saved views are counted for the whole tenant, never named: a colleague's own view is theirs.
use kernel_api::{PortResult, Reason, RequestCtx, TenantId, Uuid, Value};
use manifest::Manifest;
use manifest::usage::{Use, uses};
use serde::Serialize;

use crate::access::Residual;
use crate::catalog::Table;
use crate::query::{self, Holds};
use crate::{Kernel, KernelError, Session, db};

/// One field that can hold the value, and what uses it there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldUsage {
    pub entity: String,
    pub field: String,
    /// Records the caller sees that hold the value; none when the field is hidden from them or its module is off.
    pub records: Option<i64>,
    pub uses: Vec<Use>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Usage {
    pub fields: Vec<FieldUsage>,
    /// Saved views whose filter, columns or sort name it.
    pub views: i64,
}

impl Kernel {
    async fn counted(&self, s: &Session, q: &query::Built) -> Result<i64, KernelError> {
        let rows = s.tx.query(q).await?;
        Ok(rows.first().map_or(0, |r| r.get::<_, i64>(0)))
    }

    /// The records of `t` the caller sees with what `holds` asks in `field`; none when the field is hidden from them or
    /// the module of `t` is off.
    async fn holders(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        field: &str,
        holds: Holds,
    ) -> Result<Option<i64>, KernelError> {
        if !self.module_on(&s.tx, ctx.tenant, t).await? {
            return Ok(None);
        }
        if t.internal.contains(&field) && !self.internal_everywhere(s, ctx, t)? {
            return Ok(None);
        }
        let view = self.residual(s, ctx, t, "view")?;
        let q = query::count_holding(t, ctx.tenant, field, holds, &view)?;
        Ok(Some(self.counted(s, &q).await?))
    }

    async fn views_naming(
        &self,
        s: &Session,
        tenant: TenantId,
        entity: Option<&str>,
        what: &str,
    ) -> Result<i64, KernelError> {
        let q = query::count_views_naming(self.internal("saved_views")?, tenant, entity, what)?;
        self.counted(s, &q).await
    }

    /// Where the record `id` of `entity` is used as a value.
    pub async fn value_usage(
        &self,
        ctx: &RequestCtx,
        m: &Manifest,
        entity: &str,
        id: Uuid,
    ) -> PortResult<Usage> {
        let s = self.open(ctx, false).await?;
        let r = async {
            let b = blueprint(m, entity)?;
            let t = self.exposed(&b.table)?;
            self.module_gate(&s.tx, ctx.tenant, t).await?;
            // Its editor sees it too: `edit` alone is not a right to read.
            for action in ["view", "edit"] {
                let may = self.residual(&s, ctx, t, action)?;
                let q = query::select_by_id(t, ctx.tenant, id, &may)?;
                if s.tx.query(&q).await?.is_empty() {
                    return Err(KernelError::NotFound);
                }
            }
            let q = query::select_by_id(t, ctx.tenant, id, &Residual::Always)?;
            let row = s.tx.query(&q).await?;
            let value = db::decode(t, row.first().ok_or(KernelError::NotFound)?)?;
            let mut fields = vec![];
            for holder in &m.blueprints {
                for f in holder
                    .fields
                    .iter()
                    .filter(|f| f.ref_to.as_deref() == Some(entity))
                {
                    let ht = self.exposed(&holder.table)?;
                    // A condition on the choice compares its code, copied beside the id.
                    let code = f.source.as_ref().and_then(|x| x.code.as_deref());
                    let of =
                        code.and_then(|c| holder.read_model.labels.iter().find(|l| l.name == c));
                    let text = of.and_then(|l| crate::text_of(&value, l.field.as_deref()?));
                    let mut found = uses(m, &holder.entity, &f.name, None);
                    if let (Some(c), Some(v)) = (code, text) {
                        found.extend(uses(m, &holder.entity, c, Some(&v)));
                    }
                    found.sort();
                    found.dedup();
                    fields.push(FieldUsage {
                        entity: holder.entity.clone(),
                        field: f.name.clone(),
                        records: self.holders(&s, ctx, ht, &f.name, Holds::Ref(id)).await?,
                        uses: found,
                    });
                }
            }
            // A pack without option lists has no such choice.
            if let Ok(values) = self.catalog.list_values()
                && values.table == t.name
                && let Some(Value::Uuid(list)) = value.get(values.to)
            {
                for holder in &m.blueprints {
                    let ht = self.exposed(&holder.table)?;
                    for (field, records) in
                        self.tenant_fields_holding(&s, ctx, ht, *list, id).await?
                    {
                        fields.push(FieldUsage {
                            entity: holder.entity.clone(),
                            field,
                            records,
                            uses: vec![],
                        });
                    }
                }
            }
            let views = self
                .views_naming(&s, ctx.tenant, None, &id.to_string())
                .await?;
            Ok(Usage { fields, views })
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Where `field` of `entity` is used, whatever its value. `records`: those the caller sees with a value in it.
    pub async fn field_usage(
        &self,
        ctx: &RequestCtx,
        m: &Manifest,
        entity: &str,
        field: &str,
    ) -> PortResult<Usage> {
        let s = self.open(ctx, false).await?;
        let r = async {
            let b = blueprint(m, entity)?;
            let t = self.exposed(&b.table)?;
            self.module_gate(&s.tx, ctx.tenant, t).await?;
            if self.residual(&s, ctx, t, "edit")? == Residual::Never {
                return Err(KernelError::Forbidden);
            }
            // One the agency added: how many records hold a value, before who reads or answers it widens (ADR 038).
            let added = match crate::tenant_fields::names_one(t, field) {
                true => self.holding_added(&s, ctx, t, field).await?,
                false => None,
            };
            if b.field(field).is_none() && added.is_none() {
                return Err(KernelError::Invalid(
                    Reason::new("field.unknown").with("field", field),
                ));
            }
            let records = match added {
                Some(n) => Some(n),
                None => self.holders(&s, ctx, t, field, Holds::Any).await?,
            };
            let views = self
                .views_naming(&s, ctx.tenant, Some(t.name), field)
                .await?;
            Ok(Usage {
                fields: vec![FieldUsage {
                    entity: entity.into(),
                    field: field.into(),
                    records,
                    uses: uses(m, entity, field, None),
                }],
                views,
            })
        }
        .await;
        Ok(self.finish(s, r).await?)
    }
}

fn blueprint<'m>(m: &'m Manifest, entity: &str) -> Result<&'m manifest::Blueprint, KernelError> {
    m.blueprints
        .iter()
        .find(|b| b.entity == entity)
        .ok_or_else(|| KernelError::Invalid(Reason::new("entity.unknown").with("entity", entity)))
}
