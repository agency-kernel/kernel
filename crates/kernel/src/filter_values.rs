//! The values a filter offers, read from the records (ADR 039 decision 7): those the rows of a list hold in one field,
//! narrowed by the list's other filters (a linked parent filter is one of them), each with its number of rows.
//!
//! They are read as the list itself is, by [`Kernel::browse`]: only rows the reader sees count, and a value held only by
//! hidden rows is absent. A reference to a record the reader cannot see is absent too. An internal field gives
//! the values of the rows on which the reader reads it, as the list shows them (`query::cond_col`, ADR 004 field masks).
use kernel_api::{ListQuery, Reason, RequestCtx};
use serde::Serialize;
use std::time::{Duration, Instant};

use crate::access::Residual;
use crate::catalog::{SqlType, Table};
use crate::filter::{Compiled, target};
use crate::query::{self, Count, LabelMask, Lookup};
use crate::{Kernel, KernelError, Session};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Asked {
    pub field: String,
    /// Part of a text, or of a referenced record's display.
    pub find: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InUse {
    /// A text, an option's code, `true` or `false`, or the id of a record.
    pub value: String,
    /// A referenced record's display. A client words an option itself, from the metadata.
    pub label: Option<String>,
    pub count: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Values {
    pub items: Vec<InUse>,
    pub more: bool,
}

/// `field` holds one of a declared list of codes, or the state of the record.
fn has_options(t: &Table, field: &str) -> bool {
    t.rules.get(field).is_some_and(|r| !r.options.is_empty())
        || t.lifecycle.as_ref().is_some_and(|l| l.field == field)
}

impl Asked {
    /// A field the list filters by, with values to pick from; a search only of what the server words.
    pub(crate) fn check(&self, t: &Table, find_min: u32) -> Result<(), KernelError> {
        let field = self.field.as_str();
        let refused = |code| Err(KernelError::Invalid(Reason::new(code).with("field", field)));
        let options = has_options(t, field);
        let picked = t.column(field).is_some_and(|c| match c.ty {
            SqlType::Text | SqlType::Bool => true,
            SqlType::Uuid | SqlType::Jsonb => options || target(t, field).is_some(),
            _ => false,
        }) || t
            .lookups
            .iter()
            .any(|k| k.name == field && k.ty == SqlType::Text && !k.instant && !k.list);
        if !picked || !t.list.filter.iter().any(|f| f == field) {
            return refused("list.not_filterable");
        }
        let Some(find) = &self.find else {
            return Ok(());
        };
        if options || t.column(field).is_some_and(|c| c.ty == SqlType::Bool) {
            return refused("filter.not_searchable");
        }
        if crate::folded::letters(find) < find_min as usize {
            return Err(KernelError::Invalid(
                Reason::new("filter.find_too_short")
                    .with("field", field)
                    .with("min", find_min),
            ));
        }
        Ok(())
    }
}

impl Kernel {
    /// The values `asked` for among the rows of `list` (a query, its filter and the rows the reader sees).
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn values_in_use(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        (q, filter, view): (&ListQuery, Option<&Compiled<'_>>, &Residual),
        asked: &Asked,
        (limit, offset): (Option<u32>, u32),
        read: (&[Count<'_>], &[Lookup<'_>], &[LabelMask<'_>]),
    ) -> Result<Values, KernelError> {
        let lim = self.limits.filter_values;
        let field = asked.field.as_str();
        // A code is not what the reader reads: a looked-up choice is no more searched than the list's own.
        if let Some(k) = t.lookups.iter().find(|k| k.name == field)
            && let Some(f) = k.field
            && asked.find.is_some()
            && has_options(self.exposed(k.table)?, f)
        {
            return Err(KernelError::Invalid(
                Reason::new("filter.not_searchable").with("field", field),
            ));
        }
        let far = match target(t, field) {
            Some(n) => {
                let far = self.exposed(n)?;
                Some((far, self.residual(s, ctx, far, "view")?))
            }
            None => None,
        };
        let size = limit.unwrap_or(lim.page).min(lim.page);
        let find = asked.find.as_deref().map(str::trim);
        let far = far.as_ref().map(|(x, r)| (*x, r));
        let page = (size, offset);
        let built =
            query::values_in_use(t, ctx.tenant, filter, q, view, field, far, find, page, read)?;
        s.tx.query(&query::time_limit(ctx.tenant, lim.ms)).await?;
        let from = Instant::now();
        let rows = match s.tx.query(&built).await {
            Err(KernelError::Db(_)) if from.elapsed() >= Duration::from_millis(lim.ms.into()) => {
                let r = Reason::new("filter.values_too_slow");
                return Err(KernelError::Unavailable(r.with("field", field)));
            }
            r => r?,
        };
        let items = rows.iter().take(size as usize).map(|r| InUse {
            value: r.get(0),
            label: r.get(1),
            count: r.get(2),
        });
        Ok(Values {
            items: items.collect(),
            more: rows.len() > size as usize,
        })
    }
}
