//! The filters an agency chooses for a page (ADR 039): the `filters` member of its screen document and every check of a
//! publish. It stores field ids and codes, never a label of the pack nor SQL. A filter, even locked, is presentation:
//! it never decides what a reader may see.
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::targets::Dimension;
use kernel_api::{PortError, PortResult, Reason, RequestCtx};
use manifest::Manifest;
use serde::{Deserialize, Serialize};
use serde_json::{Value as J, json};
use uuid::Uuid;

use super::doc::{OverlayDoc, OverlayLimits, format_refusal};
use crate::access::Residual;
use crate::filter::{self, Filter};
use crate::filter_catalogue::{BLOCK, Cost, Group, Offer, Reads};
use crate::{Kernel, KernelError, Session, query};

/// The filters of one filter block, in the order shown. They replace the pack's for this agency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilterOverlay {
    pub page: String,
    pub node: String,
    pub items: Vec<FilterItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilterItem {
    /// Made when the filter is added, never reused: letters, digits and `_`.
    pub id: String,
    /// An entry of the catalogue: `field`, `<reference>.<field>` or `x.<code>`.
    pub field: String,
    pub look: String,
    pub op: String,
    #[serde(default, skip_serializing_if = "Choices::is_all")]
    pub values: Choices,
    #[serde(default, skip_serializing_if = "Place::is_shown")]
    pub place: Place,
    /// Its name by language; none: the field's own.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
    /// The platforms it shows on; none: all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<String>,
    /// The roles it is offered to; none: every reader of the page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<String>,
    /// What it starts with: the values of a list of choices, one value, or the bounds of a range or a period.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<J>,
    /// The control cannot be cleared. Not a wall: the same list asked without it answers every row.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// The filter of the same block whose value narrows this one's choices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

/// The choices a filter shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choices {
    #[default]
    All,
    InUse,
    /// These, in this order.
    Pick(Vec<String>),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    #[default]
    Shown,
    More,
}

impl Choices {
    fn is_all(&self) -> bool {
        *self == Choices::All
    }
}

impl Place {
    fn is_shown(&self) -> bool {
        *self == Place::Shown
    }
}

/// The operators a look can send.
fn sends(look: &str) -> &'static [&'static str] {
    match look {
        "chips" | "list" | "search" => &["eq", "in", "not_in", "contains_any"],
        "text" => &["contains", "eq"],
        "range" | "dates" => &["range"],
        "date_shortcuts" => &["relative"],
        "yes_no" => &["eq"],
        _ => &[],
    }
}

fn chooses(look: &str) -> bool {
    sends(look).contains(&"contains_any")
}

impl FilterItem {
    /// Is it a choice among values?
    pub(super) fn chooses(&self) -> bool {
        chooses(&self.look)
    }

    /// Does its field take `v` as one of its values?
    pub(super) fn takes(&self, v: &str, o: &Offer<'_>, lim: &filter::FilterLimits) -> bool {
        match self.holding(&[v.to_string()]) {
            Some(Filter::Term(t)) => o.reads.check(&t, lim).is_ok(),
            _ => false,
        }
    }

    /// The term the filter sends for `value`, in the shape its default is written in.
    fn term(&self, value: &J) -> Option<Filter> {
        let mut o = match (self.op.as_str(), value) {
            ("in" | "not_in" | "contains_any", v) => json!({ "values": v }),
            ("eq" | "contains", v) => json!({ "value": v }),
            // Its own field or operator would be stored unchecked, beside the filter's.
            (_, J::Object(o)) if !o.contains_key("field") && !o.contains_key("op") => {
                J::Object(o.clone())
            }
            _ => return None,
        };
        o["field"] = self.field.as_str().into();
        o["op"] = self.op.as_str().into();
        filter::parse(&o).ok()
    }

    /// The same filter holding `picked`, to check each as a value.
    fn holding(&self, picked: &[String]) -> Option<Filter> {
        let op = match self.op.as_str() {
            "contains_any" => "contains_any",
            _ => "in",
        };
        let any = FilterItem {
            op: op.into(),
            ..self.clone()
        };
        any.term(&json!(picked))
    }

    /// The ids and codes it names: those it shows and those it starts with.
    fn named(&self) -> BTreeSet<&str> {
        let picked = match &self.values {
            Choices::Pick(v) => v.as_slice(),
            _ => &[],
        };
        let start = match &self.default {
            Some(J::Array(v)) => v.iter().filter_map(J::as_str).collect(),
            Some(J::String(v)) => vec![v.as_str()],
            _ => vec![],
        };
        picked.iter().map(String::as_str).chain(start).collect()
    }
}

/// The records `x` names, as ids.
fn ids(x: &FilterItem) -> Vec<Uuid> {
    let all = x.named().into_iter();
    all.filter_map(|i| Uuid::parse_str(i).ok()).collect()
}

fn valid_id(id: &str) -> bool {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
    !id.is_empty() && id.len() <= 40 && id.chars().all(plain)
}

fn at(code: &str, path: &str, x: &FilterItem) -> Reason {
    Reason::new(code)
        .with("path", path)
        .with("field", x.field.as_str())
}

/// Does following the parents of `x` come back to it?
fn loops(items: &[FilterItem], x: &FilterItem) -> bool {
    let mut next = x.parent.as_deref();
    for _ in 0..items.len() {
        match next.and_then(|p| items.iter().find(|y| y.id == p)) {
            Some(y) if y.id == x.id => return true,
            Some(y) => next = y.parent.as_deref(),
            None => return false,
        }
    }
    false
}

/// The entity of the page of `f`, when both name a filter block the pack has.
pub(super) fn entity<'a>(m: &'a Manifest, f: &FilterOverlay) -> Result<&'a str, &'static str> {
    let page = m.ui.pages.get(&f.page).ok_or("page")?;
    let mut all = vec![];
    page.root.walk(&mut all);
    let found = all.iter().any(|n| n.id == f.node && n.block == BLOCK);
    found.then_some(page.entity.as_str()).ok_or("node")
}

/// Everything a publish refuses in the filters of `doc` that needs no record: `offers` holds the catalogue of each
/// entity they name.
pub(super) fn check(
    doc: &OverlayDoc,
    m: &Manifest,
    offers: &BTreeMap<String, Vec<Offer<'_>>>,
    lim: OverlayLimits,
    values: &filter::FilterLimits,
) -> Vec<Reason> {
    let mut out = vec![];
    let unknown = |path: String| Reason::new("ui.overlay.unknown_id").with("path", path);
    let mut blocks = BTreeSet::new();
    for (i, f) in doc.filters.iter().enumerate() {
        let path = format!("filters.{i}");
        if !blocks.insert((&f.page, &f.node)) {
            out.push(format_refusal(path.as_str()));
        }
        let entity = match entity(m, f) {
            Ok(e) => e,
            Err(what) => {
                out.push(unknown(format!("{path}.{what}")));
                continue;
            }
        };
        if f.items.len() > lim.filters {
            out.push(
                Reason::new("ui.overlay.too_many_filters")
                    .with("path", path.as_str())
                    .with("max", lim.filters),
            );
        }
        let offered = offers.get(entity).map(Vec::as_slice).unwrap_or_default();
        for (j, x) in f.items.iter().enumerate() {
            let path = format!("{path}.items.{j}");
            if !valid_id(&x.id) || f.items[..j].iter().any(|y| y.id == x.id) {
                out.push(format_refusal(format!("{path}.id")));
            }
            for (name, list, of) in [
                ("devices", &x.devices, Dimension::Platform),
                ("roles", &x.roles, Dimension::Audience),
            ] {
                let known = m.targets.values.get(&of);
                for (k, v) in list.iter().enumerate() {
                    if !known.is_some_and(|all| all.contains(v)) || list[..k].contains(v) {
                        out.push(unknown(format!("{path}.{name}.{k}")));
                    }
                }
            }
            for (lang, text) in &x.labels {
                let n = text.chars().count();
                if !m.languages().contains(&lang.as_str()) {
                    out.push(unknown(format!("{path}.labels.{lang}")));
                } else if text.trim().is_empty()
                    || n > lim.label_chars
                    || text.chars().any(char::is_control)
                {
                    out.push(
                        Reason::new("ui.overlay.label_length")
                            .with("lang", lang.as_str())
                            .with("key", path.as_str())
                            .with("max", lim.label_chars),
                    );
                }
            }
            if let Some(p) = &x.parent {
                let known = f.items.iter().any(|y| y.id == *p);
                if !known || loops(&f.items, x) {
                    out.push(at("ui.overlay.filter_parent", &path, x));
                }
            }
            match offered.iter().find(|o| o.entry.field == x.field) {
                Some(o) if o.entry.refused.is_none() => out.extend(one(x, &path, o, values)),
                o => {
                    let why = o
                        .and_then(|o| o.entry.refused)
                        .map_or(json!("unknown"), |r| json!(r));
                    out.push(at("ui.overlay.filter_field", &path, x).with("why", why));
                }
            }
        }
    }
    out
}

/// What is wrong with `x`, a filter on the entry `o`: its look, its operator, its choices, what it starts with.
pub(super) fn one(
    x: &FilterItem,
    path: &str,
    o: &Offer<'_>,
    lim: &filter::FilterLimits,
) -> Vec<Reason> {
    let e = &o.entry;
    if !e.looks.contains(&x.look.as_str()) {
        return vec![at("ui.overlay.filter_look", path, x).with("look", x.look.as_str())];
    }
    let op = x.op.as_str();
    if !e.operators.contains(&op) || !sends(&x.look).contains(&op) {
        return vec![at("ui.overlay.filter_operator", path, x).with("op", op)];
    }
    let mut out = vec![];
    let typed = |f: Option<Filter>| match f {
        Some(Filter::Term(t)) => match o.reads.check(&t, lim) {
            Ok(()) => None,
            Err(KernelError::Invalid(r)) => Some(r.with("path", path)),
            Err(_) => Some(at("filter.bad_value", path, x)),
        },
        _ => Some(at("filter.bad_value", path, x)),
    };
    // Values in use are read of the list's own columns alone; a text has no other list of choices.
    let read = matches!(e.group, Group::Own);
    let words = e.looks.contains(&"text");
    match &x.values {
        Choices::Pick(v) if chooses(&x.look) => {
            out.extend(typed(x.holding(v)));
            let blank = v.iter().any(|x| x.trim().is_empty());
            if blank || v.iter().collect::<BTreeSet<_>>().len() < v.len() {
                out.push(format_refusal(format!("{path}.values")));
            }
        }
        Choices::All if !chooses(&x.look) || read || !words => {}
        Choices::InUse if chooses(&x.look) && read => {}
        _ => out.push(format_refusal(format!("{path}.values"))),
    }
    match &x.default {
        Some(d) => {
            out.extend(typed(x.term(d)));
            let start = FilterItem {
                values: Choices::All,
                ..x.clone()
            };
            if let Choices::Pick(v) = &x.values
                && start.named().iter().any(|s| !v.iter().any(|p| p == s))
            {
                out.push(format_refusal(format!("{path}.default")));
            }
        }
        // A locked filter with nothing in it could never be set.
        None if x.locked => out.push(format_refusal(format!("{path}.locked"))),
        None => {}
    }
    out
}

/// How long the filters of a draft take on the agency's own data, measured before its publish.
#[derive(Debug, Default)]
pub(super) struct Timed {
    /// Published with a warning.
    pub slow: Vec<String>,
    refused: Vec<Reason>,
}

impl Kernel {
    /// Times every field of `draft`'s filters that the list does not take yet, once, and tells it of each filter on it.
    /// Outside the publish's transaction: a read the database stops ends the transaction it runs in.
    pub(super) async fn time_filters(
        &self,
        ctx: &RequestCtx,
        m: &Manifest,
        draft: &OverlayDoc,
    ) -> PortResult<Timed> {
        let mut out = Timed::default();
        let mut done = BTreeMap::new();
        for (i, f) in draft.filters.iter().enumerate() {
            let Some(b) = entity(m, f).ok().and_then(|e| m.blueprint(e)) else {
                continue;
            };
            // Too many are refused as they are: no more than allowed are timed.
            for (j, x) in f.items.iter().take(self.limits.overlay.filters).enumerate() {
                let cost = match done.entry((&b.entity, &x.field)) {
                    Entry::Occupied(e) => *e.get(),
                    Entry::Vacant(e) => {
                        *e.insert(match self.filter_cost(ctx, m, b, &x.field).await {
                            Ok(cost) => cost,
                            // One the catalogue does not offer is refused by the checks, with where it is.
                            Err(PortError::Invalid(_)) => None,
                            Err(e) => return Err(e),
                        })
                    }
                };
                let path = format!("filters.{i}.items.{j}");
                match cost {
                    Some(Cost::Slow) => out.slow.push(path),
                    Some(Cost::Refused) => {
                        out.refused.push(at("ui.overlay.filter_slow", &path, x));
                    }
                    Some(Cost::Fine) | None => {}
                }
            }
        }
        Ok(out)
    }

    /// The catalogue of each entity `doc` has filters on.
    pub(super) async fn offers_of(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        m: &Manifest,
        doc: &OverlayDoc,
    ) -> Result<BTreeMap<String, Vec<Offer<'_>>>, KernelError> {
        let mut offers = BTreeMap::new();
        for e in doc.filters.iter().filter_map(|f| entity(m, f).ok()) {
            if let (false, Some(b)) = (offers.contains_key(e), m.blueprint(e)) {
                offers.insert(
                    e.to_string(),
                    self.filters_offered(s, ctx, m, b, None).await?,
                );
            }
        }
        Ok(offers)
    }

    /// Every refusal of a publish of `doc`'s filters.
    pub(super) async fn check_filters(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        m: &Manifest,
        doc: &OverlayDoc,
        timed: &Timed,
    ) -> Result<Vec<Reason>, KernelError> {
        let offers = self.offers_of(s, ctx, m, doc).await?;
        let mut out = check(doc, m, &offers, self.limits.overlay, &self.limits.filter);
        for (i, f) in doc.filters.iter().enumerate() {
            let offered = entity(m, f).ok().and_then(|e| offers.get(e));
            for (j, x) in f.items.iter().enumerate() {
                let o = offered.and_then(|all| all.iter().find(|o| o.entry.field == x.field));
                if let Some(o) = o
                    && !self.names_records(s, ctx, x, o).await?
                {
                    let path = format!("filters.{i}.items.{j}");
                    out.push(at("ui.overlay.filter_value", &path, x));
                }
            }
        }
        out.extend(timed.refused.iter().cloned());
        Ok(out)
    }

    /// Is each id `x` names a record the publisher sees and the field may hold (`ref_where`), or a value in use of the
    /// agency's own list? An id of the wrong shape is the type check's to refuse.
    pub(super) async fn names_records(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        x: &FilterItem,
        o: &Offer<'_>,
    ) -> Result<bool, KernelError> {
        let seen = self.records_of(s, ctx, x, o).await?;
        Ok(seen.is_none_or(|k| ids(x).iter().all(|i| k.contains(i))))
    }

    /// The records among those `x` names that the caller sees; none when its values are not records.
    pub(super) async fn records_of(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        x: &FilterItem,
        o: &Offer<'_>,
    ) -> Result<Option<BTreeSet<Uuid>>, KernelError> {
        let ids = ids(x);
        match &o.reads {
            Reads::Own { list: Some(l), .. } => {
                if self.chosen_from(s, ctx, *l, &ids).await? {
                    return Ok(Some(ids.into_iter().collect()));
                }
                let mut seen = BTreeSet::new();
                for i in ids {
                    if self.chosen_from(s, ctx, *l, &[i]).await? {
                        seen.insert(i);
                    }
                }
                Ok(Some(seen))
            }
            Reads::Own { .. } => Ok(None),
            Reads::Column { table, name } => {
                let Some(to) = filter::target(table, name) else {
                    return Ok(None);
                };
                let fixed = table.ref_where.get(name.as_str());
                let fixed = fixed.or(table.ref_lists.get(name.as_str()).map(|l| &l.r#where));
                let fixed = fixed.into_iter().flatten().map(|(c, v)| (*c, v.clone()));
                let fixed: Vec<(&str, String)> = fixed.collect();
                let to = self.internal(to)?;
                let view = match to.exposed {
                    true => self.residual(s, ctx, to, "view")?,
                    false => Residual::Always,
                };
                if ids.is_empty() || view == Residual::Never {
                    return Ok(Some(BTreeSet::new()));
                }
                let q = query::ids_matching_where(to, ctx.tenant, &ids, &view, &fixed)?;
                let rows = s.tx.query(&q).await?;
                Ok(Some(rows.iter().map(|r| r.get(0)).collect()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filter_on_a_field_the_agency_added_is_checked_by_its_type() {
        let lim = crate::Limits::declared().filter;
        let own = |ty: &str| Reads::Own {
            ty: ty.into(),
            list: None,
        };
        let try_it = |ty: &str, op: &str, value: J| {
            let x = json!({ "id": "f", "field": "x.a", "look": "list", "op": op });
            let x: FilterItem = serde_json::from_value(x).unwrap();
            let Some(Filter::Term(t)) = x.term(&value) else {
                return false;
            };
            own(ty).check(&t, &lim).is_ok()
        };
        let id = Uuid::new_v4().to_string();
        for (ty, op, good, bad) in [
            ("int", "range", json!({ "from": 3 }), json!({ "from": "x" })),
            ("choice", "in", json!([id]), json!(["red"])),
            ("choices", "contains_any", json!([id]), json!(["red"])),
            ("bool", "eq", json!(true), json!("perhaps")),
            ("text", "contains", json!("a"), json!(3)),
            (
                "date",
                "relative",
                json!({ "span": "today" }),
                json!({ "span": "soon" }),
            ),
        ] {
            assert!(try_it(ty, op, good), "{ty} {op}");
            assert!(!try_it(ty, op, bad.clone()), "{ty} {op} takes {bad}");
        }
    }

    #[test]
    fn a_loop_of_parents_is_found_from_each_filter_in_it() {
        let item = |id: &str, parent: Option<&str>| {
            let x = json!({ "id": id, "field": "a", "look": "list", "op": "in", "parent": parent });
            serde_json::from_value::<FilterItem>(x).unwrap()
        };
        let all = [
            item("a", Some("b")),
            item("b", Some("c")),
            item("c", Some("a")),
            item("d", Some("a")),
            item("e", None),
        ];
        let found = all.iter().filter(|x| loops(&all, x)).map(|x| x.id.as_str());
        assert_eq!(found.collect::<Vec<_>>(), ["a", "b", "c"]);
    }
}
