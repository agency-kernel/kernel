//! The fields an agency's published filters let its list filter by, beside the pack's (ADR 039 decision 5): in the
//! records list, its count, its values and its export, and in saved views. They are read from the live document in the
//! caller's own tenant, so another agency's request on the same field is refused as before. A field is one for every
//! reader of the agency; what a reader gets is still cut by their rights, and the roles a filter names decide only who
//! is offered the control. Whoever may publish them reads the values of a field before that, to choose from.
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::RequestCtx;
use manifest::Manifest;

use super::OverlayDoc;
use crate::catalog::{Catalog, Table};
use crate::filter::{self, Drawn, Plan};
use crate::filter_catalogue::{BLOCK, declared};
use crate::{Kernel, KernelError, Session};

/// What a filter may enable, from the pack: by table, the pages with a filter block and the fields the catalogue
/// offers with an operator the pack's list does not take.
#[derive(Debug, Clone, Default)]
pub(crate) struct Addable(BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>);

impl Addable {
    pub(crate) fn of(m: &Manifest, cat: &Catalog) -> Self {
        let mut out = Addable::default();
        for p in m.ui.pages.values() {
            let mut all = vec![];
            p.root.walk(&mut all);
            let Some(b) = m.blueprint(&p.entity) else {
                continue;
            };
            if !all.iter().any(|n| n.block == BLOCK) {
                continue;
            }
            let Some(t) = cat.table(&b.table) else {
                continue;
            };
            let fields = || {
                let all = declared(cat, m, b, |_| true).into_iter();
                let free = all.filter(|e| {
                    let taken = filter::operators(t, &e.field);
                    let more = e.operators.iter().any(|o| !taken.contains(o));
                    e.refused.is_none() && more
                });
                free.map(|e| e.field).collect()
            };
            let of = out.0.entry(b.table.clone());
            of.or_insert_with(|| (BTreeSet::new(), fields()))
                .0
                .insert(p.id.clone());
        }
        out
    }

    /// May an agency's filter let the list of `table` take `field`?
    #[cfg(test)]
    pub(crate) fn takes(&self, table: &str, field: &str) -> bool {
        self.0.get(table).is_some_and(|(_, f)| f.contains(field))
    }

    /// The fields the filters of `live` enable in the list of `table`: those of its own pages, never of another list's.
    fn on(&self, table: &str, live: &OverlayDoc) -> BTreeSet<String> {
        let Some((pages, fields)) = self.0.get(table) else {
            return BTreeSet::new();
        };
        let of = live.filters.iter().filter(|f| pages.contains(&f.page));
        of.flat_map(|f| f.items.iter().map(|x| x.field.clone()))
            .filter(|f| fields.contains(f))
            .collect()
    }
}

/// `t` with its list taking `on` too, with every operator the catalogue offers.
/// The marks of a field stay: an internal one matches only the rows where the reader reads it.
fn opened(t: &Table, on: impl IntoIterator<Item = String>) -> Table {
    let mut t = t.clone();
    for f in on {
        // Lets a term look inside a text, a looked-up one too, as the catalogue offers it. The list's free search
        // keeps the pack's fields: see `browse`.
        if filter::by_type(&t, &f).1 == Drawn::Text && !t.list.search.contains(&f) {
            t.list.search.push(f.clone());
        }
        if !t.list.filter.contains(&f) {
            t.list.filter.push(f);
        }
    }
    t
}

impl Kernel {
    /// `t` as the caller's agency filters it: the pack's contract, and the fields of its published filters.
    pub(crate) async fn as_filtered<'a>(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &'a Table,
    ) -> Result<Cow<'a, Table>, KernelError> {
        let addable = self.config.as_ref().map(|c| &c.addable);
        let Some(addable) = addable.filter(|a| a.0.contains_key(t.name)) else {
            return Ok(Cow::Borrowed(t));
        };
        let live = self.overlay_row(s, ctx, false).await?.1.live;
        let on = addable.on(t.name, &live);
        if on.is_empty() {
            return Ok(Cow::Borrowed(t));
        }
        Ok(Cow::Owned(opened(t, on)))
    }

    /// [`Kernel::as_filtered`] when one of `asked` is a field only an agency's filter could allow, for a list the pack's
    /// contract refuses; the list's own checks then refuse as they always did. `values`: the field whose values are
    /// asked, which who may publish the agency's filters reads before one is published, to choose from. Read in the
    /// session of the list when it has one: a support read has no other, any other reads the same live document in its
    /// own.
    pub(crate) async fn as_filtered_for<'a>(
        &self,
        on: Option<&Session>,
        ctx: &RequestCtx,
        t: &'a Table,
        asked: &[&str],
        values: Option<&str>,
    ) -> Result<Cow<'a, Table>, KernelError> {
        let addable = self.config.as_ref().map(|c| &c.addable.0);
        let fields = addable.and_then(|a| a.get(t.name)).map(|(_, f)| f);
        let Some(fields) = fields.filter(|f| asked.iter().any(|x| f.contains(*x))) else {
            return Ok(Cow::Borrowed(t));
        };
        let values = values.filter(|v| fields.contains(*v));
        if let Some(s) = on {
            return self.as_filtered_or_drafted(s, ctx, t, values).await;
        }
        let s = self.open(ctx, false).await?;
        let r = self.as_filtered_or_drafted(&s, ctx, t, values).await;
        self.finish(s, r).await
    }

    async fn as_filtered_or_drafted<'a>(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &'a Table,
        values: Option<&str>,
    ) -> Result<Cow<'a, Table>, KernelError> {
        let t = self.as_filtered(s, ctx, t).await?;
        let new = values.filter(|v| !t.list.filter.iter().any(|f| f == v));
        match new {
            Some(v) if self.may_publish_overlays(s, ctx).await? => {
                Ok(Cow::Owned(opened(&t, [v.to_string()])))
            }
            _ => Ok(t),
        }
    }

    /// Types the terms of `p` on a field of a linked record. One of a module that is off is refused as unknown.
    pub(crate) async fn settle_linked(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        p: Plan,
    ) -> Result<Plan, KernelError> {
        let mut terms = vec![];
        p.waiting(&mut terms);
        let mut far = BTreeMap::new();
        for x in terms {
            let Some((by, _)) = x.field.split_once('.') else {
                continue;
            };
            if let Some(to) = t.refs.get(by) {
                let to = self.internal(to)?;
                if to.exposed && self.module_on(&s.tx, ctx.tenant, to).await? {
                    far.insert(by.to_string(), to);
                }
            }
        }
        filter::link(t, p, &far, &self.limits.filter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two lists may each have a field of one name: a filter on a page of the one never opens the other.
    #[test]
    fn a_filter_enables_its_field_in_the_list_of_its_own_page() {
        let of = |page: &str| {
            let one = |x: &str| BTreeSet::from([x.to_string()]);
            (one(page), one("notes"))
        };
        let a = Addable(BTreeMap::from([
            ("learners".to_string(), of("page.learners")),
            ("occurrences".to_string(), of("page.sessions")),
        ]));
        let live = serde_json::json!({ "format": "screen-overlays/1", "filters": [{ "page": "page.learners", "node": "filters",
            "items": [{ "id": "f_a", "field": "notes", "look": "text", "op": "contains" }] }] });
        let live: OverlayDoc = serde_json::from_value(live).unwrap();
        assert_eq!(a.on("learners", &live).len(), 1);
        assert_eq!(a.on("occurrences", &live).len(), 0, "ANOTHER LIST OPENED");
    }

    /// Whatever the catalogue offers, a list takes once it is published: one source, no field published in vain.
    #[test]
    fn every_offered_operator_is_one_the_list_takes_or_a_filter_adds() {
        let m = manifest::tutoring();
        let cat = Catalog::from_manifest(m);
        let addable = Addable::of(m, &cat);
        let mut texts = 0;
        for p in m.ui.pages.values() {
            let Some(b) = m.blueprint(&p.entity) else {
                continue;
            };
            let Some(t) = cat
                .table(&b.table)
                .filter(|t| addable.0.contains_key(t.name))
            else {
                continue;
            };
            for e in declared(&cat, m, b, |_| true) {
                if e.refused.is_some() || e.group == crate::filter_catalogue::Group::Linked {
                    continue;
                }
                let t = match addable.takes(t.name, &e.field) {
                    true => opened(t, [e.field.clone()]),
                    false => t.clone(),
                };
                let taken = filter::operators(&t, &e.field);
                for o in &e.operators {
                    assert!(
                        taken.contains(o),
                        "OFFERED IN VAIN: {}.{} {o}",
                        t.name,
                        e.field
                    );
                }
                texts += usize::from(
                    t.lookups.iter().any(|l| l.name == e.field) && taken.contains(&"contains"),
                );
            }
        }
        assert!(texts > 0, "no looked-up text was tried");
    }
}
