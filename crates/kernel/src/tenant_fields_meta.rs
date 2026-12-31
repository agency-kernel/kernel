//! The fields a tenant adds, as a client is offered them (`/v1/meta`, an export's columns): only those the caller may
//! read on some row. A field they may not is absent, and to name it answers as a field that does not exist (ADR 038).
use kernel_api::{Dir, ListQuery, Op, PortResult, RequestCtx, Value};
use manifest::FieldRules;
use uuid::Uuid;

use crate::records::text_of;
use crate::tenant_fields::{Def, name};
use crate::{Kernel, KernelError, Session};

/// The member of a record, and of a write, that holds the tenant's fields by code.
pub const MEMBER: &str = crate::tenant_fields::PREFIX;

/// One field of a tenant's own.
#[derive(Debug, Clone, PartialEq)]
pub struct TenantField {
    /// `x.<code>`, its name in configuration.
    pub name: String,
    pub code: String,
    pub ty: String,
    /// In the language asked, else the default one.
    pub label: String,
    pub required: bool,
    /// The record's own person may answer it themself.
    pub by_person: bool,
    pub rules: FieldRules,
    pub choices: Option<Choices>,
    /// The choices the caller sees, in their own order (at most a list page of them).
    pub options: Vec<TenantOption>,
    /// What a list filters it by (`docs/filters.md`).
    pub operators: Vec<&'static str>,
}

/// One choice of a tenant's field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenantOption {
    pub value: Uuid,
    /// What a condition compares: it never changes, unlike the label.
    pub code: String,
    pub label: String,
    /// Shown where a record still holds it, never taken anew.
    pub retired: bool,
}

/// Where a choice is taken from: the rows of `table` whose `column` is `list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choices {
    pub table: &'static str,
    pub column: &'static str,
    pub list: Uuid,
}

impl Kernel {
    /// The fields of `table` a tenant added that the caller may read on some of its rows, in the tenant's order.
    pub async fn tenant_fields(
        &self,
        ctx: &RequestCtx,
        table: &str,
        locale: Option<&str>,
    ) -> PortResult<Vec<TenantField>> {
        let t = self.exposed(table)?;
        let s = self.open(ctx, false).await?;
        let read = async {
            let mut out = vec![];
            for d in self.tenant_defs_offered(&s, ctx, t).await? {
                let options = match d.list {
                    Some(list) => self.options_of(&s, ctx, list, locale).await?,
                    None => vec![],
                };
                out.push((d, options));
            }
            Ok(out)
        }
        .await;
        let defs = self.finish(s, read).await?;
        let mut out = Vec::with_capacity(defs.len());
        for (d, options) in defs {
            let Def {
                code,
                ty,
                label,
                mut labels,
                required,
                by_person,
                rules,
                list,
                ..
            } = d;
            let choices = match list {
                Some(list) => {
                    let v = self.catalog.list_values()?;
                    Some(Choices {
                        table: v.table,
                        column: v.to,
                        list,
                    })
                }
                None => None,
            };
            out.push(TenantField {
                name: name(&code),
                options,
                operators: crate::filter::own_operators(&ty),
                code,
                ty,
                label: locale.and_then(|l| labels.remove(l)).unwrap_or(label),
                required,
                by_person,
                rules,
                choices,
            });
        }
        Ok(out)
    }
    /// The choices of `list` the caller sees, a list page of them at most: of a longer list, those that may still be
    /// picked before the retired ones.
    pub(crate) async fn options_of(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        list: Uuid,
        locale: Option<&str>,
    ) -> Result<Vec<TenantOption>, KernelError> {
        let from = self.catalog.list_values()?;
        let t = self.exposed(from.table)?;
        let mut q = ListQuery::default().filter(from.to, Op::Eq, Value::Uuid(list));
        if let Some(by) = &t.list.default_sort {
            q = q.order(by, Dir::Asc);
        }
        q.limit = Some(self.limits.list.max);
        let lc = t.lifecycle.as_ref();
        let mut rows = self.s_list(s, ctx, from.table, q.clone()).await?;
        let max = self.limits.list.max as usize;
        if let Some(lc) = lc.filter(|_| rows.len() >= max) {
            let live = Value::Text(lc.initial.clone());
            rows.retain(|r| r.get(&lc.field) != Some(&live));
            let mut first = self
                .s_list(s, ctx, from.table, q.filter(&lc.field, Op::Eq, live))
                .await?;
            first.append(&mut rows);
            first.truncate(max);
            rows = first;
        }
        Ok(rows
            .iter()
            .filter_map(|r| {
                let Some(Value::Uuid(value)) = r.get(t.id_column) else {
                    return None;
                };
                let own = match (r.get("labels"), locale) {
                    (Some(Value::Json(j)), Some(l)) => j[l].as_str().map(str::to_string),
                    _ => None,
                };
                Some(TenantOption {
                    value: *value,
                    code: text_of(r, "code").unwrap_or_default(),
                    label: own.or_else(|| text_of(r, "label")).unwrap_or_default(),
                    retired: lc
                        .is_some_and(|lc| text_of(r, &lc.field).as_ref() != Some(&lc.initial)),
                })
            })
            .collect())
    }
}
