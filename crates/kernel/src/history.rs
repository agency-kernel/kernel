//! The history of one record: its trail rows (who changed it, how, why), read by anyone who may see the record.
//!
//! - The record is read first under the caller's own view (module wall, access residual): a record the caller
//!   cannot see is "not found", exactly like one that does not exist, and no trail row of it is read.
//! - Rows come newest first, at most the caller's page size (the edge's clamp, never above the kernel's list
//!   maximum); `truncated` says more exist.
//! - Rows are served as the reader may see them: no actor id (only whether the reader acted, `by_me`), and an input
//!   holding a record id only when it names a reference field and the reader can see its target; every other id
//!   input is left out (fail closed: an input declares no target entity).
//! - Each row carries the state change (`from_state`, `to_state`) and the command's other inputs as given (a reason,
//!   a detail, a new slot).
//! - The entries of all records at once ([`Kernel::histories`]) are the same entries, for the roles the tenant lists.
//! - A blueprint may keep the old and the new value of some fields (`history`). They are read by the roles the tenant
//!   lists, each on the records that role itself reaches, and only for the fields it sees there; a reference shows only
//!   when the reader can see what it named, before and after. Nothing here knows an entity, a command or an input name: they come from the trail.
use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use kernel_api::{PortResult, Record, RecordId, RequestCtx, TenantId, Uuid, Value};
use serde_json::Value as J;

use crate::access::Residual;
use crate::catalog::Table;
use crate::command::value_json;
use crate::db::{Param, tx::TenantTx};
use crate::query::Built;
use crate::session::Session;
use crate::{Kernel, KernelError, db, erase, query};

/// One trail row as a reader sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryEntry {
    pub id: Uuid,
    pub at: DateTime<Utc>,
    /// `create`, `update`, a command name, or a kernel action (`view.save`...).
    pub action: String,
    /// The acting principal is the reader (the actor's id is never served: GA17).
    pub by_me: bool,
    /// `user`, `flow`, `timer`... (ADR 018).
    pub cause: String,
    pub from_state: Option<String>,
    pub to_state: Option<String>,
    /// The command's declared inputs as given, each as text (a timestamp in RFC 3339, a number in decimal); a nested
    /// value (an object, a list, an automation's shadow log) is left out; `None` for plain writes. Labels come from the command's declared inputs. An id input
    /// is kept only when it names a reference field whose target the reader can see.
    pub inputs: Option<BTreeMap<String, String>>,
    /// The kept fields this change moved, for a reader the tenant lists (blueprint `history`); empty otherwise.
    pub changes: Vec<FieldChange>,
}

/// A kept field's value before and after a change, as a record serves it (JSON null: it had none).
#[derive(Debug, Clone, PartialEq)]
pub struct FieldChange {
    pub field: String,
    pub from: Value,
    pub to: Value,
}

impl FieldChange {
    /// The change as the API serves it: `{ field, from, to }`.
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({ "field": self.field, "from": value_json(&self.from), "to": value_json(&self.to) })
    }
}

/// A value as the trail kept it.
fn kept(v: &J) -> Value {
    if v.is_null() {
        Value::Null
    } else {
        Value::Json(v.clone())
    }
}

/// The kept fields of `t` (blueprint `history`) that differ between the two rows: `{field: [old, new]}`.
pub(crate) fn changes(
    t: &Table,
    before: &Record,
    after: &Record,
) -> Option<serde_json::Map<String, J>> {
    let value = |r: &Record, f: &String| r.get(f).map_or(J::Null, value_json);
    let moved: serde_json::Map<String, J> = (t.history.iter())
        .flat_map(|h| &h.fields)
        .map(|f| (f, value(before, f), value(after, f)))
        .filter(|(_, old, new)| old != new)
        .map(|(f, old, new)| (f.clone(), J::Array(vec![old, new])))
        .collect();
    (!moved.is_empty()).then_some(moved)
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct History {
    pub entries: Vec<HistoryEntry>,
    /// More rows exist than were read.
    pub truncated: bool,
}

/// What one reader may read of one record's entries.
struct Sight<'t> {
    /// The inputs of its commands, and the entries that tell an internal field.
    inputs: bool,
    /// The actions left out, with whatever their transaction wrote.
    hidden: BTreeSet<&'t str>,
    /// The starts of the runs that follow a hidden action.
    after: Vec<String>,
    /// Whether they are told who asked to erase the person (`TOLD`): asked once an entry says somebody did.
    erase: Option<bool>,
    /// The tenant's own fields they read.
    own: BTreeSet<String>,
    /// The fields whose old and new value they read.
    kept: BTreeSet<String>,
}

/// The records of one answer as its reader sees them, with what they may read of the entries of each.
type Sights<'t> = BTreeMap<Uuid, (Record, Sight<'t>)>;

/// Which entries of all records are asked for ([`Kernel::histories`]).
#[derive(Debug, Clone, Default)]
pub struct Asked {
    /// Older than this (a page's `next`).
    pub before: Option<DateTime<Utc>>,
    /// This time or later.
    pub from: Option<DateTime<Utc>>,
    /// Of this action alone.
    pub action: Option<String>,
    pub limit: u32,
}

/// An entry with the record it is about, as its reader sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordEntry {
    pub id: Uuid,
    pub record: Record,
    pub entry: HistoryEntry,
}

/// A page of [`Kernel::histories`], newest first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Histories {
    pub entries: Vec<RecordEntry>,
    /// Older ones may exist: the `before` of the next page.
    pub next: Option<DateTime<Utc>>,
}

/// Takes one kept field out of a record's earlier entries.
const FORGET: &str = "UPDATE trail SET changes = NULLIF(changes - $4::text, '{}'::jsonb) \
     WHERE tenant_id = $1 AND entity = $2 AND record_id = $3 AND changes ? $4::text RETURNING id";

/// The fixed SQL of this module (guardrails lint).
pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![FORGET]
}

impl Kernel {
    /// A name the tenant now stores short (kernel `shorten`) stays whole nowhere: its change leaves no value in
    /// `changes`, and those of the record's earlier entries go.
    pub(crate) async fn short_names_leave_none(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        t: &Table,
        id: Uuid,
        after: &Record,
        changes: &mut serde_json::Map<String, J>,
    ) -> Result<(), KernelError> {
        if changes.is_empty() {
            return Ok(());
        }
        for f in self.stored_short(tx, tenant, t, after).await? {
            if changes.remove(f).is_none() {
                continue;
            }
            tx.query(&Built {
                sql: FORGET.to_string(),
                params: vec![
                    Param::Uuid(tenant.0),
                    Param::Text(t.name.to_string()),
                    Param::Uuid(id),
                    Param::Text(f.to_string()),
                ],
            })
            .await?;
        }
        Ok(())
    }

    /// The trail of one record the caller may see, newest first, at most `limit` rows (and the list maximum).
    pub async fn history(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        limit: u32,
    ) -> PortResult<History> {
        Ok(self.k_history(ctx, entity, id, limit).await?)
    }

    async fn k_history(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        limit: u32,
    ) -> Result<History, KernelError> {
        let s = self.open(ctx, false).await?;
        let r = async {
            let t = self.exposed(entity)?;
            let mut sights = self.sights(&s, ctx, t, &[id.0]).await?;
            let (_, mut sight) = sights.remove(&id.0).ok_or(KernelError::NotFound)?;
            let tt = self.internal("trail")?;
            let max = limit.clamp(1, self.limits.list.max);
            // The page and `truncated` count the entries the reader sees: read more rows until the page fills.
            let cap = self.limits.list.max.saturating_mul(16).max(max + 1);
            let mut fetch = max.saturating_add(1);
            let (rows, more) = loop {
                let q = query::select_trail(tt, ctx.tenant, t.name, id.0, fetch)?;
                let raw = s.tx.query(&q).await?;
                let more = raw.len() >= fetch as usize;
                let mut all = vec![];
                for row in &raw {
                    all.push(entry(&db::decode(tt, row)?, ctx.actor.0)?);
                }
                // With more rows unread, the oldest time read may have more entries of its transaction there.
                let cut = if more { all.last().map(|e| e.at) } else { None };
                let of_erase = self.of_erase();
                if all.iter().any(|e| of_erase(&e.action)) {
                    self.ask_erase(&s, ctx, t, vec![(id.0, &mut sight)]).await?;
                }
                let whole = sight.hidden.is_empty() && sight.erase == Some(true);
                let seen: Vec<HistoryEntry> = (self.unhidden(&sight, all).into_iter())
                    .filter(|e| whole || Some(e.at) != cut)
                    .collect();
                if seen.len() > max as usize || !more || fetch >= cap {
                    break (seen, more);
                }
                fetch = fetch.saturating_mul(4).min(cap);
            };
            let truncated = rows.len() > max as usize || more;
            let rows: Vec<HistoryEntry> = rows.into_iter().take(max as usize).collect();
            let seen = self
                .seen(&s, ctx, t, rows.iter().map(|e| (&sight, e)))
                .await?;
            let entries = (rows.into_iter())
                .map(|e| told_entry(t, &sight, e, &seen))
                .collect();
            Ok(History { entries, truncated })
        }
        .await;
        self.finish(s, r).await
    }

    /// Those of `ids` whose history the caller may read, each as they read the record, with what they may read of its
    /// entries. It asks as often for a page of records as for one.
    async fn sights<'t>(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &'t Table,
        ids: &[Uuid],
    ) -> Result<Sights<'t>, KernelError> {
        self.module_gate(&s.tx, ctx.tenant, t).await?;
        // The records read in full: one read as a summary only (G41) has no history for the reader, its entries tell
        // other fields; one out of their view is not there (mutation `history-scope`).
        let view = self.residual(s, ctx, t, "view")?;
        if view == Residual::Never || ids.is_empty() {
            return Ok(Sights::new());
        }
        let masks = self.label_masks(s, ctx, t)?;
        let q = query::select_by_ids_masked(t, ctx.tenant, ids, &view, &masks)?;
        let mut records = vec![];
        for row in &s.tx.query(&q).await? {
            let r = db::decode(t, row)?;
            let Some(Value::Uuid(id)) = r.get(t.id_column) else {
                return Err(KernelError::Config(format!("{}: no id", t.name)));
            };
            records.push((*id, r));
        }
        let ids: Vec<Uuid> = records.iter().map(|(id, _)| *id).collect();
        // A reader who may not see a record's internal fields (ADR 004 field masks) sees no command inputs
        // either: a return's reason and detail are the internal review those fields hold.
        let shown = self.internal_shown_of(s, ctx, t, &ids).await?;
        // Nor the entries of writes that may set an internal field (a return's time is the hidden
        // `returned_at`, a reopening tells the hidden reason), nor any entry written in the same transaction
        // as one (it carries the same time: an automation's run entry after its command, for one).
        let setting = crate::masks::actions_setting_internal(t);
        // ... nor the runs that follow one: they come later, in a transaction of their own.
        let declared = self.config.as_ref().map(|c| &c.automations.after);
        let after: Vec<String> = (declared.into_iter().flatten())
            .filter(|(_, table, cmds)| {
                *table == t.name && cmds.iter().any(|c| setting.contains(c.as_str()))
            })
            .map(|(flow, _, _)| format!("{flow}@"))
            .collect();
        // A tenant's fields have a reader rule of their own (ADR 038): their entries name them to who reads them.
        let mut own = self.tenant_fields_read(s, ctx, t, &ids).await?;
        let mut kept = self.kept_fields(s, ctx, t, &ids).await?;
        let sight = |(id, record): (Uuid, Record)| {
            let inputs = shown.contains(&id);
            let sight = Sight {
                inputs,
                hidden: if inputs {
                    BTreeSet::new()
                } else {
                    setting.clone()
                },
                after: if inputs { vec![] } else { after.clone() },
                erase: t.person_status.is_none().then_some(true),
                own: own.remove(&id).unwrap_or_default(),
                kept: kept.remove(&id).unwrap_or_default(),
            };
            (id, (record, sight))
        };
        Ok(records.into_iter().map(sight).collect())
    }

    /// That somebody asked to erase the person, or stopped it, is told to who may erase them alone. Asked once for each
    /// of these, whose entries say so; one the caller has no right to erase at all costs nothing more.
    async fn ask_erase(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        of: Vec<(Uuid, &mut Sight<'_>)>,
    ) -> Result<(), KernelError> {
        let of: Vec<_> = (of.into_iter())
            .filter(|(_, sight)| sight.erase.is_none())
            .collect();
        if of.is_empty() {
            return Ok(());
        }
        let may = match self.residual(s, ctx, t, "erase")? {
            Residual::Never => BTreeSet::new(),
            r => {
                let ids: Vec<Uuid> = of.iter().map(|(id, _)| *id).collect();
                let q = query::ids_matching(t, ctx.tenant, &ids, &r)?;
                let rows = s.tx.query(&q).await?;
                rows.iter().map(|r| r.get::<_, Uuid>(0)).collect()
            }
        };
        for (id, sight) in of {
            let told =
                may.contains(&id) && self.is_told_of_erase(s, ctx, t.name, RecordId(id)).await?;
            sight.erase = Some(told);
        }
        Ok(())
    }

    /// Which actions say that somebody asked to erase a person or stopped it: what staff did, and the runs of the
    /// automations that told them, shadow ones as well: `<flow>@v<n>`.
    fn of_erase(&self) -> impl Fn(&str) -> bool + use<> {
        let runs: Vec<String> = (self.erase_flows().into_keys())
            .map(|flow| format!("{flow}@"))
            .collect();
        move |action| erase::TOLD.contains(&action) || runs.iter().any(|f| action.starts_with(f))
    }

    /// The entries of one record the reader may know of.
    fn unhidden(&self, sight: &Sight, all: Vec<HistoryEntry>) -> Vec<HistoryEntry> {
        // Nor that an automation judged an internal field: its run is there only when the field said so. Whether
        // a version the pack no longer lists did is not known any more, so its runs are left out too.
        let told = |action: &str| {
            let flows = self.config.as_ref().map(|c| &c.automations);
            let flow = action.split_once('@').map_or(action, |(f, _)| f);
            let version = action.strip_suffix(".shadow").unwrap_or(action);
            let retired = |a: &crate::automations::Declarations| {
                flow.starts_with("automation.") && !a.listed.contains(version)
            };
            !sight.inputs && flows.is_some_and(|a| a.internal.contains(flow) || retired(a))
        };
        let (hidden, after) = (&sight.hidden, &sight.after);
        let of_erase = self.of_erase();
        let asked = |action: &str| sight.erase != Some(true) && of_erase(action);
        let is_hidden = |action: &str| {
            asked(action) || hidden.contains(action) || after.iter().any(|f| action.starts_with(f))
        };
        let hidden_at: BTreeSet<DateTime<Utc>> = all
            .iter()
            .filter(|e| is_hidden(&e.action))
            .map(|e| e.at)
            .collect();
        all.into_iter()
            .filter(|e| !hidden_at.contains(&e.at))
            .filter(|e| !told(&e.action))
            .collect()
    }

    /// The records these entries name, of those their reader may read about, that the caller sees: one question for each
    /// table, however many entries.
    async fn seen<'a>(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        entries: impl Iterator<Item = (&'a Sight<'a>, &'a HistoryEntry)>,
    ) -> Result<Seen, KernelError> {
        let mut asked: BTreeMap<&str, BTreeSet<Uuid>> = BTreeMap::new();
        for (sight, e) in entries {
            let inputs = e.inputs.iter().flatten().filter(|_| sight.inputs);
            for (k, v) in inputs {
                if let (Some(target), Ok(id)) = (ref_target(t, k), Uuid::parse_str(v)) {
                    asked.entry(target).or_default().insert(id);
                }
            }
            for c in e.changes.iter().filter(|c| sight.kept.contains(&c.field)) {
                if let Some(target) = changed_target(t, &c.field) {
                    let ids = named(&c.from).chain(named(&c.to)).flatten();
                    asked.entry(target).or_default().extend(ids);
                }
            }
        }
        let mut seen = Seen::new();
        for (target, ids) in asked {
            let tt = self.exposed(target)?;
            let view = self.residual(s, ctx, tt, "view")?;
            if view == Residual::Never {
                continue;
            }
            let ids: Vec<Uuid> = ids.into_iter().collect();
            let q = query::ids_matching(tt, ctx.tenant, &ids, &view)?;
            let there = s.tx.query(&q).await?;
            seen.extend((there.iter()).map(|r| (target.to_string(), r.get::<_, Uuid>(0))));
        }
        Ok(seen)
    }

    /// The newest entries of all the records of `entity` a listed role of the caller reaches (blueprint `history`),
    /// each read as [`Kernel::history`] serves it. Nobody sees more here than record by record.
    pub async fn histories(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        asked: &Asked,
    ) -> PortResult<Histories> {
        let s = self.open(ctx, false).await?;
        let r = self.s_histories(&s, ctx, entity, asked).await;
        Ok(self.finish(s, r).await?)
    }

    async fn s_histories(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        entity: &str,
        asked: &Asked,
    ) -> Result<Histories, KernelError> {
        let t = self.exposed(entity)?;
        self.module_gate(&s.tx, ctx.tenant, t).await?;
        let Some(h) = &t.history else {
            return Err(KernelError::NotFound);
        };
        let listed = self.history_readers(s, ctx, h).await?;
        let reach = self.residual_held(s, ctx, t, Some(&listed), false, "view")?;
        if reach == Residual::Never {
            return Ok(Histories::default());
        }
        let tt = self.internal("trail")?;
        let limit = asked.limit.clamp(1, self.limits.list.max);
        let max = limit as usize;
        let cap = self.limits.list.max.saturating_mul(16) as usize;
        // Twice a page: some rows are hidden, and the oldest time read is left for the next read.
        let mut fetch = limit.saturating_mul(2).saturating_add(1);
        let (mut asked, mut read) = (asked.clone(), 0usize);
        let (mut sights, mut shown, mut oldest) = (Sights::new(), vec![], None);
        // Each read goes on where the last one ended: no row is read twice, no record asked about twice.
        let more = loop {
            let q = query::select_trails(tt, ctx.tenant, t, &reach, &asked, fetch)?;
            let raw = s.tx.query(&q).await?;
            read += raw.len();
            let more = raw.len() >= fetch as usize;
            let mut rows = vec![];
            for row in &raw {
                let r = db::decode(tt, row)?;
                let Some(Value::Uuid(id)) = r.get("record_id") else {
                    return Err(KernelError::Config("trail.record_id is no uuid".into()));
                };
                rows.push((*id, entry(&r, ctx.actor.0)?));
            }
            if more {
                // What is hidden is judged by all a transaction wrote: the oldest time read may have more rows.
                let cut = rows.last().map(|(_, e)| e.at);
                rows.retain(|(_, e)| Some(e.at) != cut);
                if rows.is_empty() {
                    // One transaction wrote more than was read: a page that has an entry leaves it to the next one.
                    if !shown.is_empty() {
                        break true;
                    }
                    fetch = fetch.saturating_mul(4);
                    continue;
                }
            }
            oldest = rows.last().map(|(_, e)| e.at).or(oldest);
            asked.before = oldest;
            let asks = |e: &HistoryEntry| asked.action.as_ref().is_none_or(|a| *a == e.action);
            let mut of: BTreeMap<Uuid, Vec<HistoryEntry>> = BTreeMap::new();
            for (id, e) in rows {
                of.entry(id).or_default().push(e);
            }
            of.retain(|_, all| all.iter().any(asks));
            let new: Vec<Uuid> = (of.keys().copied())
                .filter(|id| !sights.contains_key(id))
                .collect();
            sights.extend(self.sights(s, ctx, t, &new).await?);
            let of_erase = self.of_erase();
            let tells = |all: &Vec<HistoryEntry>| all.iter().any(|e| of_erase(&e.action));
            let telling = (sights.iter_mut())
                .filter(|(id, _)| of.get(id).is_some_and(tells))
                .map(|(id, (_, sight))| (*id, sight))
                .collect();
            self.ask_erase(s, ctx, t, telling).await?;
            for (id, all) in of {
                if let Some((_, sight)) = sights.get(&id) {
                    let all = self.unhidden(sight, all).into_iter().filter(asks);
                    shown.extend(all.map(|e| (id, e)));
                }
            }
            if !more || shown.len() > max || read >= cap {
                break more;
            }
            fetch = fetch
                .saturating_mul(4)
                .min(self.limits.list.max.saturating_mul(16));
        };
        shown.sort_by_key(|(_, e)| std::cmp::Reverse((e.at, e.id)));
        // `next` tells the time of an entry the reader sees, never of one hidden from them, unless a whole read of
        // rows holds none. A page ends between two transactions: one larger than a page is served whole.
        let cut = shown.get(max).map(|(_, e)| e.at);
        if let Some(cut) = cut {
            let whole = shown[0].1.at == cut;
            shown.retain(|(_, e)| e.at > cut || (whole && e.at == cut));
        }
        let last = shown.last().map(|(_, e)| e.at);
        let next = (cut.is_some() || more).then_some(last.or(oldest)).flatten();
        let named = (shown.iter()).filter_map(|(id, e)| Some((&sights.get(id)?.1, e)));
        let seen = self.seen(s, ctx, t, named).await?;
        let entries = (shown.into_iter())
            .filter_map(|(id, e)| {
                let (record, sight) = sights.get(&id)?;
                let (record, entry) = (record.clone(), told_entry(t, sight, e, &seen));
                Some(RecordEntry { id, record, entry })
            })
            .collect();
        Ok(Histories { entries, next })
    }

    /// The roles the tenant lists for this history.
    async fn history_readers(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        h: &manifest::HistoryDecl,
    ) -> Result<Vec<String>, KernelError> {
        let v = self.setting_in_str(&s.tx, ctx.tenant, &h.roles_key).await?;
        serde_json::from_value(v)
            .map_err(|e| KernelError::Config(format!("{}: not a list: {e}", h.roles_key)))
    }

    /// For each of `ids`, the kept fields whose values the caller reads there: none without a role the tenant lists that
    /// reaches it, and an internal field only where such a role sees it.
    async fn kept_fields(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        ids: &[Uuid],
    ) -> Result<BTreeMap<Uuid, BTreeSet<String>>, KernelError> {
        let Some(h) = &t.history else {
            return Ok(BTreeMap::new());
        };
        let listed = self.history_readers(s, ctx, h).await?;
        let there = self.reached_as(s, ctx, t, ids, &listed, "view").await?;
        let inside = if h.fields.iter().any(|f| t.internal.contains(&f.as_str())) {
            self.reached_as(s, ctx, t, ids, &listed, "view_internal")
                .await?
        } else {
            BTreeSet::new()
        };
        let fields = |id: Uuid| {
            let internal = inside.contains(&id);
            let read = (h.fields.iter())
                .filter(|f| internal || !t.internal.contains(&f.as_str()))
                .cloned()
                .collect();
            (id, read)
        };
        Ok(there.into_iter().map(fields).collect())
    }

    /// The roles the tenant lists for the history of `t`'s records, when the caller holds one that reaches this record.
    pub(crate) async fn history_roles(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
    ) -> Result<Option<Vec<String>>, KernelError> {
        let Some(h) = &t.history else {
            return Ok(None);
        };
        let listed = self.history_readers(s, ctx, h).await?;
        let there = self.reached_as(s, ctx, t, &[id], &listed, "view").await?;
        Ok(there.contains(&id).then_some(listed))
    }

    /// The records among `ids` that the caller's roles among `listed` may do `action` on by themselves.
    async fn reached_as(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        ids: &[Uuid],
        listed: &[String],
        action: &str,
    ) -> Result<BTreeSet<Uuid>, KernelError> {
        Ok(
            match self.residual_held(s, ctx, t, Some(listed), false, action)? {
                Residual::Always => ids.iter().copied().collect(),
                Residual::Never => BTreeSet::new(),
                r => (s.tx)
                    .query(&query::ids_matching(t, ctx.tenant, ids, &r)?)
                    .await?
                    .iter()
                    .map(|row| row.get::<_, Uuid>(0))
                    .collect(),
            },
        )
    }
}

/// An entry with the inputs and the kept values its reader may see (`seen`: the records it names that they see).
fn told_entry(t: &Table, sight: &Sight<'_>, mut e: HistoryEntry, seen: &Seen) -> HistoryEntry {
    let sees = |target: &str, id: Uuid| seen.contains(&(target.to_string(), id));
    let own = |k: &str| {
        k.split_once('.')
            .is_some_and(|(p, _)| p == crate::tenant_fields::PREFIX)
    };
    // An id is kept only for a reference field whose target the reader can view.
    let shown = |k: &String, v: &String| {
        let Ok(id) = Uuid::parse_str(v) else {
            return true;
        };
        ref_target(t, k).is_some_and(|target| sees(target, id))
    };
    if let Some(mut inputs) = e.inputs.take() {
        inputs.retain(|k, v| match own(k) {
            true => sight.own.contains(k),
            false => sight.inputs && shown(k, v),
        });
        e.inputs = (sight.inputs || !inputs.is_empty()).then_some(inputs);
    }
    // Every record a changed reference named, before and after, is one the reader can see.
    let names_seen = |c: &FieldChange| {
        let Some(target) = changed_target(t, &c.field) else {
            return true;
        };
        let mut ids = named(&c.from).chain(named(&c.to));
        ids.all(|id| id.is_some_and(|id| sees(target, id)))
    };
    e.changes
        .retain(|c| sight.kept.contains(&c.field) && names_seen(c));
    e
}

/// The records an answer names that its reader sees, by table and id.
type Seen = BTreeSet<(String, Uuid)>;

/// The table a kept field points at, one record or a list of them; `None` for a field that is no reference.
fn changed_target<'a>(t: &'a Table, field: &str) -> Option<&'a str> {
    let list = t.ref_lists.get(field);
    ref_target(t, field).or(list.map(|l| l.target.as_str()))
}

/// The ids a reference value holds, one or a list; `None` for anything else in it (then nothing of it is shown).
fn named(v: &Value) -> impl Iterator<Item = Option<Uuid>> + '_ {
    let one = |v: &J| v.as_str().and_then(|s| Uuid::parse_str(s).ok());
    let all: Vec<Option<Uuid>> = match v {
        Value::Json(J::Array(l)) => l.iter().map(one).collect(),
        Value::Json(v) => vec![one(v)],
        Value::Null => vec![],
        _ => vec![None],
    };
    all.into_iter()
}

/// The table a reference field points at; `None` for any other name (its id input is then left out).
fn ref_target<'a>(t: &'a Table, field: &str) -> Option<&'a str> {
    t.refs.get(field).map(String::as_str)
}

fn entry(r: &kernel_api::Record, me: Uuid) -> Result<HistoryEntry, KernelError> {
    let text = |k: &str| match r.get(k) {
        Some(Value::Text(s)) => Some(s.clone()),
        _ => None,
    };
    let uuid = |k: &str| match r.get(k) {
        Some(Value::Uuid(u)) => Ok(*u),
        _ => Err(KernelError::Config(format!("trail.{k} is not a uuid"))),
    };
    let actor_id = uuid("actor_id")?;
    Ok(HistoryEntry {
        id: uuid("id")?,
        at: match r.get("at") {
            Some(Value::Time(t)) => *t,
            _ => return Err(KernelError::Config("trail.at is not a time".into())),
        },
        action: text("action").unwrap_or_default(),
        by_me: actor_id == me,
        cause: text("cause").unwrap_or_default(),
        from_state: text("from_state"),
        to_state: text("to_state"),
        inputs: match r.get("inputs") {
            Some(Value::Json(serde_json::Value::Object(o))) => Some(
                // Scalars only (fail closed): a nested value (an automation's shadow log, `{"would": [...]}`) may
                // hold ids of records the reader cannot see, and nothing here can check them; it is left out.
                o.iter()
                    .filter_map(|(k, v)| {
                        let text = match v {
                            serde_json::Value::String(s) => s.clone(),
                            serde_json::Value::Number(n) => n.to_string(),
                            serde_json::Value::Bool(b) => b.to_string(),
                            _ => return None,
                        };
                        Some((k.clone(), text))
                    })
                    .collect(),
            ),
            _ => None,
        },
        changes: match r.get("changes") {
            Some(Value::Json(J::Object(o))) => (o.iter())
                .filter_map(|(f, v)| {
                    let [from, to] = v.as_array()?.as_slice() else {
                        return None;
                    };
                    Some(FieldChange {
                        field: f.clone(),
                        from: kept(from),
                        to: kept(to),
                    })
                })
                .collect(),
            _ => vec![],
        },
    })
}
