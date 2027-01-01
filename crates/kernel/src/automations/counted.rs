//! The `counted` trigger: an alert about a record once enough of the records that reference it stand in a row, or among
//! the last that have begun (docs/automations.md, "N in a row, or N of the last M").
//!
//! - **When.** A write that makes a record count plans a run on the one it is counted for, in its transaction; so does
//!   every counted entity's own time in the order, once it comes. Both are ordinary jobs.
//! - **Once.** `counts_told` holds, for a flow, a rule and a record, those already told of. A run that holds one of them
//!   is the run that was told of. Among the last M, it is told again only after the number went below the rule's.
//!   One run at a time looks and writes, under the lock `repeated` has.
//! - **Counted as the kernel**, whoever may read the records, inside the agency, and at most
//!   [`manifest::COUNTED_AT_MOST`] on each side of now. Who is told is checked for each person when it is sent.
use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use kernel_api::{Dir, ListQuery, Op, Record, RequestCtx, Value};
use manifest::{AutomationDecl, COUNTED_AT_MOST, Counting};
use uuid::Uuid;

use super::{Declarations, EventKind, JobEvent, JobKind, NewJob, WriteEvent, asap, run, time_of};
use crate::access::Residual;
use crate::catalog::Table;
use crate::db::{self, Param};
use crate::query::{self, Built};
use crate::{Kernel, KernelError, Session};

/// What the flow `$2` told of the record `$3`.
pub(super) const TOLD: &str = "SELECT rule, told, reached FROM counts_told WHERE tenant_id = $1 AND flow = $2 AND record_id = $3";
pub(super) const TELL: &str = "INSERT INTO counts_told (tenant_id, id, flow, rule, record_id, told, reached) \
     VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT (tenant_id, record_id, flow, rule) \
     DO UPDATE SET told = EXCLUDED.told, reached = EXCLUDED.reached";

/// Who last ran the command `$3` on each of `$2`.
pub(super) const RAN: &str = "SELECT DISTINCT ON (record_id) record_id, actor_id FROM trail \
     WHERE tenant_id = $1 AND record_id = ANY($2) AND action = $3 ORDER BY record_id, at DESC, id DESC";

/// How a record stands in the order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Is {
    Counted,
    Skipped,
    Other,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Kept {
    told: Vec<Uuid>,
    reached: bool,
}

/// What a count came to: the rule to tell of, and what is remembered for each.
pub(super) struct Count {
    pub(super) rule: Option<String>,
    kept: BTreeMap<String, Kept>,
}

fn holds(rec: &Record, x: &BTreeMap<String, Vec<String>>) -> bool {
    let one = |(f, v): (&String, &Vec<String>)| matches!(rec.get(f), Some(Value::Text(t)) if v.contains(t));
    x.iter().all(one)
}

/// `own`: whether whom `run_by` asks for ran its command; none when nobody did.
fn stands(c: &Counting, rec: &Record, own: Option<bool>) -> Is {
    match rec {
        r if !c.put_away.is_empty() && holds(r, &c.put_away) => match own {
            Some(true) => Is::Counted,
            Some(false) => Is::Skipped,
            None => Is::Other,
        },
        r if own == Some(true) && holds(r, &c.counts) => Is::Counted,
        r if !c.skips.is_empty() && holds(r, &c.skips) => Is::Skipped,
        _ => Is::Other,
    }
}

/// The runs of `least` or more counted records with nothing between them but skipped ones.
fn runs(rows: &[(Uuid, Is)], least: usize) -> Vec<Vec<Uuid>> {
    let kept = rows.iter().filter(|(_, is)| *is != Is::Skipped);
    let mut all = vec![vec![]];
    for (id, is) in kept {
        match (is, all.last_mut()) {
            (Is::Counted, Some(last)) => last.push(*id),
            _ => all.push(vec![]),
        }
    }
    all.retain(|r| r.len() >= least);
    all
}

impl Declarations {
    /// The counting `by`, and the table it reads.
    fn counting(&self, by: &str) -> Option<(&String, &Counting)> {
        let mut all = (self.counted.iter()).flat_map(|(t, l)| l.iter().map(move |(c, _)| (t, c)));
        all.find(|(_, c)| c.id == by)
    }
}

impl Kernel {
    /// Plans the runs of `counted` automations a write causes. One that makes a record count is looked at now; every
    /// record is looked at when its own time comes, for it may break a run or take the place of an older one.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn plan_counts(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        d: &Declarations,
        counted: &[(Counting, AutomationDecl)],
        ev: &WriteEvent,
        rec: &Record,
        id: Uuid,
    ) -> Result<(), KernelError> {
        let mut spared: BTreeMap<&str, bool> = BTreeMap::new();
        for (c, a) in counted {
            let Some(Value::Uuid(of)) = rec.get(&c.of) else {
                continue;
            };
            let Some(table) = d.tables.get(a.trigger.entity()) else {
                continue;
            };
            let now = self.clock.now(ctx.tenant);
            let mut at = vec![];
            // Whoever ran the command is looked up when the run counts.
            if holds(rec, &c.counts) {
                let key = format!("cn/{}/{of}/{}", a.id, Uuid::now_v7());
                at.push((key, asap(), now));
            }
            let moved = ev.created || [&c.of, &c.order].iter().any(|f| ev.fields.contains(f));
            if let Some(begins) = time_of(rec, &c.order).filter(|b| moved && *b > now) {
                let key = format!("ct/{}/{of}/{id}/{}", a.id, begins.timestamp());
                at.push((key, begins, begins));
            }
            if !at.is_empty() && !c.only_for.is_empty() {
                let spare = match spared.get(c.id.as_str()) {
                    Some(known) => *known,
                    None => {
                        let t = self.internal(table)?;
                        let q = query::select_by_id(t, ctx.tenant, *of, &Residual::Always)?;
                        let row = s.tx.query(&q).await?;
                        let whose = row.first().map(|r| db::decode(t, r)).transpose()?;
                        !whose.is_some_and(|w| holds(&w, &c.only_for))
                    }
                };
                spared.insert(&c.id, spare);
                if spare {
                    continue;
                }
            }
            for (key, next_at, planned_at) in at {
                let job = NewJob {
                    kind: JobKind::Run,
                    spec: a,
                    key,
                    table,
                    record: Some(*of),
                    event: JobEvent::of(EventKind::Counted),
                    depth: s.job_depth(),
                    next_at,
                    planned_at,
                    dead: None,
                };
                self.insert_job(&s.tx, ctx.tenant, job).await?;
            }
        }
        Ok(())
    }

    /// Counts for the record `id` (`whose`), and says which rule is to be told of now, if any.
    pub(super) async fn count_of(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        by: &str,
        flow: &str,
        (id, whose): (Uuid, &Record),
    ) -> Result<Count, KernelError> {
        let gone = || KernelError::Config(format!("no counting {by}"));
        let d = self.automation_decls().ok_or_else(gone)?;
        let (table, c) = d.counting(by).ok_or_else(gone)?;
        let t = self.internal(table)?;
        let lock = vec![
            Param::Uuid(ctx.tenant.0),
            Param::Text(flow.into()),
            Param::Uuid(id),
        ];
        s.tx.query(&built(run::REPEATED_LOCK, lock.clone())).await?;
        let mut kept: BTreeMap<String, Kept> = BTreeMap::new();
        for r in &s.tx.query(&built(TOLD, lock)).await? {
            let bad = |e: tokio_postgres::Error| KernelError::Db(e.to_string());
            let told: serde_json::Value = r.try_get("told").map_err(bad)?;
            let told = serde_json::from_value(told).map_err(|e| KernelError::Db(e.to_string()))?;
            let reached = r.try_get("reached").map_err(bad)?;
            kept.insert(r.try_get("rule").map_err(bad)?, Kept { told, reached });
        }
        let now = self.clock.now(ctx.tenant);
        let begun = self.in_order(s, ctx, t, c, (id, whose), (Op::Le, Dir::Desc), now);
        let mut rows = begun.await?;
        rows.reverse();
        let begun = rows.len();
        rows.extend(
            self.in_order(s, ctx, t, c, (id, whose), (Op::Gt, Dir::Asc), now)
                .await?,
        );
        let mut rule = None;
        for r in &c.rules {
            let least = self.how_many(s, ctx, &r.count).await?;
            let k = kept.entry(r.id.clone()).or_default();
            if least == 0 {
                *k = Kept::default();
                continue;
            }
            let new = match &r.among_last {
                Some(key) => {
                    let last = self.how_many(s, ctx, key).await?.max(least);
                    let last = &rows[begun.saturating_sub(last)..begun];
                    let n = last.iter().filter(|(_, is)| *is == Is::Counted).count();
                    let was = std::mem::replace(&mut k.reached, n >= least);
                    k.reached && !was
                }
                None => {
                    let found = runs(&rows, least);
                    let new = |r: &&Vec<Uuid>| !r.iter().any(|id| k.told.contains(id));
                    let any = found.iter().any(|r| new(&r));
                    // All of each run, so one that grows on either side stays the one that was told of; and those
                    // told of before, while they are read.
                    k.told.retain(|id| rows.iter().any(|(r, _)| r == id));
                    k.told.extend(found.concat());
                    k.told.sort();
                    k.told.dedup();
                    k.reached = !found.is_empty();
                    any
                }
            };
            if new && rule.is_none() {
                rule = Some(r.id.clone());
            }
        }
        Ok(Count { rule, kept })
    }

    /// Remembers what was told of.
    pub(super) async fn keep_count(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        flow: &str,
        id: Uuid,
        c: &Count,
    ) -> Result<(), KernelError> {
        for (rule, k) in &c.kept {
            let told = serde_json::to_value(&k.told).map_err(|e| KernelError::Db(e.to_string()))?;
            let params = vec![
                Param::Uuid(ctx.tenant.0),
                Param::Uuid(Uuid::now_v7()),
                Param::Text(flow.into()),
                Param::Text(rule.clone()),
                Param::Uuid(id),
                Param::Json(told),
                Param::Bool(k.reached),
            ];
            s.tx.query(&built(TELL, params)).await?;
        }
        Ok(())
    }

    async fn how_many(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        key: &str,
    ) -> Result<usize, KernelError> {
        let v = self.setting_in_str(&s.tx, ctx.tenant, key).await?;
        let n = v.as_u64().and_then(|n| usize::try_from(n).ok());
        n.ok_or_else(|| KernelError::Config(format!("{key} is no number")))
    }

    /// Those counted for `id` on one side of `now`, the nearest first.
    #[allow(clippy::too_many_arguments)]
    async fn in_order(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        c: &Counting,
        (id, whose): (Uuid, &Record),
        (side, dir): (Op, Dir),
        now: DateTime<Utc>,
    ) -> Result<Vec<(Uuid, Is)>, KernelError> {
        let q = ListQuery::default()
            .filter(&c.of, Op::Eq, Value::Uuid(id))
            .filter(&c.order, side, Value::Time(now))
            .order(&c.order, dir)
            .limit(COUNTED_AT_MOST);
        let q = query::select_list_with(
            t,
            ctx.tenant,
            &q,
            None,
            &Residual::Always,
            self.limits.list,
            &[],
            &[],
            &[],
        )?;
        let mut rows = vec![];
        for row in &s.tx.query(&q).await? {
            let row = db::decode(t, row)?;
            if let Some(Value::Uuid(id)) = row.get(t.id_column) {
                rows.push((*id, row));
            }
        }
        let mut ran = BTreeMap::new();
        if let Some(by) = &c.run_by {
            let params = vec![
                Param::Uuid(ctx.tenant.0),
                Param::UuidArray(rows.iter().map(|(id, _)| *id).collect()),
                Param::Text(by.command.clone()),
            ];
            for r in &s.tx.query(&built(RAN, params)).await? {
                let bad = |e: tokio_postgres::Error| KernelError::Db(e.to_string());
                let who: Uuid = r.try_get(1).map_err(bad)?;
                ran.insert(r.try_get::<_, Uuid>(0).map_err(bad)?, who);
            }
        }
        let own = |id: &Uuid| match &c.run_by {
            Some(by) => (ran.get(id))
                .map(|a| matches!(whose.get(&by.field), Some(Value::Uuid(b)) if a == b)),
            None => Some(true),
        };
        let is = |(id, row): &(Uuid, Record)| (*id, stands(c, row, own(id)));
        Ok(rows.iter().map(is).collect())
    }
}

fn built(sql: &str, params: Vec<Param>) -> Built {
    Built {
        sql: sql.to_string(),
        params,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_goes_over_what_is_skipped_and_ends_at_the_rest() {
        let of = |s: &str| -> Vec<(Uuid, Is)> {
            let one = |(i, c)| {
                let is = match c {
                    'c' => Is::Counted,
                    's' => Is::Skipped,
                    _ => Is::Other,
                };
                (Uuid::from_u128(i as u128), is)
            };
            s.chars().enumerate().map(one).collect()
        };
        let lens = |s, n| -> Vec<usize> { runs(&of(s), n).iter().map(Vec::len).collect() };
        assert_eq!(lens("cc", 2), [2]);
        assert_eq!(lens("csc", 2), [2], "one SKIPPED ends the run");
        assert_eq!(
            lens("coc", 2),
            [0; 0],
            "one that TOOK PLACE does not end it"
        );
        assert_eq!(lens("ccocccoc", 2), [2, 3]);
        assert_eq!(lens("", 2), [0; 0]);
    }
}
