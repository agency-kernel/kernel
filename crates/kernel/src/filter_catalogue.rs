//! Every filter an agency may add to a list (ADR 039 decision 3), computed from the blueprints: the entity's own fields,
//! those of the records one reference away, its counts and lookups, and the fields the agency added. A new field appears
//! here with no other change. It holds names, never a value of a record.
//!
//! - A column no blueprint declares, and a timestamp the kernel stamps, are absent unless the pack filters by them.
//! - A field some people read on their own rows only (`self_view`, `guardian_view`) is absent: no list filters by it
//!   (ADR 004). So is an internal field of a linked record: the hop is judged by `view`, not by `view_internal`.
//! - A sensitive field (`access.sensitive`) is listed as not allowed until the pack names it in `list.filter`.
//! - A count, a lookup and a hop carry the marks of every field they answer by, on the entity that holds it: the field
//!   shown, the fields that match the rows, and the reference followed.
//! - A field the agency added is listed to an editor who reads it on some record: its definition is not theirs (ADR 038).
//! - Asked by who may edit the tenant's settings; anyone else is refused before anything is read.
use std::time::{Duration, Instant};

use kernel_api::{PortResult, Reason, RequestCtx};
use manifest::{Blueprint, CountDecl, Manifest};
use serde::Serialize;
use std::collections::BTreeMap;
use uuid::Uuid;

use crate::catalog::Table;
use crate::filter::{self, Drawn, FilterLimits};
use crate::limits::FilterCost;
use crate::{Kernel, KernelError, Session, query};

/// The block of a page that holds its filters.
pub(crate) const BLOCK: &str = "filters";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// A field of the entity.
    Own,
    /// A field of a record it references.
    Linked,
    /// A count of related records.
    Count,
    /// A value read from a related record.
    Lookup,
    /// A field the agency added.
    Agency,
}

/// Why an entry cannot be chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Refused {
    /// The pack marks it sensitive and does not filter by it.
    Sensitive,
    /// Its type gives a person nothing to choose from.
    Type,
}

/// A name shown to a person: a key of the pack's texts, or the agency's own words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Label {
    Key(String),
    Text(String),
}

/// One declared choice of a field, whether or not a record holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub label: Label,
    /// Shown where a record still holds it, never taken anew.
    pub retired: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// `field`, `<reference>.<field>` or `x.<code>`.
    pub field: String,
    pub label: Label,
    pub group: Group,
    /// The label of the reference a linked field is reached by.
    pub through: Option<Label>,
    pub looks: &'static [&'static str],
    pub operators: Vec<&'static str>,
    /// Its declared choices, in their order: an option, a state, the agency's own list (a list page of it at most).
    /// Empty for any other field.
    pub options: Vec<Choice>,
    /// Served only to who reads internal fields on some row, and matched on those rows alone.
    pub internal: bool,
    /// The tables that hold the internal fields it answers by: a count or a lookup may read several.
    pub internal_on: Vec<String>,
    /// The pack filters by it already, for every agency.
    pub declared: bool,
    /// The pages whose filters show it.
    pub used_on: Vec<String>,
    pub refused: Option<Refused>,
}

/// What a filter on an entry compares.
pub(crate) enum Reads<'a> {
    /// A name of the entity's table, or of the one a reference leads to.
    Column { table: &'a Table, name: String },
    /// A field the agency added: its declared type and the list its choices come from.
    Own { ty: String, list: Option<Uuid> },
}

impl Reads<'_> {
    /// The table and column it compares; none for a field the agency added.
    pub(crate) fn column(&self) -> Option<(&Table, &str)> {
        match self {
            Reads::Column { table, name } => Some((table, name)),
            Reads::Own { .. } => None,
        }
    }

    /// Checks the operator and values of `x`, whether or not the list takes the field yet.
    pub(crate) fn check(&self, x: &filter::Term, lim: &FilterLimits) -> Result<(), KernelError> {
        match self {
            Reads::Column { table, name } => filter::check_values(table, name, x, lim),
            Reads::Own { ty, .. } => filter::check_own_values(ty, x, lim),
        }
    }
}

/// An entry with what it compares.
pub(crate) struct Offer<'a> {
    pub entry: Entry,
    pub reads: Reads<'a>,
}

fn looks(d: Drawn) -> &'static [&'static str] {
    match d {
        Drawn::Choice => &["chips", "list"],
        Drawn::Ref => &["list", "search"],
        Drawn::Text => &["text", "list", "search"],
        Drawn::Number => &["range"],
        Drawn::Date => &["dates", "date_shortcuts"],
        Drawn::YesNo => &["yes_no"],
        Drawn::Nothing => &[],
    }
}

/// What a tenant's own field is drawn as, from its type in the definition.
fn own_drawn(ty: &str) -> Drawn {
    match ty {
        "choice" | "choices" => Drawn::Choice,
        "int" | "decimal" => Drawn::Number,
        "date" => Drawn::Date,
        "bool" => Drawn::YesNo,
        _ => Drawn::Text,
    }
}

/// What `b` marks one of its fields as.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Marks {
    /// Some people read it on their own rows only.
    person: bool,
    sensitive: bool,
    internal: bool,
}

fn marks(b: &Blueprint, field: &str) -> Marks {
    let Some(a) = &b.access else {
        return Marks::default();
    };
    let named = |l: &[String]| l.iter().any(|f| f == field);
    let mut views = a.self_view.iter().chain(&a.guardian_view);
    Marks {
        person: views.any(|v| named(&v.fields)),
        sensitive: named(&a.sensitive),
        internal: named(&a.internal),
    }
}

/// `e` under the marks of the fields it answers by, each with the entity that holds it: none when one of them is in a
/// person view, not allowed when one is sensitive and the pack does not filter by `e` (`declared`).
fn held<'a>(
    mut e: Entry,
    declared: bool,
    by: impl IntoIterator<Item = (&'a Blueprint, &'a str)>,
) -> Option<Entry> {
    for (b, field) in by {
        let m = marks(b, field);
        if m.person {
            return None;
        }
        if m.sensitive && !declared {
            e.refused = Some(Refused::Sensitive);
        }
        if m.internal {
            e.internal = true;
            e.internal_on.push(b.table.clone());
        }
    }
    Some(e)
}

/// Every field the count `c` of `b` answers by, with the entity that holds it: which rows it counts (a count of the rows
/// with one answer tells that answer) and what it adds up or tells apart. Each member is named here, so that a new one
/// does not compile until it is judged.
fn counted_by<'a>(
    m: &'a Manifest,
    b: &'a Blueprint,
    c: &'a CountDecl,
) -> Option<Vec<(&'a Blueprint, &'a str)>> {
    let CountDecl {
        name: _,
        label: _,
        entity,
        by,
        on,
        where_in,
        from_today,
        in_span,
        within,
        at_least,
        meets,
        belongs_to,
        through,
        sum,
        distinct,
        days_to_first,
    } = c;
    let far = m.blueprint(entity)?;
    let mut out: Vec<(&Blueprint, &str)> = vec![(far, by)];
    out.extend(where_in.keys().map(|f| (far, f.as_str())));
    out.extend(from_today.iter().map(|f| (far, f.as_str())));
    out.extend(in_span.iter().map(|s| (far, s.field.as_str())));
    out.extend(within.iter().map(|f| (b, f.as_str())));
    out.extend(at_least.keys().map(|f| (far, f.as_str())));
    if let Some(w) = meets {
        let windows = m.blueprint(&w.entity)?;
        let read = [&w.by].into_iter().chain(w.where_in.keys()).chain(&w.same);
        let read = read.chain(&w.holds).chain(&w.days);
        out.extend(read.map(|f| (windows, f.as_str())));
        if let Some(p) = &w.person {
            let whose = m.blueprint(&p.entity)?;
            let read = [&p.by].into_iter().chain(p.where_in.keys());
            out.extend(read.map(|f| (whose, f.as_str())));
        }
    }
    out.extend(on.iter().map(|f| (b, f.as_str())));
    if let Some(w) = belongs_to {
        let of = m.blueprint(far.field(&w.on)?.single_ref()?)?;
        out.push((far, w.on.as_str()));
        out.extend(w.where_in.keys().map(|f| (of, f.as_str())));
    }
    if let Some(t) = through {
        let link = m.blueprint(&t.entity)?;
        out.extend([(link, t.by.as_str()), (link, t.list.as_str())]);
    }
    if let Some(s) = sum {
        out.extend(s.fields().map(|f| (far, f.as_str())));
    }
    if let Some(d) = distinct {
        out.push((far, d.of.as_str()));
        out.extend(d.with.iter().map(|f| (b, f.as_str())));
    }
    if let Some(d) = days_to_first {
        out.extend([(b, d.from.as_str()), (far, d.to.as_str())]);
    }
    Some(out)
}

/// The choices the pack declares for `field`: its closed list, or the states of the lifecycle it holds.
fn options(b: &Blueprint, field: &str) -> Vec<Choice> {
    let choice = |value: &String, label: String| Choice {
        value: value.clone(),
        label: Label::Key(label),
        retired: false,
    };
    if let Some(l) = b.lifecycle.as_ref().filter(|l| l.field == field) {
        let states = l.states.iter().map(|s| choice(&s.id, s.label.clone()));
        return states.collect();
    }
    let closed = b.field(field).into_iter().flat_map(|f| &f.rules.options);
    let worded = |v: &String| choice(v, format!("option.{}.{field}.{v}", b.entity));
    closed.map(worded).collect()
}

/// The entry of a field the agency added, for who reads it on some record. The choices of its list are read apart.
fn agency(mut d: crate::tenant_fields::Def, locale: Option<&str>) -> Entry {
    Entry {
        field: crate::tenant_fields::name(&d.code),
        label: Label::Text(locale.and_then(|l| d.labels.remove(l)).unwrap_or(d.label)),
        group: Group::Agency,
        through: None,
        looks: looks(own_drawn(&d.ty)),
        operators: filter::own_operators(&d.ty),
        options: vec![],
        internal: d.read_by.is_empty(),
        internal_on: vec![],
        declared: true,
        used_on: vec![],
        refused: None,
    }
}

/// The entry of `field`, a name of `b` (its blueprint) and `t` (its table), or none when it is never offered.
fn entry(b: &Blueprint, t: &Table, field: &str, label: &str, group: Group) -> Option<Entry> {
    let declared = t.list.filter.iter().any(|f| f == field);
    let stamped = t.column(field).is_some_and(|c| c.kernel_owned) || field == t.id_column;
    if (stamped && !declared) || filter::operand(t, field).is_none() {
        return None;
    }
    let (operators, drawn) = filter::offered(t, field);
    let looks = looks(drawn);
    let e = Entry {
        field: field.to_string(),
        label: Label::Key(label.to_string()),
        group,
        through: None,
        looks,
        operators,
        options: options(b, field),
        internal: t.internal.contains(&field),
        internal_on: vec![],
        declared,
        used_on: vec![],
        refused: looks.is_empty().then_some(Refused::Type),
    };
    held(e, declared, [(b, field)])
}

/// The pack's part: everything but the agency's own fields. Nothing of an entity whose module is not `on`.
pub(crate) fn declared(
    cat: &crate::Catalog,
    m: &Manifest,
    b: &Blueprint,
    on: impl Fn(&str) -> bool,
) -> Vec<Entry> {
    let Some(t) = cat.table(&b.table) else {
        return vec![];
    };
    let own = b
        .fields
        .iter()
        .filter_map(|f| entry(b, t, &f.name, &f.label, Group::Own));
    let counts = b.read_model.counts.iter().filter(|c| on(&c.entity));
    let counts = counts.filter_map(|c| {
        let e = entry(b, t, &c.name, &c.label, Group::Count)?;
        let by = counted_by(m, b, c)?;
        let declared = e.declared;
        held(e, declared, by)
    });
    let lookups = b.read_model.lookups.iter().filter(|l| on(&l.entity));
    let lookups = lookups.filter_map(|l| {
        let mut e = entry(b, t, &l.name, &l.label, Group::Lookup)?;
        let far = m.blueprint(&l.entity)?;
        e.options = l.field.as_ref().map_or(vec![], |f| options(far, f));
        // It shows its field, or the display of the record it reads.
        let shown = match &l.field {
            Some(f) => vec![f.as_str()],
            None => far.display_fields(),
        };
        let by = l.where_in.keys().chain([&l.by]).map(String::as_str);
        let by = shown.into_iter().chain(by).map(|f| (far, f));
        let own = l.on.iter().map(|f| (b, f.as_str()));
        let declared = e.declared;
        held(e, declared, by.chain(own))
    });
    let mut out: Vec<Entry> = own.chain(counts).chain(lookups).collect();
    for f in b
        .fields
        .iter()
        .filter(|f| t.refs.contains_key(f.name.as_str()))
    {
        let to = f.ref_to.as_deref().filter(|e| on(e));
        let Some(to) = to.and_then(|e| m.blueprint(e)) else {
            continue;
        };
        let Some(far) = cat.table(&to.table).filter(|x| x.exposed) else {
            continue;
        };
        let followed = t.list.filter.contains(&f.name);
        out.extend(to.fields.iter().filter_map(|g| {
            let mut e = entry(to, far, &g.name, &g.label, Group::Linked)?;
            if e.internal {
                return None;
            }
            e.field = format!("{}.{}", f.name, g.name);
            e.through = Some(Label::Key(f.label.clone()));
            e.operators = filter::offered_linked(far, &g.name);
            e.declared = false;
            // A field of the linked record tells which record it is: the reference's own marks hold here too.
            held(e, followed, [(b, f.name.as_str())])
        }));
    }
    for p in m.ui.pages.values().filter(|p| p.entity == b.entity) {
        let mut nodes = vec![];
        p.root.walk(&mut nodes);
        let shown = |f: &String| {
            nodes
                .iter()
                .any(|n| n.block == BLOCK && n.fields.contains(f))
        };
        for e in out.iter_mut().filter(|e| shown(&e.field)) {
            e.used_on.push(p.id.clone());
        }
    }
    out
}

/// What a filter on a field the pack does not filter by costs on the agency's own data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cost {
    Fine,
    /// It may be published, with a warning.
    Slow,
    Refused,
}

/// An index that finds the rows of a tenant by `field`.
fn indexed(t: &Table, field: &str) -> bool {
    t.indexes.iter().any(|i| {
        let next = i.columns.get(1).map(|c| c.trim_end_matches(" DESC"));
        i.partial.is_none() && next == Some(field)
    })
}

/// A probe the database stopped took longer than allowed.
fn cost(took: Option<Duration>, lim: FilterCost) -> Cost {
    let over = |ms: u32| took.is_none_or(|d| d >= Duration::from_millis(ms.into()));
    match (over(lim.refused_ms), over(lim.slow_ms)) {
        (true, _) => Cost::Refused,
        (_, true) => Cost::Slow,
        _ => Cost::Fine,
    }
}

impl Kernel {
    /// What a filter on `field`, an entry of the catalogue of `b`, would cost; none for one the list takes already.
    /// One field at a time for an agency: a probe holds a connection for as long as it may last.
    pub async fn filter_cost(
        &self,
        ctx: &RequestCtx,
        m: &Manifest,
        b: &Blueprint,
        field: &str,
    ) -> PortResult<Option<Cost>> {
        let all = self.catalogue(ctx, m, b, None, false).await?;
        let e = match all.into_iter().find(|e| e.field == field) {
            Some(e) if e.declared => return Ok(None),
            Some(e) if e.refused.is_none() => e,
            _ => {
                let r = Reason::new("list.not_filterable");
                return Err(KernelError::Invalid(r.with("field", field)).into());
            }
        };
        let t = self.exposed(&b.table)?;
        if e.group == Group::Own && indexed(t, field) {
            return Ok(Some(Cost::Fine));
        }
        let lim = self.limits.filter_cost;
        let turn = (self.probes).take(ctx.tenant, Duration::from_millis(lim.refused_ms.into()))?;
        let timed = self.timed(ctx, m, b, &e, lim).await;
        turn.over();
        Ok(Some(cost(timed?, lim)))
    }

    /// How long the read of `e` takes; none when the database stopped it.
    async fn timed(
        &self,
        ctx: &RequestCtx,
        m: &Manifest,
        b: &Blueprint,
        e: &Entry,
        lim: FilterCost,
    ) -> Result<Option<Duration>, KernelError> {
        let s = self.open(ctx, false).await?;
        let mut stopped = false;
        let read = async {
            let probe = self.probe(&s, ctx, m, b, e).await?;
            s.tx.query(&query::time_limit(ctx.tenant, lim.refused_ms))
                .await?;
            let from = Instant::now();
            let r = s.tx.query(&probe).await;
            let took = from.elapsed();
            stopped = matches!(r, Err(KernelError::Db(_)))
                && took >= Duration::from_millis(lim.refused_ms.into());
            r.map(|_| took)
        }
        .await;
        match self.finish(s, read).await {
            Err(_) if stopped => Ok(None),
            r => r.map(Some),
        }
    }

    /// The read that shows what a filter on `e` costs: what the list would read for it, under the same views. An internal
    /// field is read on every row the caller sees, also where the list would mask it: the answer tells no value.
    pub(crate) async fn probe(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        m: &Manifest,
        b: &Blueprint,
        e: &Entry,
    ) -> Result<query::Built, KernelError> {
        let t = self.exposed(&b.table)?;
        let gone = || KernelError::Config(format!("{}: nothing to time", e.field));
        let far_view;
        let counts;
        let lookups;
        let what = match e.group {
            Group::Own | Group::Agency => query::Probed::Column(&e.field),
            Group::Linked => {
                let (by, field) = e.field.split_once('.').ok_or_else(gone)?;
                let far = self.linked_table(m, b, by)?;
                far_view = self.residual(s, ctx, far, "view")?;
                query::Probed::Linked {
                    by,
                    far,
                    field,
                    view: &far_view,
                }
            }
            Group::Count => {
                counts = self.read_counts(s, ctx, t).await?;
                let c = counts.iter().find(|c| c.name == e.field);
                query::Probed::Count(c.ok_or_else(gone)?)
            }
            Group::Lookup => {
                lookups = self.read_lookups(s, ctx, t).await?;
                let k = lookups.iter().find(|k| k.name == e.field);
                query::Probed::Lookup(k.ok_or_else(gone)?)
            }
        };
        query::filter_probe(t, ctx.tenant, &what, &self.residual(s, ctx, t, "view")?)
    }

    /// The table the reference `by` of `b` leads to.
    fn linked_table(&self, m: &Manifest, b: &Blueprint, by: &str) -> Result<&Table, KernelError> {
        let to = b.field(by).and_then(|f| f.ref_to.as_deref());
        let to = to.and_then(|x| m.blueprint(x));
        let to = to.ok_or_else(|| KernelError::Config(format!("{by}: no record")))?;
        self.exposed(&to.table)
    }

    /// The catalogue of `b` in the caller's own unit of work, each entry with what it compares.
    pub(crate) async fn filters_offered(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        m: &Manifest,
        b: &Blueprint,
        locale: Option<&str>,
    ) -> Result<Vec<Offer<'_>>, KernelError> {
        let t = self.exposed(&b.table)?;
        let on = self.enabled_in(&s.tx, ctx.tenant).await?;
        let mut out = vec![];
        for entry in declared(&self.catalog, m, b, |e| {
            m.module_of_entity(e).is_none_or(|x| on.contains(&x.id))
        }) {
            let (table, name) = match entry.field.split_once('.') {
                Some((by, f)) if entry.group == Group::Linked => (self.linked_table(m, b, by)?, f),
                _ => (t, entry.field.as_str()),
            };
            let name = name.to_string();
            out.push(Offer {
                entry,
                reads: Reads::Column { table, name },
            });
        }
        for d in self.tenant_defs_offered(s, ctx, t).await? {
            let reads = Reads::Own {
                ty: d.ty.clone(),
                list: d.list,
            };
            out.push(Offer {
                entry: agency(d, locale),
                reads,
            });
        }
        Ok(out)
    }

    /// What an agency's filters are held to, for who chooses them: the most in one block (`filters.per_block_max`, as a
    /// publish refuses) and the fewest letters of a search in a filter's values (`filters.values_find_min`).
    pub fn filter_limits(&self) -> (usize, u32) {
        let l = &self.limits;
        (l.overlay.filters, l.filter_values.find_min)
    }

    /// Every filter the caller's agency may add to the list of `b`, and those it may not with the reason.
    pub async fn filter_catalogue(
        &self,
        ctx: &RequestCtx,
        m: &Manifest,
        b: &Blueprint,
        locale: Option<&str>,
    ) -> PortResult<Vec<Entry>> {
        Ok(self.catalogue(ctx, m, b, locale, true).await?)
    }

    /// [`Kernel::filter_catalogue`], with the choices of the agency's own lists read only when `choices`: a cost needs
    /// none.
    async fn catalogue(
        &self,
        ctx: &RequestCtx,
        m: &Manifest,
        b: &Blueprint,
        locale: Option<&str>,
        choices: bool,
    ) -> Result<Vec<Entry>, KernelError> {
        let s = self.open(ctx, false).await?;
        let read = async {
            if !self.settings_allowed(&s, ctx, "edit")? {
                return Err(KernelError::Forbidden);
            }
            let mut all = vec![];
            // Several fields may take their choices from one list.
            let mut lists: BTreeMap<Uuid, Vec<Choice>> = BTreeMap::new();
            for mut o in self.filters_offered(&s, ctx, m, b, locale).await? {
                if let (true, Reads::Own { list: Some(l), .. }) = (choices, &o.reads) {
                    if !lists.contains_key(l) {
                        let held = self.options_of(&s, ctx, *l, locale).await?;
                        let held = held.into_iter().map(|x| Choice {
                            value: x.value.to_string(),
                            label: Label::Text(x.label),
                            retired: x.retired,
                        });
                        lists.insert(*l, held.collect());
                    }
                    o.entry.options = lists[l].clone();
                }
                all.push(o.entry);
            }
            Ok(all)
        }
        .await;
        self.finish(s, read).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Catalog;

    /// The tutoring pack with `from` replaced by `to` in one of its files.
    fn pack(file: &str, from: &str, to: &str) -> (Catalog, Manifest) {
        edited(&[(file, from, to)])
    }

    fn edited(edits: &[(&str, &str, &str)]) -> (Catalog, Manifest) {
        let mut src = manifest::tutoring_sources();
        for (file, from, to) in edits {
            let f = src
                .files
                .iter_mut()
                .find(|(n, _)| n.ends_with(file))
                .unwrap();
            assert!(f.1.contains(from), "{from}");
            let mut text = f.1.replacen(from, to, 1);
            if f.0.contains("/blueprints/") {
                text = manifest::erase::decided(&text);
            }
            f.1 = Box::leak(text.into_boxed_str());
        }
        let m = Manifest::from_sources(&src).unwrap();
        (Catalog::from_manifest(&m), m)
    }

    fn of(c: &Catalog, m: &Manifest, table: &str) -> Vec<Entry> {
        let b = m.blueprints.iter().find(|b| b.table == table).unwrap();
        declared(c, m, b, |_| true)
    }

    fn named<'a>(all: &'a [Entry], field: &str) -> Option<&'a Entry> {
        all.iter().find(|e| e.field == field)
    }

    #[test]
    fn no_kernel_field_is_listed_and_a_declared_filter_always_is() {
        let m = manifest::tutoring();
        let c = Catalog::from_manifest(m);
        for b in &m.blueprints {
            let t = c.table(&b.table).unwrap();
            let all = declared(&c, m, b, |_| true);
            let owned =
                |t: &Table, f: &str| f == t.id_column || t.column(f).is_none_or(|c| c.kernel_owned);
            for e in &all {
                let listed = t.list.filter.contains(&e.field);
                match e.group {
                    Group::Own => {
                        assert!(
                            listed || !owned(t, &e.field),
                            "a kernel field is offered: {}",
                            e.field
                        )
                    }
                    Group::Linked => {
                        let (by, f) = e.field.split_once('.').unwrap();
                        let far = c.table(&t.refs[by]).or_else(|| {
                            let to = m.blueprint(b.field(by)?.ref_to.as_deref()?)?;
                            c.table(&to.table)
                        });
                        let far = far.unwrap();
                        assert!(
                            far.list.filter.iter().any(|x| x == f) || !owned(far, f),
                            "{}",
                            e.field
                        );
                    }
                    _ => {}
                }
                // Nothing to choose from is refused for its type; a sensitive field for what it is.
                if e.refused != Some(Refused::Sensitive) {
                    assert_eq!(e.refused.is_none(), !e.looks.is_empty(), "{}", e.field);
                }
                let (b, t, f) = match e.group {
                    Group::Linked => {
                        let (by, f) = e.field.split_once('.').unwrap();
                        let to = b.field(by).unwrap().ref_to.as_deref().unwrap();
                        let to = m.blueprint(to).unwrap();
                        (to, c.table(&to.table).unwrap(), f)
                    }
                    _ => (b, t, e.field.as_str()),
                };
                assert!(
                    e.group != Group::Linked || !t.internal.contains(&f),
                    "an internal field through a reference: {}",
                    e.field
                );
                let a = b.access.as_ref().unwrap();
                let views = a.self_view.iter().chain(&a.guardian_view);
                assert!(
                    !views.flat_map(|v| &v.fields).any(|x| x == f),
                    "a field of a person view: {}",
                    e.field
                );
            }
            // A lookup shows a field of another entity: no field of a person view there, by any name.
            for l in &b.read_model.lookups {
                let far = m.blueprint(&l.entity).unwrap();
                let a = far.access.as_ref().unwrap();
                let views = a.self_view.iter().chain(&a.guardian_view);
                let of_person =
                    (l.field.iter()).any(|f| views.clone().any(|v| v.fields.contains(f)));
                assert!(
                    !of_person || named(&all, &l.name).is_none(),
                    "a lookup of a person view: {}.{}",
                    b.entity,
                    l.name
                );
            }
            for f in &t.list.filter {
                let e = named(&all, f);
                let ops = filter::operators(t, f);
                // A stored label or a computed column is no field a person chooses here, nor is a field of a person
                // view the pack filters by (ADR 004: it matches only under the read's mask; ADR 039 never offers it).
                let Some(e) = e else {
                    assert!(
                        b.field(f).is_none() || marks(b, f).person,
                        "{}.{f}",
                        b.entity
                    );
                    continue;
                };
                assert!(
                    e.declared && ops.iter().all(|o| e.operators.contains(o)),
                    "{}.{f}",
                    b.entity
                );
            }
        }
    }

    #[test]
    fn a_new_field_appears_and_a_sensitive_one_is_not_allowed_until_the_pack_filters_by_it() {
        let file = "blueprints/individual.yaml";
        let field = "  - { name: city, type: text,";
        let added = format!(
            "  - {{ name: shoe_size, type: int, nullable: true, label: field.individual.city }}\n{field}"
        );
        let (c, m) = pack(file, field, &added);
        let all = of(&c, &m, "individuals");
        let e = named(&all, "shoe_size").expect("a new field");
        assert_eq!(
            (e.looks, e.refused, e.declared),
            (&["range"][..], None, false)
        );
        assert_eq!(e.operators, ["eq", "range", "is_empty", "is_not_empty"]);
        let far = named(&all, "managed_by.shoe_size").expect("through a reference");
        assert_eq!(
            far.operators,
            ["eq", "range"],
            "a hidden record is not told from none"
        );
        assert_eq!(
            far.through,
            Some(Label::Key("field.individual.managed_by".into()))
        );

        let (c, m) = pack(
            file,
            "  internal: [",
            "  sensitive: [establishment_other, department]\n  internal: [",
        );
        let all = of(&c, &m, "individuals");
        for f in ["establishment_other", "managed_by.establishment_other"] {
            assert_eq!(
                named(&all, f).unwrap().refused,
                Some(Refused::Sensitive),
                "{f}"
            );
        }
        let e = named(&all, "department").unwrap();
        assert_eq!(e.refused, None, "marked, and the pack filters by it");
    }

    /// ADR 039 decision 5: what a release no longer allows is not enabled from it on, whatever was published before.
    #[test]
    fn a_field_a_release_marks_sensitive_is_enabled_no_more() {
        use crate::ui_overlays::Addable;
        let file = "blueprints/learner.yaml";
        let inside = "  internal: [email, birth_date, notes]";
        let (c, m) = pack(file, inside, inside);
        assert!(Addable::of(&m, &c).takes("learners", "notes"), "before");
        let marked = format!("  sensitive: [notes]\n{inside}");
        let (c, m) = pack(file, inside, &marked);
        let after = Addable::of(&m, &c);
        assert!(!after.takes("learners", "notes"), "SENSITIVE FIELD ENABLED");
        assert!(after.takes("learners", "email"), "the others stay");
    }

    #[test]
    fn the_contacts_of_a_guest_are_no_filter() {
        let m = manifest::tutoring();
        let c = Catalog::from_manifest(m);
        let all = of(&c, m, "event_guests");
        for f in ["phone", "email", "guardian_name"] {
            let refused = named(&all, f).expect(f).refused;
            assert_eq!(refused, Some(Refused::Sensitive), "A GUEST'S CONTACT: {f}");
        }
    }

    #[test]
    fn a_lookup_is_judged_by_the_field_it_reads() {
        let m = manifest::tutoring();
        let c = Catalog::from_manifest(m);
        let all = of(&c, m, "engagements");
        for f in ["provider_phone", "provider_email"] {
            assert_eq!(named(&all, f), None, "a person's own contact: {f}");
        }
        assert!(named(&all, "provider_label").is_some(), "a name");

        let health = "blueprints/special_need.yaml";
        let mark = (
            health,
            "  entity_type: SpecialNeed\n",
            "  entity_type: SpecialNeed\n  sensitive: [declared, support_note]\n",
        );
        let unfiltered = (
            health,
            "  filter: [person_id, declared]",
            "  filter: [person_id]",
        );
        let refused = |edits: &[(&str, &str, &str)], table: &str, f: &str| {
            let (c, m) = edited(edits);
            named(&of(&c, &m, table), f).expect(f).refused
        };
        let sensitive = Some(Refused::Sensitive);
        let edits = [mark, unfiltered];
        assert_eq!(refused(&edits, "special_needs", "declared"), sensitive);
        assert_eq!(
            refused(&edits, "individuals", "special_needs"),
            sensitive,
            "the same answer, read from the person"
        );
        assert_eq!(
            refused(&[mark], "individuals", "special_needs"),
            sensitive,
            "what another list filters by opens nothing here"
        );
        let people = "blueprints/individual.yaml";
        let named_here = (
            people,
            "  filter: [kind, ",
            "  filter: [special_needs, kind, ",
        );
        let edits = [mark, unfiltered, named_here];
        assert_eq!(refused(&edits, "individuals", "special_needs"), None);
    }

    #[test]
    fn a_count_is_judged_by_every_field_it_answers_by() {
        // The count, its list and entity, the entity that holds a field it answers by, and that field.
        let cases = [
            ("minutes_given", "individual", "Occurrence", "status"),
            ("minutes_given", "individual", "Occurrence", "ends_at"),
            ("children_count", "individual", "Membership", "children"),
            ("children_count", "individual", "Membership", "actor_id"),
            ("expected_count", "occurrence", "Participation", "party_id"),
            ("expected_count", "occurrence", "Occurrence", "provider_id"),
            ("sessions_upcoming", "engagement", "Occurrence", "starts_at"),
            (
                "partners_this_year",
                "membership",
                "SiteProfile",
                "partner_at",
            ),
            ("partners_this_year", "membership", "Membership", "scope"),
            ("tutors_free", "individual", "Capacity", "remaining"),
            ("tutors_free", "individual", "Availability", "party_id"),
            ("tutors_free", "individual", "Availability", "kind"),
            ("tutors_free", "individual", "Availability", "weekday"),
            ("tutors_free", "individual", "Availability", "end_minute"),
            ("tutors_free", "individual", "Availability", "valid_until"),
            ("tutors_free", "individual", "Individual", "status"),
            ("days_to_pair", "individual", "Individual", "entered_on"),
            ("days_to_pair", "individual", "Engagement", "starts_on"),
        ];
        for (count, of_entity, holder, field) in cases {
            let list = format!("blueprints/{of_entity}.yaml");
            let held_by = holder.replace("SiteProfile", "Site_profile").to_lowercase();
            let held_by = format!("blueprints/{held_by}.yaml");
            let ty = format!("  entity_type: {holder}\n");
            let marked = format!("{ty}  sensitive: [{field}]\n");
            let refused = |edits: &[(&str, &str, &str)]| {
                let (c, m) = edited(edits);
                let b = m.blueprint(of_entity).unwrap();
                let all = declared(&c, &m, b, |_| true);
                named(&all, count).expect(count).refused
            };
            let mark = (held_by.as_str(), ty.as_str(), marked.as_str());
            let filtered = manifest::tutoring().blueprint(of_entity).unwrap();
            let filtered = filtered.list.filter.join(", ");
            let without = filtered.replace(&format!(", {count}"), "");
            let (filtered, without) = (format!("[{filtered}]"), format!("[{without}]"));
            let unfiltered = (list.as_str(), filtered.as_str(), without.as_str());
            assert_eq!(
                refused(&[mark, unfiltered]),
                Some(Refused::Sensitive),
                "{count} tells {field}"
            );
            if filtered != without {
                assert_eq!(refused(&[mark]), None, "the pack filters by {count}");
            }
        }
    }

    /// A count limited to the records its rows belong to tells what those records hold, and which one a row names.
    #[test]
    fn a_count_within_a_record_is_judged_by_that_record_too() {
        const AT: &str = "    - { name: tutorials_attended,";
        let seen = format!(
            "    - {{ name: seen, entity: participation, by: party_id, on: actor_id, belongs_to: {{ on: occurrence_id, where: {{ kind: [tutorial] }} }}, label: field.individual.tutorials_attended }}\n{AT}"
        );
        let refused = |edits: &[(&str, &str, &str)]| {
            let (c, m) = edited(edits);
            let b = m.blueprint("individual").unwrap();
            named(&declared(&c, &m, b, |_| true), "seen")
                .expect("seen")
                .refused
        };
        let count = ("blueprints/individual.yaml", AT, seen.as_str());
        assert_eq!(refused(&[count]), None);
        for (holder, field) in [("Occurrence", "kind"), ("Participation", "occurrence_id")] {
            let file = format!("blueprints/{}.yaml", holder.to_lowercase());
            let ty = format!("  entity_type: {holder}\n");
            let marked = format!("{ty}  sensitive: [{field}]\n");
            assert_eq!(
                refused(&[count, (&file, &ty, &marked)]),
                Some(Refused::Sensitive),
                "A COUNT WITHIN TELLS {field}"
            );
        }
    }

    #[test]
    fn a_hop_is_judged_by_its_reference_too() {
        let people = "blueprints/individual.yaml";
        let mark = (
            people,
            "  internal: [email,",
            "  sensitive: [situation_id]\n  internal: [email,",
        );
        let unfiltered = (
            people,
            "legacy_id, situation_id, employer_id",
            "legacy_id, employer_id",
        );
        let hops = ["situation_id.code", "situation_id.label"];
        let (c, m) = edited(&[mark, unfiltered]);
        let all = of(&c, &m, "individuals");
        for f in ["situation_id"].iter().chain(&hops) {
            assert_eq!(
                named(&all, f).unwrap().refused,
                Some(Refused::Sensitive),
                "the reference is sensitive: {f}"
            );
        }
        let (c, m) = edited(&[mark]);
        let all = of(&c, &m, "individuals");
        for f in hops {
            assert_eq!(named(&all, f).unwrap().refused, None, "filtered by: {f}");
        }
        // A reference some people read on their own row only.
        let view = "  self_view: { by: actor, fields: [email,";
        let own = "  self_view: { by: actor, fields: [situation_id, email,";
        // The pack's form rules show fields by the situation, which an internal one may not.
        let src = manifest::tutoring_sources();
        let text = src.files.iter().find(|(n, _)| n.ends_with(people)).unwrap();
        let (_, rules) = text.1.split_once("\nform_rules:\n").unwrap();
        let (rules, _) = rules.split_once("\nlocks:\n").unwrap();
        let rules = format!("form_rules:\n{rules}\n");
        // Nor may the choices of two fields depend on it.
        let by_situation = "depends: [{ on: situation_id, match: situation_ids, or_empty: true, when_empty: any }], ";
        let free = (people, by_situation, "");
        let first = "{ on: situation_id, match: situation_ids, or_empty: true, when_empty: any }, { on: establishment_department";
        let by_area = (people, first, "{ on: establishment_department");
        let (c, m) = edited(&[
            unfiltered,
            (people, &rules, ""),
            by_area,
            free,
            (
                people,
                "  internal: [email,",
                "  internal: [situation_id, situation_label, situation_code, email,",
            ),
            (people, view, own),
        ]);
        let all = of(&c, &m, "individuals");
        assert!(
            !all.iter().any(|e| e.field.starts_with("situation_id")),
            "a person's own reference is followed"
        );
    }

    #[test]
    fn a_filter_is_fine_slow_or_refused_by_the_declared_times() {
        let lim = FilterCost {
            slow_ms: 300,
            refused_ms: 2000,
        };
        let took = |ms| cost(Some(Duration::from_millis(ms)), lim);
        assert_eq!(
            [took(299), took(300), took(1999)],
            [Cost::Fine, Cost::Slow, Cost::Slow]
        );
        assert_eq!([took(2000), cost(None, lim)], [Cost::Refused; 2]);
    }

    #[test]
    fn a_filter_says_which_pages_show_it() {
        let m = manifest::tutoring();
        let c = Catalog::from_manifest(m);
        let all = of(&c, m, "learners");
        assert_eq!(named(&all, "level").unwrap().used_on, ["page.learners"]);
        assert!(
            named(&all, "level_id").is_none_or(|e| e.used_on.is_empty()),
            "only shown elsewhere"
        );
    }

    #[test]
    fn nothing_of_a_module_that_is_off_is_listed() {
        let m = manifest::tutoring();
        let c = Catalog::from_manifest(m);
        let b = m.blueprint("individual").unwrap();
        let off = declared(&c, m, b, |e| e != "org_unit");
        assert!(named(&off, "site_id").is_some());
        assert!(
            !off.iter().any(|e| e.field.starts_with("site_id.")),
            "of the unit"
        );
        let on = declared(&c, m, b, |_| true);
        assert!(on.iter().any(|e| e.field.starts_with("site_id.")));
    }

    /// ADR 039 decision 9: the probe reads the field on every row, and that of a linked record inside the caller's
    /// view of it, each in the caller's tenant.
    #[test]
    fn a_probe_reads_what_the_filter_would() {
        use crate::access::Residual::{Always, Never};
        let cat = Catalog::builtin();
        let (t, far) = (cat.table("learners"), cat.table("org_units"));
        let (t, far) = (t.unwrap(), far.unwrap());
        let sql = |what: &query::Probed, access| {
            let id = kernel_api::TenantId(uuid::Uuid::nil());
            query::filter_probe(t, id, what, access).unwrap().sql
        };
        assert_eq!(
            sql(&query::Probed::Column("notes"), &Never),
            "SELECT count(learners.notes) FROM learners WHERE tenant_id = $1 AND false",
            "THE ROWS THE CALLER SEES"
        );
        let linked = query::Probed::Linked {
            by: "site_id",
            far,
            field: "name",
            view: &Never,
        };
        assert_eq!(
            sql(&linked, &Always),
            "SELECT count(_far._value) FROM learners LEFT JOIN (SELECT id AS _id, name AS _value FROM org_units \
             WHERE tenant_id = $1 AND false) _far ON _far._id = learners.site_id WHERE tenant_id = $1",
            "A LINKED FIELD IS READ"
        );
    }

    #[test]
    fn a_looked_up_choice_has_the_words_of_the_record_it_is_read_from() {
        let m = manifest::tutoring();
        let all = of(&Catalog::from_manifest(m), m, "participations");
        for (field, value, label) in [
            (
                "occurrence_mode",
                "remote",
                "option.occurrence.delivery_mode.remote",
            ),
            ("occurrence_status", "planned", "state.occurrence.planned"),
        ] {
            let options = &named(&all, field).unwrap().options;
            let one = options.iter().find(|o| o.value == value);
            let one = one.expect("A LOOKED-UP LIST WITHOUT ITS CHOICES");
            assert_eq!(one.label, Label::Key(label.into()));
        }
        let name = named(&all, "party_label").unwrap();
        assert!(name.options.is_empty(), "a name is no list");
    }
}
