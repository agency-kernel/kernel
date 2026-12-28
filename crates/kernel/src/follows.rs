//! Fields that start from, or stay equal to, those of a related record (ADR 046), on the write path. The declaration
//! and its load checks are `manifest::follows`.
//!
//! - A write of the record takes the source's values, after `fill` and before the form rules ([`Kernel::follow`]). A
//!   write that makes it start to follow needs the writer to see what it brings in; any other by someone who does not
//!   leaves the stored copy.
//! - A write of the source moves its followers, as the kernel, in the same transaction ([`Kernel::move_followers`]).
//!   Nothing about them reaches the source's writer: not a refusal, not a count.
//! - The source is locked before the record that follows it, always ([`Kernel::hold_sources`]).
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;

use kernel_api::{Cause, Dir, ListQuery, Op, Reason, Record, RequestCtx, Uuid, Value};
use manifest::follows::FollowDecl;

use crate::access::Residual;
use crate::catalog::Table;
use crate::command::{self, Env};
use crate::{Kernel, KernelError, Session, automations, db, form_rules, query};

pub const TOO_MANY: &str = "form.too_many_followers";
/// The trail action of a follower's change, and what its events carry as `event.cascade`.
pub(crate) const FOLLOW: &str = "follow";

/// One entry of a table's `follows`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Follow {
    /// The reference and the table followed. None: the record's own fields.
    pub from: Option<(&'static str, &'static str)>,
    pub decl: FollowDecl,
}

/// An entry of another table that follows this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Followed {
    pub by: &'static str,
    pub on: &'static str,
    pub decl: FollowDecl,
}

/// What a form needs to show a field that follows (`Kernel::field_forms`), as served in `/v1/meta`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Shown {
    /// The relation followed. None: the record's own field.
    pub from: Option<String>,
    /// The field of that record.
    pub field: String,
    /// The condition. None: a start value, written once.
    #[serde(rename = "while")]
    pub holds: Option<String>,
    /// Who follows, and who is followed: one field and its value, or nothing.
    pub when: BTreeMap<String, String>,
    pub source: BTreeMap<String, String>,
}

/// Each copy of `t` as its forms read it.
pub(crate) fn shown(t: &Table) -> BTreeMap<String, Shown> {
    let one = |e: &FollowDecl, of: &String| Shown {
        from: e.from.clone(),
        field: of.clone(),
        holds: e.holds.clone(),
        when: e.when.clone(),
        source: e.source.clone(),
    };
    (t.follows.iter())
        .flat_map(|e| e.decl.fields.iter().map(move |(copy, of)| (e, copy, of)))
        .map(|(e, copy, of)| (copy.clone(), one(&e.decl, of)))
        .collect()
}

fn is_kind(want: &BTreeMap<String, String>, r: &Record) -> bool {
    want.iter()
        .all(|(f, v)| r.get(f) == Some(&Value::Text(v.clone())))
}

/// Does `row` follow by this entry? A condition that fails is false: it never replaces a person's own value.
fn holds(t: &Table, e: &FollowDecl, row: &Record) -> bool {
    is_kind(&e.when, row)
        && e.holds.as_ref().is_none_or(|src| {
            Env::default()
                .with("record", command::record_cel(t, row))
                .follow_holds(src)
        })
}

fn value<'a>(r: &'a Record, f: &str) -> &'a Value {
    r.get(f).unwrap_or(&Value::Null)
}

fn link(r: &Record, on: &str) -> Option<Uuid> {
    match r.get(on) {
        Some(Value::Uuid(id)) => Some(*id),
        _ => None,
    }
}

/// Is `f` a copy the server keeps for this table?
pub(crate) fn copies(t: &Table, f: &str) -> bool {
    t.follows.iter().any(|e| e.decl.fields.contains_key(f))
}

/// The fields that decide who follows: a write that empties one has its copies taken again.
pub(crate) fn decided_by(t: &Table) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for e in &t.follows {
        out.extend(e.from.map(|(on, _)| on.to_string()));
        out.extend(e.decl.when.keys().cloned());
        if let Some(src) = &e.decl.holds {
            out.extend(manifest::cel::selected(src, "record"));
        }
    }
    out
}

/// What a write's copies are, and the values a person sent in their place.
#[derive(Default)]
pub(crate) struct Taken {
    pub fields: Record,
    pub refused: Vec<Reason>,
}

/// While it lives, the writes are a follower's: one level deeper, their events marked.
pub(crate) struct Moving<'a>(&'a Session, Option<String>);

impl<'a> Moving<'a> {
    pub(crate) fn of(s: &'a Session) -> Self {
        let before = s.cascade_of.lock().ok();
        let before = before.and_then(|mut c| c.replace(FOLLOW.to_string()));
        s.following.store(true, Ordering::SeqCst);
        Moving(s, before)
    }
}

impl Drop for Moving<'_> {
    fn drop(&mut self) {
        self.0.following.store(false, Ordering::SeqCst);
        if let Ok(mut c) = self.0.cascade_of.lock() {
            *c = self.1.take();
        }
    }
}

impl Kernel {
    /// Row `id` of `t` as the kernel reads it, held as the write lands.
    pub(crate) async fn followed(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
    ) -> Result<Option<Record>, KernelError> {
        let q = query::select_by_id(t, ctx.tenant, id, &Residual::Always)?;
        let q = if s.write { query::for_share(q) } else { q };
        let rows = s.tx.query(&q).await?;
        rows.first().map(|r| db::decode(t, r)).transpose()
    }

    /// Locks the records `id` follows, and the one `fields` would have it follow, before its own row is locked
    /// (decision 9). A link that changes in between is a stale version, or the wait of any two writes that meet.
    pub(crate) async fn hold_sources(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
        fields: &Record,
    ) -> Result<(), KernelError> {
        let from = || t.follows.iter().filter_map(|e| e.from);
        if from().next().is_none() {
            return Ok(());
        }
        let q = query::select_by_id(t, ctx.tenant, id, &Residual::Always)?;
        let rows = s.tx.query(&q).await?;
        let Some(row) = rows.first() else {
            return Ok(());
        };
        let row = db::decode(t, row)?;
        let mut held = BTreeSet::new();
        for (on, table) in from() {
            let ids = [link(&row, on), link(fields, on)];
            held.extend(ids.into_iter().flatten().map(|id| (table, id)));
        }
        for (table, id) in held {
            self.followed(s, ctx, self.internal(table)?, id).await?;
        }
        Ok(())
    }

    /// May the writer open record `id` of `t`, with each field of `e` it hands on?
    pub(crate) async fn sees_source(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
        e: &FollowDecl,
    ) -> Result<bool, KernelError> {
        if !self.module_on(&s.tx, ctx.tenant, t).await? {
            return Ok(false);
        }
        let view = self.residual(s, ctx, t, "view")?;
        let seen = query::exists_by_id(t, ctx.tenant, id, &view)?;
        if s.tx.query(&seen).await?.is_empty() {
            return Ok(false);
        }
        let read = e.fields.values().map(String::as_str);
        let masked: Vec<&str> = read.filter(|f| t.internal.contains(f)).collect();
        Ok(masked.is_empty()
            || self.own_fields_shown(s, ctx, t, id, &masked).await?
            || self.internal_shown(s, ctx, t, id).await?)
    }

    /// What this write copies from the records it follows. `before`: the row as it is, none for a create; `given`: the
    /// caller's own values; `w`: everything the write sets.
    pub(crate) async fn follow(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        before: Option<&Record>,
        given: &Record,
        w: &Record,
    ) -> Result<Taken, KernelError> {
        let mut out = Taken::default();
        if t.follows.is_empty() {
            return Ok(out);
        }
        let blank = || t.form.blank(t, self.clock.now(ctx.tenant));
        let mut row = before.cloned().unwrap_or_else(blank);
        row.extend(w.iter().map(|(k, v)| (k.clone(), v.clone())));
        for Follow { from, decl: e } in &t.follows {
            // A start value is written once, on a create that leaves its field out.
            let start_value = e.holds.is_none();
            let taken: Vec<(&String, &String)> = (e.fields.iter())
                .filter(|(copy, _)| !start_value || !w.contains_key(*copy))
                .collect();
            if (start_value && before.is_some()) || taken.is_empty() || !holds(t, e, &row) {
                continue;
            }
            // None: a source the writer may not open.
            let source = match *from {
                None => Some(row.clone()),
                Some((on, table)) => {
                    let Some(id) = link(&row, on) else {
                        continue;
                    };
                    let st = self.internal(table)?;
                    let seen = self.sees_source(s, ctx, st, id, e).await?;
                    let was = before.is_some_and(|b| link(b, on) == Some(id) && holds(t, e, b));
                    // Unseen, the answer comes from the writer's own record alone: what they may not open and what
                    // is not there refuse a start alike, and a record that follows keeps its copies, whatever its
                    // source is by now (decision 7).
                    if !seen && !was {
                        return Err(KernelError::Invalid(
                            Reason::new("field.ref_not_found").with("field", on),
                        ));
                    }
                    if !seen {
                        None
                    } else {
                        let source = self.followed(s, ctx, st, id).await?;
                        let Some(source) = source.filter(|r| is_kind(&e.source, r)) else {
                            continue;
                        };
                        if !was && !start_value {
                            self.one_more(s, ctx, t, on, e, id).await?;
                        }
                        Some(source)
                    }
                }
            };
            for (copy, of) in taken {
                let stored = before.map_or(&Value::Null, |b| value(b, copy));
                let v = source.as_ref().map_or(stored, |r| value(r, of));
                let sent = given.get(copy);
                if ctx.cause == Cause::User && sent.is_some_and(|x| x != stored && x != v) {
                    out.refused
                        .push(Reason::new(form_rules::READ_ONLY).with("field", copy.as_str()));
                }
                // A create says "nothing" too, or the column's default would stand in its place.
                if before.is_none() || w.contains_key(copy) || v != stored {
                    out.fields.insert(copy.clone(), v.clone());
                }
            }
        }
        Ok(out)
    }

    /// The records of `t` that follow `source` by `e`, `max` at most, in id order. Read a page at a time: many
    /// records may point at one and follow nothing.
    async fn followers(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        (t, on, e): (&Table, &str, &FollowDecl),
        source: Uuid,
        max: usize,
    ) -> Result<Vec<Uuid>, KernelError> {
        let page = self.limits.list.max;
        let (mut out, mut last) = (vec![], None);
        loop {
            let mut q = ListQuery::default()
                .filter(on, Op::Eq, Value::Uuid(source))
                .order(t.id_column, Dir::Asc)
                .limit(page);
            for (f, v) in &e.when {
                q = q.filter(f, Op::Eq, Value::Text(v.clone()));
            }
            if let Some(id) = last {
                q = q.filter(t.id_column, Op::Gt, Value::Uuid(id));
            }
            let q = query::select_list(t, ctx.tenant, &q, &Residual::Always, self.limits.list)?;
            let rows = s.tx.query(&q).await?;
            for r in &rows {
                let r = db::decode(t, r)?;
                last = link(&r, t.id_column);
                if holds(t, e, &r) {
                    out.extend(last);
                }
            }
            if out.len() >= max || rows.len() < page as usize {
                out.truncate(max);
                return Ok(out);
            }
        }
    }

    /// The limit is asked of a record that starts to follow (decision 4), never of its source.
    #[allow(clippy::too_many_arguments)]
    async fn one_more(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        on: &str,
        e: &FollowDecl,
        source: Uuid,
    ) -> Result<(), KernelError> {
        let max = self.limits.followers as usize;
        // This one is not among them: as stored it does not follow yet.
        if self.followers(s, ctx, (t, on, e), source, max).await?.len() < max {
            return Ok(());
        }
        Err(KernelError::Refused(
            Reason::new(TOO_MANY).with("field", on).with("max", max),
        ))
    }

    /// After a write of a source (`before`, `rec`): each record that follows it takes the changed values, written by
    /// the kernel. One that takes no writes is left as it is; its next own write brings it up to date.
    pub(crate) async fn move_followers(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        before: Option<&Record>,
        rec: &Record,
    ) -> Result<(), KernelError> {
        let (Some(before), Some(id)) = (before, link(rec, t.id_column)) else {
            return Ok(());
        };
        for Followed { by, on, decl: e } in &t.followed {
            let changed = e.fields.values().any(|f| value(before, f) != value(rec, f));
            let ft = self.internal(by)?;
            if !changed
                || !is_kind(&e.source, rec)
                || !self.module_on(&s.tx, ctx.tenant, ft).await?
            {
                continue;
            }
            for f in self.followers(s, ctx, (ft, on, e), id, usize::MAX).await? {
                self.move_one(s, ctx, (ft, on, e), f, id, rec).await?;
            }
        }
        Ok(())
    }

    pub(crate) async fn move_one(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        (t, on, e): (&Table, &str, &FollowDecl),
        id: Uuid,
        source: Uuid,
        rec: &Record,
    ) -> Result<(), KernelError> {
        let Some(cur) = self.follower(s, ctx, t, id).await? else {
            return Ok(());
        };
        if link(&cur, on) != Some(source) || !holds(t, e, &cur) {
            return Ok(());
        }
        if let Some((lc, _)) = t.lifecycle_of(&cur)?
            && let Some(Value::Text(st)) = cur.get(&lc.field)
            && lc.read_only.contains(st)
        {
            return Ok(());
        }
        let fields: Record = (e.fields.iter())
            .filter(|(copy, of)| value(&cur, copy) != value(rec, of))
            .map(|(copy, of)| (copy.clone(), value(rec, of).clone()))
            .collect();
        if fields.is_empty() {
            return Ok(());
        }
        let after = self.write_follower(s, ctx, t, &cur, &fields).await?;
        self.trail_change(
            &s.tx,
            ctx,
            t,
            id,
            FOLLOW,
            None,
            None,
            None,
            Some((&cur, &after)),
        )
        .await?;
        let ev = automations::WriteEvent {
            created: false,
            fields: fields.keys().cloned().collect(),
            from: None,
            to: None,
            command: None,
        };
        let _moving = Moving::of(s);
        self.plan_on_write(s, ctx, t, &ev, &after).await
    }

    /// Is every field record rule `src` reads the followed record's own? The rule judged them there, and is not asked
    /// again of the copy (decision 8).
    pub(crate) async fn judged_on_source(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        rec: &Record,
        src: &str,
    ) -> Result<bool, KernelError> {
        let read = manifest::cel::selected(src, "record");
        for Follow { from, decl: e } in t.follows.iter().filter(|e| e.decl.holds.is_some()) {
            if read.is_empty() || !read.iter().all(|f| e.fields.get(f) == Some(f)) {
                continue;
            }
            let Some((id, table)) = from.and_then(|(on, table)| Some((link(rec, on)?, table)))
            else {
                continue;
            };
            if !holds(t, e, rec) {
                continue;
            }
            // A writer without sight of the source left the copies as they were: nothing here is theirs to mend, and
            // the answer may not depend on the source. One who sees it has just copied its values.
            let st = self.internal(table)?;
            if !self.sees_source(s, ctx, st, id, e).await? {
                return Ok(true);
            }
            let source = self.followed(s, ctx, st, id).await?;
            if source.is_some_and(|r| is_kind(&e.source, &r)) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
