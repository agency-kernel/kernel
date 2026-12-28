//! An agency's filters as one reader is given them (ADR 039): those of their roles and device, on fields and values they
//! may read. One that a pack upgrade or a lost right took away is left out without a word: the page never breaks and
//! never says that something is missing. The admin read lists the stale ones.
use std::collections::BTreeSet;

use kernel_api::RequestCtx;
use kernel_api::targets::{Dimension, Targets};
use manifest::Manifest;
use serde_json::Value as J;
use uuid::Uuid;

use super::doc::OverlayDoc;
use super::filters::{Choices, FilterItem, FilterOverlay, entity, one};
use crate::access::Residual;
use crate::catalog::Table;
use crate::filter_catalogue::{Group, Label, Offer};
use crate::{Kernel, KernelError, Session, tenant_fields};

/// The filters of one block of a page. They replace the pack's, even when none is left for this reader.
#[derive(Debug, Clone)]
pub struct ServedFilters {
    pub page: String,
    pub node: String,
    pub items: Vec<ServedFilter>,
}

#[derive(Debug, Clone)]
pub struct ServedFilter {
    /// The agency's choice, its values and default cut to what the reader sees.
    pub item: FilterItem,
    /// The field's own name, for a filter the agency gave none.
    pub label: Label,
    /// The entity whose metadata describes the field, for one of a linked record.
    pub entity: Option<String>,
}

/// The filters of a document that the settings' editors have to look at, each by its place (`filters.<i>.items.<j>`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Broken {
    /// Those that name what the pack no longer has or no longer allows: a page, a field, a look, an operator, a value.
    pub stale: Vec<String>,
    /// Those that name a record, or a field the agency added, that is gone or that this reader may not see: never which
    /// of the two, or a hidden record would be told from none.
    pub unseen: Vec<String>,
}

impl Kernel {
    /// The live filters of the pages of `of` for the caller. Without a platform in `on`, only those of every device.
    pub(super) async fn filters_for(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        m: &Manifest,
        of: &str,
        live: &OverlayDoc,
        (on, locale): (&Targets, Option<&str>),
    ) -> Result<Vec<ServedFilters>, KernelError> {
        let blocks = live.filters.iter().filter(|f| entity(m, f) == Ok(of));
        let blocks: Vec<_> = blocks.collect();
        let Some(b) = m.blueprint(of).filter(|_| !blocks.is_empty()) else {
            return Ok(vec![]);
        };
        let t = self.exposed(&b.table)?;
        let offers = self.filters_offered(s, ctx, m, b, locale).await?;
        let summary = self.read_view(s, ctx, t)?.summary_only;
        let platform = on.one(Dimension::Platform);
        let derived = self.derived_read(s, ctx, t, &blocks, &offers).await?;
        let mut out = vec![];
        for f in blocks {
            let mut items = vec![];
            for x in &f.items {
                let device = x.devices.is_empty()
                    || platform.is_some_and(|p| x.devices.iter().any(|d| d == p));
                let role = x.roles.is_empty() || {
                    let mine = &s.principal.roles;
                    x.roles.iter().any(|r| mine.iter().any(|h| h == r))
                };
                let offer = offers.iter().find(|o| o.entry.field == x.field);
                let (true, true, Some(o)) = (device, role, offer) else {
                    continue;
                };
                let by = x.field.split('.').next().unwrap_or_default();
                // A list with rows read as a summary refuses a filter on any other field (`masks::summary_terms`).
                if (summary && !t.summary.contains(&by))
                    || !self.filter_read(s, ctx, t, &derived, o)?
                {
                    continue;
                }
                let Some(item) = self.cut(s, ctx, x, o).await? else {
                    continue;
                };
                let linked = matches!(o.entry.group, Group::Linked);
                let to = linked.then(|| b.field(by)?.ref_to.clone()).flatten();
                items.push(ServedFilter {
                    item,
                    label: o.entry.label.clone(),
                    entity: to,
                });
            }
            let left: BTreeSet<String> = items.iter().map(|x| x.item.id.clone()).collect();
            for x in &mut items {
                x.item.parent = x.item.parent.take().filter(|p| left.contains(p));
            }
            out.push(ServedFilters {
                page: f.page.clone(),
                node: f.node.clone(),
                items,
            });
        }
        Ok(out)
    }

    /// The counts and lookups of `t` that this caller reads on some row, by name: under the
    /// very views the list computes them with. Read only when a filter of `blocks` is on one.
    async fn derived_read(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        blocks: &[&FilterOverlay],
        offers: &[Offer<'_>],
    ) -> Result<BTreeSet<&'static str>, KernelError> {
        let on = |g: Group| {
            let mut names = blocks.iter().flat_map(|f| &f.items).map(|x| &x.field);
            names.any(|n| {
                let mut of = offers.iter();
                of.any(|o| o.entry.group == g && o.entry.field == *n)
            })
        };
        let mut out = BTreeSet::new();
        if on(Group::Count) {
            let all = self.read_counts(s, ctx, t).await?;
            out.extend(all.iter().filter(|c| c.read()).map(|c| c.name));
        }
        if on(Group::Lookup) {
            let all = self.read_lookups(s, ctx, t).await?;
            out.extend(all.iter().filter(|l| l.read()).map(|l| l.name));
        }
        Ok(out)
    }

    /// May the caller filter by this entry? An internal field only for who may read it on some row: it matches, offers and
    /// counts those rows alone (the row mask of ADR 004). A field of a linked record only for who may see such records. A
    /// count or a lookup (`derived`) only for who reads what it is made of, the internal fields of each table
    /// included.
    /// The agency's own fields are offered by their readers.
    fn filter_read(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        derived: &BTreeSet<&'static str>,
        o: &Offer<'_>,
    ) -> Result<bool, KernelError> {
        let Some((far, _)) = o.reads.column() else {
            return Ok(true);
        };
        let by = o.entry.field.split('.').next().unwrap_or_default();
        if t.internal.contains(&by) && self.residual(s, ctx, t, "view_internal")? == Residual::Never
        {
            return Ok(false);
        }
        Ok(match o.entry.group {
            Group::Linked => self.residual(s, ctx, far, "view")? != Residual::Never,
            Group::Count | Group::Lookup => {
                let mut read = derived.contains(by);
                for on in &o.entry.internal_on {
                    let on = self.catalog.table(on).filter(|x| x.exposed);
                    read &= match on {
                        Some(on) => self.residual(s, ctx, on, "view_internal")? != Residual::Never,
                        None => false,
                    };
                }
                read
            }
            Group::Own | Group::Agency => true,
        })
    }

    /// `x` with the values the caller sees; none when nothing is left to choose, or when its field no longer takes it.
    async fn cut(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        x: &FilterItem,
        o: &Offer<'_>,
    ) -> Result<Option<FilterItem>, KernelError> {
        let lim = &self.limits.filter;
        let mut x = x.clone();
        if x.chooses() {
            let seen = self.records_of(s, ctx, &x, o).await?;
            let y = x.clone();
            let ok = |v: &str| {
                let id = Uuid::parse_str(v);
                let shown = seen
                    .as_ref()
                    .is_none_or(|k| id.is_ok_and(|i| k.contains(&i)));
                shown && y.takes(v, o, lim)
            };
            if let Choices::Pick(v) = &mut x.values {
                v.retain(|v| ok(v));
                if v.is_empty() {
                    return Ok(None);
                }
            }
            x.default = match x.default.take() {
                Some(J::Array(v)) => {
                    let v: Vec<J> = v
                        .into_iter()
                        .filter(|v| v.as_str().is_some_and(ok))
                        .collect();
                    (!v.is_empty()).then_some(J::Array(v))
                }
                Some(J::String(v)) => ok(&v).then_some(J::String(v)),
                d => d,
            };
        }
        x.locked &= x.default.is_some();
        Ok((o.entry.refused.is_none() && one(&x, "", o, lim).is_empty()).then_some(x))
    }

    /// The filters of `doc` that a page leaves out for everyone, and those this reader cannot judge.
    pub(super) async fn broken_filters(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        m: &Manifest,
        doc: &OverlayDoc,
    ) -> Result<Broken, KernelError> {
        let offers = self.offers_of(s, ctx, m, doc).await?;
        let lim = &self.limits.filter;
        let mut out = Broken::default();
        for (i, f) in doc.filters.iter().enumerate() {
            let offered = match entity(m, f) {
                Ok(e) => offers.get(e).map(Vec::as_slice).unwrap_or_default(),
                Err(what) => {
                    out.stale.push(format!("filters.{i}.{what}"));
                    continue;
                }
            };
            for (j, x) in f.items.iter().enumerate() {
                let at = format!("filters.{i}.items.{j}");
                match offered.iter().find(|o| o.entry.field == x.field) {
                    None if x.field.split('.').next() == Some(tenant_fields::PREFIX) => {
                        out.unseen.push(at)
                    }
                    Some(o) if o.entry.refused.is_none() && one(x, "", o, lim).is_empty() => {
                        if !self.names_records(s, ctx, x, o).await? {
                            out.unseen.push(at);
                        }
                    }
                    _ => out.stale.push(at),
                }
            }
        }
        Ok(out)
    }
}
