//! A new record's place and the most there may be (blueprint `goes_last` and `at_most`). Nothing here names an entity
//! or a field.
//!
//! - **One place.** As for codes (kernel `coded`): [`Kernel::insert_record`] and [`Kernel::apply`] write every
//!   blueprint row someone asks for (a form, a command, an import, a cascade), and both ask here. The kernel's own copy of
//!   a value (ADR 046, `write_follower`) does not: load lets no such copy be a field counted, placed or grouped by.
//! - **One writer at a time.** Both read the other records under a lock of the tenant and the table held until the write
//!   commits: of two creates at once, the second sees the first.
//! - **Every record counts**, the ones out of the writer's sight too. The declared fields are ones everyone reads.
//! - **Only what adds one is refused.** A record already counted stays free to change, also when the number went below
//!   what is there.
use std::borrow::Cow;

use kernel_api::{Reason, Record, RequestCtx, Value};

use crate::catalog::Table;
use crate::db::Param;
use crate::query::Binder;
use crate::records::text_of;
use crate::{Kernel, KernelError, Session};

/// A blueprint's `goes_last`, with the ends of its field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoesLast {
    field: String,
    within: Vec<String>,
    min: i64,
    max: i64,
}

impl GoesLast {
    /// The declarations of `b`; its check at load wants both ends declared.
    pub(crate) fn of(b: &manifest::Blueprint) -> Vec<Self> {
        let of = |g: &manifest::GoesLastDecl| {
            let rules = &b.field(&g.field)?.rules;
            Some(Self {
                field: g.field.clone(),
                within: g.within.clone(),
                min: rules.min?,
                max: rules.max?,
            })
        };
        b.goes_last.iter().filter_map(of).collect()
    }
}

/// Takes the turn to add to `t` in this tenant, until the end of the unit of work.
async fn turn(s: &Session, ctx: &RequestCtx, t: &Table) -> Result<(), KernelError> {
    let mut b = Binder::new(ctx.tenant);
    let name = b.bind(Param::Text(t.name.to_string()));
    let lock = format!(
        "SELECT pg_advisory_xact_lock(hashtextextended({}::uuid::text || '/placed/' || {name}::text, 0))",
        Binder::TENANT
    );
    s.tx.query(&b.finish(lock)).await?;
    Ok(())
}

/// `pick` over the tenant's records of `t` that hold each value of `at`.
async fn over(
    s: &Session,
    ctx: &RequestCtx,
    t: &Table,
    pick: &str,
    at: &[(&str, String)],
) -> Result<Option<i64>, KernelError> {
    let mut b = Binder::new(ctx.tenant);
    let mut sql = format!(
        "SELECT {pick} FROM {} p WHERE p.{} = {}",
        t.name,
        t.tenant_column,
        Binder::TENANT
    );
    for (f, v) in at {
        sql.push_str(&format!(" AND p.{f} = {}", b.bind(Param::Text(v.clone()))));
    }
    let rows = s.tx.query(&b.finish(sql)).await?;
    Ok(rows.first().and_then(|r| r.get(0)))
}

impl Kernel {
    /// The fields of a create, with the place of each number it names none for.
    pub(crate) async fn placed_last<'a>(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        fields: &'a Record,
    ) -> Result<Cow<'a, Record>, KernelError> {
        let mut out = Cow::Borrowed(fields);
        for g in &t.goes_last {
            if fields.get(&g.field).is_some_and(|v| *v != Value::Null) {
                continue;
            }
            let group: Option<Vec<(&str, String)>> = (g.within.iter())
                .map(|f| Some((f.as_str(), text_of(fields, f)?)))
                .collect();
            // A required field left out (none has a default, checked at load): the insert refuses it.
            let Some(group) = group else { continue };
            turn(s, ctx, t).await?;
            let highest = over(s, ctx, t, &format!("max(p.{})", g.field), &group).await?;
            let next = highest.map_or(g.min, |n| n.saturating_add(1));
            // At the end of the numbers, the last ones share a place rather than refuse a create that asked for none.
            let next = next.clamp(g.min, g.max);
            out.to_mut().insert(g.field.clone(), Value::Int(next));
        }
        Ok(out)
    }

    /// Refuses the write that makes one record too many, on the row as stored (`before`: an update's).
    pub(crate) async fn check_at_most(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        before: Option<&Record>,
        rec: &Record,
    ) -> Result<(), KernelError> {
        for a in &t.at_most {
            let counted = |r: &Record| {
                (a.when.iter()).all(|(f, v)| text_of(r, f).as_deref() == Some(v.as_str()))
            };
            if !counted(rec) || before.is_some_and(counted) {
                continue;
            }
            turn(s, ctx, t).await?;
            let at: Vec<(&str, String)> = (a.when.iter())
                .map(|(f, v)| (f.as_str(), v.clone()))
                .collect();
            let held = over(s, ctx, t, "count(*)", &at).await?.unwrap_or(0);
            let max = self.setting_in_str(&s.tx, ctx.tenant, &a.setting).await?;
            let max = max.as_i64().ok_or_else(|| {
                KernelError::Config(format!("{} holds no whole number", a.setting))
            })?;
            if held > max {
                return Err(KernelError::Refused(
                    Reason::new(&a.refused).with("max", max),
                ));
            }
        }
        Ok(())
    }
}
