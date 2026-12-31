//! Fields a change empties (blueprint `clears`): a person who comes back has no exit date or reason any more. Nothing
//! here names an entity or a field.
//!
//! - **One place.** [`Kernel::apply`] is the only update of a blueprint row (plain updates and commands, whoever
//!   writes), and it empties them in the same statement. A create has nothing to come back from.
//! - **What is sent for them is dropped.** A form sends back the values it showed: the change wins.
//! - **The writer learns nothing.** A field hidden from them is emptied as any other; its old value is in the record's
//!   history where the blueprint keeps it, for those who read that.
use std::borrow::Cow;

use kernel_api::{ListQuery, Op, Record, RequestCtx, Value};

use crate::automations::run::filter_plan;
use crate::catalog::Table;
use crate::{Kernel, KernelError, Session, command, query};

impl Kernel {
    /// `fields`, a write over `cur`, with what it changes ending where the blueprint's `lands` says.
    pub(crate) async fn with_lands<'a>(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        cur: &Record,
        fields: &'a Record,
    ) -> Result<Cow<'a, Record>, KernelError> {
        let is = |r: &Record, f: &str, v: &str| matches!(r.get(f), Some(Value::Text(x)) if x == v);
        let steps = (t.lands.iter())
            .filter(|l| is(cur, &l.field, &l.from) && is(fields, &l.field, &l.to))
            .collect::<Vec<_>>();
        let mut out = Cow::Borrowed(fields);
        if steps.is_empty() {
            return Ok(out);
        }
        let mut row = cur.clone();
        row.extend(fields.iter().map(|(k, v)| (k.clone(), v.clone())));
        let env = command::Env::new(t, &row, ctx, self.clock.now(ctx.tenant));
        for l in steps.into_iter().filter(|l| env.holds(&l.when)) {
            if let Some(u) = &l.unless
                && self.selects(s, ctx, t, cur, u).await?
            {
                continue;
            }
            let end = Value::Text(l.lands.clone());
            out.to_mut().insert(l.field.clone(), end);
        }
        Ok(out)
    }

    /// Whether the filter of `u` selects the stored row `cur`, read and counted under the writer's own view.
    async fn selects(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        cur: &Record,
        u: &manifest::LandsUnless,
    ) -> Result<bool, KernelError> {
        let bad = |e: String| KernelError::Config(format!("{}: lands: unless: {e}", t.name));
        let settings = self.int_settings(&s.tx, ctx.tenant, &u.settings).await?;
        let now = self.clock.now(ctx.tenant);
        let plan = filter_plan(self, t, &u.filter, now, &settings).map_err(bad)?;
        let compiled = self.compile_filter(s, ctx, t, plan).await?;
        let view = self.residual(s, ctx, t, "view")?;
        let id = cur.get(t.id_column).cloned().unwrap_or(Value::Null);
        let q = ListQuery::default().filter("id", Op::Eq, id).limit(1);
        let list = self.limits.list;
        let found = query::select_list_with(
            t,
            ctx.tenant,
            &q,
            Some(&compiled),
            &view,
            list,
            &[],
            &[],
            &[],
        )?;
        Ok(!s.tx.query(&found).await?.is_empty())
    }

    /// `fields`, a write over `cur`, with every field it empties.
    pub(crate) fn with_clears<'a>(
        &self,
        ctx: &RequestCtx,
        t: &Table,
        cur: &Record,
        fields: &'a Record,
    ) -> Cow<'a, Record> {
        let mut out = Cow::Borrowed(fields);
        if t.clears.is_empty() {
            return out;
        }
        let mut row = cur.clone();
        row.extend(fields.iter().map(|(k, v)| (k.clone(), v.clone())));
        let env = command::Env::new(t, &row, ctx, self.clock.now(ctx.tenant))
            .with("before", command::record_cel(t, cur));
        for c in t.clears.iter().filter(|c| env.holds(&c.when)) {
            let empty = c.fields.iter().map(|f| (f.clone(), Value::Null));
            out.to_mut().extend(empty);
        }
        out
    }
}

/// The fields an update emptied besides the ones it sent. Its event names them too, so what follows such a field (an
/// automation, a cascade) hears of it.
pub(crate) fn emptied<'a>(
    t: &'a Table,
    before: &'a Record,
    after: &'a Record,
) -> impl Iterator<Item = String> + 'a {
    let fields = t.clears.iter().flat_map(|c| &c.fields);
    fields
        .filter(|f| after.get(*f) == Some(&Value::Null) && before.get(*f) != after.get(*f))
        .cloned()
}
