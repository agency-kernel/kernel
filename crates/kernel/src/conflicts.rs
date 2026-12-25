//! Declared overlap rules (planning step 4, §3.1 #3): a blueprint's `conflicts` names a time range and the fields
//! whose values each occupy it (a room, a provider, a beneficiary). Checked in [`Kernel::insert_record`] and
//! [`Kernel::apply`], the only writes of a blueprint record (lesson cw-1), so every writer is held to it: records
//! API, module routes, series, commands, batches, dry runs, flows and timers. Nothing here names an entity, a field
//! or a state.
//!
//! Design B of spike S10, which had no false accept and no false refusal under contention: in the write's
//! transaction, a transaction-scoped advisory lock per (tenant, table, field, value), taken in one sorted order (no
//! deadlock between two single writes; whoever adds several people to a roster in one unit of work adds them in one
//! order), then the overlap lookup. Writes run at READ COMMITTED, so a writer that
//! waited for the lock sees the winner's committed row. A refusal never names a record the caller may not see
//! (GA17): it lists the visible conflicting records and only counts the others; a dry run gives the same answer.
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::{Dir, ListQuery, Op, Reason, Record, RequestCtx, TenantId, Value};
use uuid::Uuid;

use crate::access::Residual;
use crate::catalog::{ConflictRoster, Conflicts, Table};
use crate::db::Param;
use crate::query::{self, Binder, Built};
use crate::{Kernel, KernelError, Session, db};

/// The occupancy keys of `rec` under `c`: one per non-null `over` value, as `table:field:value`.
fn keys(c: &Conflicts, rec: &Record) -> Vec<(&'static str, Uuid)> {
    c.over
        .iter()
        .filter_map(|f| match rec.get(*f) {
            Some(Value::Uuid(u)) => Some((*f, *u)),
            _ => None,
        })
        .collect()
}

/// `SELECT pg_advisory_xact_lock(...)` over the keys, in hash order (one global order for every writer).
pub(crate) fn lock_keys(t: &Table, tenant: TenantId, keys: &[(&str, Uuid)]) -> Built {
    let mut b = Binder::new(tenant);
    let texts: Vec<String> = keys
        .iter()
        .map(|(f, u)| format!("{}:{f}:{u}", t.name))
        .collect();
    let arr = b.bind(Param::TextArray(texts));
    b.finish(format!(
        "SELECT pg_advisory_xact_lock(h) FROM (SELECT hashtextextended({}::uuid::text || ':' || x, 0) AS h \
         FROM unnest({arr}::text[]) AS x ORDER BY 1 OFFSET 0) AS s",
        Binder::TENANT
    ))
}

/// Whether this write can change what the record occupies: a create, or an update that sets the range, an `over`
/// field, the lifecycle field (a reactivation) or the group field (leaving or joining a group changes who it may
/// share its slot with).
fn touches(t: &Table, c: &Conflicts, written: Option<&BTreeSet<String>>) -> bool {
    let Some(w) = written else {
        return true;
    };
    let state = t.lifecycle.as_ref().map(|l| l.field.as_str());
    w.iter().any(|f| {
        f == c.starts
            || f == c.ends
            || c.over.contains(&f.as_str())
            || Some(f.as_str()) == state
            || c.group == Some(f.as_str())
            || (c.roster.as_ref()).is_some_and(|r| r.with.contains(&f.as_str()))
    })
}

/// The range `rec` occupies: none in an ignored state, nor for an empty or inverted range (it overlaps nothing, and
/// the record rules refuse it with their own 422, ADR 024).
fn slot(t: &Table, c: &Conflicts, rec: &Record) -> Option<(Value, Value)> {
    let state = t
        .lifecycle
        .as_ref()
        .and_then(|l| crate::records::text_of(rec, &l.field));
    if state.is_some_and(|st| c.ignore_states.contains(&st)) {
        return None;
    }
    let (starts, ends) = (time(rec, c.starts)?, time(rec, c.ends)?);
    matches!((&starts, &ends), (Value::Time(a), Value::Time(b)) if a < b).then_some((starts, ends))
}

/// Whether this write puts the roster's people in a slot they were not in: a create, another range, person or group,
/// or a state that takes a slot again. A step of the lifecycle alone (a session starts) checks nobody, so a clash
/// older than the rule never keeps a session from starting or ending.
fn takes(
    t: &Table,
    c: &Conflicts,
    r: &ConflictRoster,
    before: Option<&Record>,
    rec: &Record,
) -> bool {
    let Some(old) = before else {
        return true;
    };
    let same = |f: &&'static str| old.get(*f) == rec.get(*f);
    slot(t, c, old) != slot(t, c, rec) || !r.with.iter().chain(c.group.iter()).all(same)
}

/// Records found to clash, by id: the fields shared (or the roster's entity) and the clashing record's range.
type Clashes = BTreeMap<Uuid, (Vec<&'static str>, Record)>;

fn uuid_of(r: &Record, f: &str) -> Option<Uuid> {
    match r.get(f) {
        Some(Value::Uuid(u)) => Some(*u),
        _ => None,
    }
}

/// ` AND` the row (columns under `prefix`) is not in a state its person takes no slot in.
fn on_roster(b: &mut Binder, r: &ConflictRoster, prefix: &str) -> String {
    r.ignored.as_ref().map_or(String::new(), |(f, states)| {
        let s = b.bind(Param::TextArray(states.clone()));
        format!(" AND {prefix}{f} <> ALL({s})")
    })
}

/// Whether the roster row gives its person the slot: a listed role, in a state that counts.
fn seats(r: &ConflictRoster, row: &Record) -> bool {
    let text = |f| crate::records::text_of(row, f);
    let off = r
        .ignored
        .as_ref()
        .is_some_and(|(f, states)| text(f).is_some_and(|s| states.contains(&s)));
    !off && text(r.field).is_some_and(|v| r.values.contains(&v))
}

/// The people on the roster of record `id`.
fn roster_people(r: &ConflictRoster, tenant: TenantId, id: Uuid) -> Built {
    let mut b = Binder::new(tenant);
    let (id, values) = (
        b.bind(Param::Uuid(id)),
        b.bind(Param::TextArray(r.values.clone())),
    );
    let on = on_roster(&mut b, r, "");
    b.finish(format!(
        "SELECT DISTINCT {} FROM {} WHERE tenant_id = {} AND {} = {id} AND {} = ANY({values}){on}",
        r.party,
        r.table,
        Binder::TENANT,
        r.by,
        r.field
    ))
}

/// The live records other than `rec` and its group whose range overlaps and that any of `people` takes part in, on
/// the roster or in a `with` field: id and range, at most `limit`. Everything that is no clash is left out here, so
/// none can fill the limit and hide one.
fn people_clashes(
    t: &Table,
    c: &Conflicts,
    r: &ConflictRoster,
    tenant: TenantId,
    rec: &Record,
    people: &[Uuid],
    limit: u32,
) -> Result<Option<Built>, KernelError> {
    let (Some(id), Some((starts, ends))) = (uuid_of(rec, t.id_column), slot(t, c, rec)) else {
        return Ok(None);
    };
    let (Value::Time(starts), Value::Time(ends)) = (starts, ends) else {
        return Ok(None);
    };
    let mut b = Binder::new(tenant);
    let me = b.bind(Param::Uuid(id));
    let who = b.bind(Param::UuidArray(people.to_vec()));
    let values = b.bind(Param::TextArray(r.values.clone()));
    let mut live = vec![
        format!("o.tenant_id = {}", Binder::TENANT),
        format!("o.{} <> {me}", t.id_column),
        format!("o.{} < {}", c.starts, b.bind(Param::Time(ends))),
        format!("o.{} > {}", c.ends, b.bind(Param::Time(starts))),
    ];
    if let Some(l) = &t.lifecycle {
        let ignored = b.bind(Param::TextArray(c.ignore_states.clone()));
        live.push(format!("o.{} <> ALL({ignored})", l.field));
    }
    if let Some(g) = c.group {
        live.push(format!("o.{g} IS DISTINCT FROM {me}"));
        if let Some(group) = uuid_of(rec, g) {
            live.push(format!(
                "o.{} <> {}",
                t.id_column,
                b.bind(Param::Uuid(group))
            ));
        }
    }
    let live = live.join(" AND ");
    let cols = format!("o.{}, o.{}, o.{}", t.id_column, c.starts, c.ends);
    let on = on_roster(&mut b, r, "p.");
    // One arm per way to take part, each led by its own index.
    let mut arms = vec![format!(
        "SELECT {cols} FROM {} p JOIN {} o ON o.tenant_id = p.tenant_id AND o.{} = p.{} \
         WHERE p.tenant_id = {} AND p.{} = ANY({who}) AND p.{} = ANY({values}){on} AND {live}",
        r.table,
        t.name,
        t.id_column,
        r.by,
        Binder::TENANT,
        r.party,
        r.field
    )];
    for f in &r.with {
        arms.push(format!(
            "SELECT {cols} FROM {} o WHERE o.{f} = ANY({who}) AND {live}",
            t.name
        ));
    }
    let lim = b.bind(Param::Int8(limit.into()));
    Ok(Some(b.finish(format!(
        "{} ORDER BY 1 LIMIT {lim}",
        arms.join(" UNION ")
    ))))
}

/// Whether two records may share field `f` as one group (`Conflicts::group`): a record and its group share every
/// `over` field (they are one slot by design); two records of one group share only `group_shares` (a room), and
/// conflict on the rest (one provider, one beneficiary) like any two records.
fn same_group(t: &Table, c: &Conflicts, f: &'static str, a: &Record, b: &Record) -> bool {
    let Some(g) = c.group else {
        return false;
    };
    let uuid = |r: &Record, f: &str| match r.get(f) {
        Some(Value::Uuid(u)) => Some(*u),
        _ => None,
    };
    let (ga, gb) = (uuid(a, g), uuid(b, g));
    let (ia, ib) = (uuid(a, t.id_column), uuid(b, t.id_column));
    (ga.is_some() && ga == ib)
        || (gb.is_some() && gb == ia)
        || (ga.is_some() && ga == gb && c.group_shares.contains(&f))
}

fn time(rec: &Record, f: &str) -> Option<Value> {
    match rec.get(f) {
        Some(v @ Value::Time(_)) => Some(v.clone()),
        _ => None,
    }
}

fn json_time(v: Option<&Value>) -> serde_json::Value {
    match v {
        Some(Value::Time(t)) => serde_json::Value::String(t.to_rfc3339()),
        _ => serde_json::Value::Null,
    }
}

impl Kernel {
    /// The blueprint's overlap rule on the row as written (`rec`), in the write's transaction. `written`: the
    /// fields the write set; `before`: the stored row (both `None` for a create).
    pub(crate) async fn check_conflicts(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        rec: &Record,
        before: Option<&Record>,
        written: Option<&BTreeSet<String>>,
    ) -> Result<(), KernelError> {
        let Some(c) = &t.conflicts else {
            return Ok(());
        };
        if !touches(t, c, written) {
            return Ok(());
        }
        let Some((starts, ends)) = slot(t, c, rec) else {
            return Ok(());
        };
        let mut keys = keys(c, rec);
        let fields = keys.len();
        // The people in its slot through the roster: those its `with` fields name and, on a stored record, the
        // roster's own. A roster row added at the same time waits for this write (`check_roster` locks the record).
        let mut people: BTreeSet<Uuid> = BTreeSet::new();
        if let Some(r) = c.roster.as_ref().filter(|r| takes(t, c, r, before, rec)) {
            people.extend(r.with.iter().filter_map(|f| uuid_of(rec, f)));
            if let (Some(_), Some(id)) = (before, uuid_of(rec, t.id_column)) {
                let rows = s.tx.query(&roster_people(r, ctx.tenant, id)).await?;
                people.extend(rows.iter().map(|row| row.get::<_, Uuid>(0)));
            }
            keys.extend(people.iter().map(|u| (r.entity, *u)));
        }
        if keys.is_empty() {
            return Ok(());
        }
        s.tx.query(&lock_keys(t, ctx.tenant, &keys)).await?;
        // Every clash, read as the kernel: id → the fields it shares and its range. At most the related-read limit
        // per field (`command.related_max`, rows that are no clash not counted): the refusal stays exact up to it,
        // and is a refusal all the same.
        let mut clash = Clashes::new();
        for (f, u) in &keys[..fields] {
            for (rid, r) in self
                .clashes_on(s, ctx, t, c, rec, (f, *u), (&starts, &ends))
                .await?
            {
                clash.entry(rid).or_insert_with(|| (vec![], r)).0.push(f);
            }
        }
        let people: Vec<Uuid> = people.into_iter().collect();
        self.clashes_of(s, ctx, t, c, rec, &people, &mut clash)
            .await?;
        self.refuse_clashes(s, ctx, t, c, clash).await
    }

    /// The same rule when a roster row of an overlap rule is created (an organiser added to an event): the person
    /// must be free for the record it names. That record is locked first, so a move of it and this row cannot both
    /// pass on what the other had not written yet.
    pub(crate) async fn check_roster(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        before: Option<&Record>,
        row: &Record,
    ) -> Result<(), KernelError> {
        for owner in self.catalog.tables() {
            let Some(c) = &owner.conflicts else { continue };
            let Some(r) = c.roster.as_ref().filter(|r| r.table == t.name) else {
                continue;
            };
            // Only a write that puts the person on: a new row, or one put back.
            let listed = seats(r, row) && !before.is_some_and(|b| seats(r, b));
            let (true, Some(id), Some(party)) = (listed, uuid_of(row, r.by), uuid_of(row, r.party))
            else {
                continue;
            };
            let found =
                s.tx.query(&query::for_share(query::select_by_id(
                    owner,
                    ctx.tenant,
                    id,
                    &Residual::Always,
                )?))
                .await?;
            let Some(rec) = found.first().map(|x| db::decode(owner, x)).transpose()? else {
                continue;
            };
            s.tx.query(&lock_keys(owner, ctx.tenant, &[(r.entity, party)]))
                .await?;
            let mut clash = Clashes::new();
            self.clashes_of(s, ctx, owner, c, &rec, &[party], &mut clash)
                .await?;
            self.refuse_clashes(s, ctx, owner, c, clash).await?;
        }
        Ok(())
    }

    /// Adds to `clash` the records any of `people` takes part in at the same time as `rec`. One already found
    /// through a field keeps that field alone.
    #[allow(clippy::too_many_arguments)]
    async fn clashes_of(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        c: &Conflicts,
        rec: &Record,
        people: &[Uuid],
        clash: &mut Clashes,
    ) -> Result<(), KernelError> {
        let Some(r) = c.roster.as_ref().filter(|_| !people.is_empty()) else {
            return Ok(());
        };
        let Some(q) = people_clashes(t, c, r, ctx.tenant, rec, people, self.limits.related)? else {
            return Ok(());
        };
        for row in s.tx.query(&q).await? {
            clash.entry(row.get(0)).or_insert_with(|| {
                let range = Record::from([
                    (c.starts.to_string(), Value::Time(row.get(1))),
                    (c.ends.to_string(), Value::Time(row.get(2))),
                ]);
                (vec![r.entity], range)
            });
        }
        Ok(())
    }

    /// The refusal of the clashes found, if any: those the caller sees are listed, the others only counted.
    async fn refuse_clashes(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        c: &Conflicts,
        clash: Clashes,
    ) -> Result<(), KernelError> {
        // Which clashes the caller sees: decided on the clash ids themselves, under the caller's view.
        let view = self.residual(s, ctx, t, "view")?;
        let ids: Vec<Uuid> = clash.keys().copied().collect();
        let visible: BTreeSet<Uuid> = match &view {
            _ if ids.is_empty() => BTreeSet::new(),
            Residual::Never => BTreeSet::new(),
            Residual::Always => ids.iter().copied().collect(),
            Residual::Conditional(_) => {
                s.tx.query(&query::ids_matching(t, ctx.tenant, &ids, &view)?)
                    .await?
                    .iter()
                    .map(|row| row.get::<_, Uuid>(0))
                    .collect()
            }
        };
        if clash.is_empty() {
            return Ok(());
        }
        let shown: Vec<serde_json::Value> = clash
            .iter()
            .filter(|(rid, _)| visible.contains(rid))
            .map(|(rid, (on, r))| {
                serde_json::json!({
                    "id": rid.to_string(),
                    "on": on,
                    "starts_at": json_time(r.get(c.starts)),
                    "ends_at": json_time(r.get(c.ends)),
                })
            })
            .collect();
        let hidden = clash.len() - shown.len();
        Err(KernelError::Refused(
            Reason::new(&c.refused)
                .with("conflicts", serde_json::Value::Array(shown))
                .with("hidden", hidden),
        ))
    }

    /// The records that clash with `rec` on field `f` (value `u`) over `range`, read as the kernel, oldest id
    /// first, at most `command.related_max` of them. Rows that are no clash (the record itself, an ignored state,
    /// its own group) never count against that limit: the lookup pages on by id until it has that many clashes or
    /// no row is left, so a page full of a joint session's children or of cancelled sessions cannot hide a live
    /// clash behind it.
    #[allow(clippy::too_many_arguments)]
    async fn clashes_on(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        c: &Conflicts,
        rec: &Record,
        (f, u): (&'static str, Uuid),
        (starts, ends): (&Value, &Value),
    ) -> Result<Vec<(Uuid, Record)>, KernelError> {
        let id = rec.get(t.id_column).cloned();
        let limit = self.limits.related;
        let mut out = vec![];
        let mut after: Option<Uuid> = None;
        loop {
            let mut q = ListQuery::default()
                .filter(f, Op::Eq, Value::Uuid(u))
                .filter(c.starts, Op::Lt, ends.clone())
                .filter(c.ends, Op::Gt, starts.clone());
            if let Some(a) = after {
                q = q.filter(t.id_column, Op::Gt, Value::Uuid(a));
            }
            let q = q.order(t.id_column, Dir::Asc).limit(limit);
            let rows =
                s.tx.query(&query::select_list(
                    t,
                    ctx.tenant,
                    &q,
                    &Residual::Always,
                    self.limits.list,
                )?)
                .await?;
            let full = u32::try_from(rows.len()).unwrap_or(u32::MAX) >= limit;
            for row in rows {
                let r = db::decode(t, &row)?;
                let Some(Value::Uuid(rid)) = r.get(t.id_column).cloned() else {
                    continue;
                };
                after = Some(rid);
                if Some(Value::Uuid(rid)) == id {
                    continue;
                }
                let st = t
                    .lifecycle
                    .as_ref()
                    .and_then(|l| crate::records::text_of(&r, &l.field));
                if st.is_some_and(|st| c.ignore_states.contains(&st)) {
                    continue;
                }
                // One group shares its slot: a joint session and its children, or two children of it.
                if same_group(t, c, f, rec, &r) {
                    continue;
                }
                out.push((rid, r));
                if out.len() >= limit as usize {
                    return Ok(out);
                }
            }
            if !full || after.is_none() {
                return Ok(out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Table {
        crate::Catalog::from_manifest(manifest::tutoring())
            .table("occurrences")
            .unwrap()
            .clone()
    }

    #[test]
    fn keys_skip_nulls_and_writes_that_move_nothing() {
        let t = table();
        let c = t
            .conflicts
            .clone()
            .expect("the tutoring occurrence declares conflicts");
        let (room, who) = (Uuid::new_v4(), Uuid::new_v4());
        let rec = Record::from([
            ("classroom_id".into(), Value::Uuid(room)),
            ("provider_id".into(), Value::Uuid(who)),
            ("beneficiary_id".into(), Value::Null),
        ]);
        assert_eq!(
            keys(&c, &rec),
            vec![("classroom_id", room), ("provider_id", who)]
        );
        assert!(touches(&t, &c, None), "a create always checks");
        let w = |f: &[&str]| f.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>();
        assert!(!touches(&t, &c, Some(&w(&["title"]))));
        for f in [
            "starts_at",
            "ends_at",
            "classroom_id",
            "status",
            "parent_id",
        ] {
            assert!(touches(&t, &c, Some(&w(&[f]))), "{f}");
        }
    }
}
