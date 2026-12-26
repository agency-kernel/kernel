//! Level 2 of a tenant's screen overlay (ADR 030): hide a node or some of its fields, and order its fields and
//! children, by id. [`narrow`] is the one place it is applied, and it can only drop and permute: it never inserts a
//! node or a field, so whatever an overlay names that its input lacks (a field Cedar hides from the principal, an
//! id a pack upgrade removed) stays out.
use std::collections::BTreeSet;

use kernel_api::targets::{Dimension, Targets};
use manifest::Blueprint;
use manifest::targets::AppliesWhen;
use manifest::ui::ResolvedNode;
use serde::{Deserialize, Serialize};

/// The targets a reader's app passes for a screen. With the audience (the kernel's: the reader's own roles) they are
/// what an entry may name; an org unit or a period names a record of the tenant, not a kind of reader.
pub const CALLER_TARGETS: [Dimension; 4] = [
    Dimension::Programme,
    Dimension::Mode,
    Dimension::Platform,
    Dimension::Kind,
];

/// What a tenant sets on one node of one page, for everyone or for a target. A property an entry leaves out is not
/// set by it: per property, the matching entry naming the most conditions answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeOverlay {
    pub page: String,
    pub node: String,
    /// Who the entry is for (empty: everyone).
    #[serde(default, skip_serializing_if = "AppliesWhen::is_empty")]
    pub applies_when: AppliesWhen,
    /// The node and everything under it are not shown (never the page root).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    /// Fields of the node not shown (a table's default columns are its fields but these).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_fields: Option<Vec<String>>,
    /// These fields first, in this order; the others follow in the pack's order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field_order: Option<Vec<String>>,
    /// These children first, in this order; the others follow in the pack's order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_order: Option<Vec<String>>,
}

/// The menu: routes first in `order`, and routes not shown (presentation: a hidden route stays reachable).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MenuOverlay {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
}

impl MenuOverlay {
    pub fn is_empty(&self) -> bool {
        self.order.is_empty() && self.hidden.is_empty()
    }
}

/// The block whose fields are inputs: a required field is never hidden from it (ADR 030 decision 5).
pub const FORM_BLOCK: &str = "form";

/// The fields a create of `b` requires: not nullable, no default, not the id, not the lifecycle field (the rule of
/// `/v1/meta`'s `required`).
pub fn required_fields(b: &Blueprint) -> BTreeSet<String> {
    b.fields
        .iter()
        .filter(|f| {
            !f.nullable
                && f.default.is_none()
                && f.name != "id"
                && b.lifecycle.as_ref().is_none_or(|l| l.field != f.name)
        })
        .map(|f| f.name.clone())
        .collect()
}

/// The fields a form of `b` keeps whatever an overlay says (ADR 030 decision 5): those a create requires, and those a
/// command requires, under `requires` or any `requires_when` entry (a command refuses a record without them, so a
/// form that drops one could leave its records unable to move on). An entry narrowed by a setting (`fields_key`) counts
/// whole: the agency may ask for any of them tomorrow, under an overlay it published today.
pub fn kept_fields(b: &Blueprint) -> BTreeSet<String> {
    let mut out = required_fields(b);
    for c in b.commands.values() {
        out.extend(c.requires.iter().cloned());
        out.extend(
            c.requires_when
                .iter()
                .flat_map(|w| w.fields.iter().cloned()),
        );
    }
    out
}

/// `items` with those `order` lists first, in its order; the others after, in their own order.
pub fn partial_order(items: &mut [String], order: &[String]) {
    items.sort_by_key(|x| order.iter().position(|o| o == x).unwrap_or(usize::MAX));
}

/// What the entries of one node come to for one reader.
#[derive(Default)]
struct Set {
    hidden: bool,
    hide_fields: Vec<String>,
    field_order: Vec<String>,
    child_order: Vec<String>,
}

/// The value of the matching entry naming the most conditions, among those that set it. Publish refuses two that
/// name as many and differ; should a stored document hold them, `both` decides (what hides more).
fn most_specific<T: Clone>(
    matching: &[&NodeOverlay],
    get: impl Fn(&NodeOverlay) -> &Option<T>,
    both: impl Fn(T, &T) -> T,
) -> Option<T> {
    let set = || matching.iter().filter(|e| get(e).is_some());
    let top = set().map(|e| e.applies_when.specificity()).max()?;
    set()
        .filter(|e| e.applies_when.specificity() == top)
        .filter_map(|e| get(e).as_ref())
        .fold(None, |a, v| {
            Some(a.map_or_else(|| v.clone(), |a| both(a, v)))
        })
}

/// The entries of `node` that hold for `t`, as one.
fn set_for(nodes: &[NodeOverlay], page: &str, node: &str, t: &Targets) -> Set {
    let matching: Vec<&NodeOverlay> = nodes
        .iter()
        .filter(|e| e.page == page && e.node == node && e.applies_when.matches(t))
        .collect();
    let first = |a: Vec<String>, _: &Vec<String>| a;
    Set {
        hidden: most_specific(&matching, |e| &e.hidden, |a, b| a || *b).unwrap_or_default(),
        hide_fields: most_specific(
            &matching,
            |e| &e.hide_fields,
            |a, b| a.into_iter().chain(b.iter().cloned()).collect(),
        )
        .unwrap_or_default(),
        field_order: most_specific(&matching, |e| &e.field_order, first).unwrap_or_default(),
        child_order: most_specific(&matching, |e| &e.child_order, first).unwrap_or_default(),
    }
}

/// The entries that hold for `t`, one per node and written as for everyone: what an app applies over its own page
/// (ADR 030 decision 11). It is not told who a change is for, nor of a change for others.
pub fn entries_for(nodes: &[NodeOverlay], t: &Targets) -> Vec<NodeOverlay> {
    let mut out: Vec<NodeOverlay> = vec![];
    for e in nodes.iter().filter(|e| e.applies_when.matches(t)) {
        if out.iter().any(|o| o.page == e.page && o.node == e.node) {
            continue;
        }
        let set = set_for(nodes, &e.page, &e.node, t);
        let some = |v: Vec<String>| (!v.is_empty()).then_some(v);
        out.push(NodeOverlay {
            page: e.page.clone(),
            node: e.node.clone(),
            applies_when: AppliesWhen::default(),
            hidden: set.hidden.then_some(true),
            hide_fields: some(set.hide_fields),
            field_order: some(set.field_order),
            child_order: some(set.child_order),
        });
    }
    out
}

/// Applies the entries of `page` that hold for `t` in `nodes` to the resolved tree under `n` (the page root: never
/// hidden). Only drops and permutes what `n` holds; a required field stays in a form whatever the overlay says.
pub fn narrow(
    n: &mut ResolvedNode,
    page: &str,
    nodes: &[NodeOverlay],
    required: &BTreeSet<String>,
    t: &Targets,
) {
    let e = set_for(nodes, page, &n.id, t);
    let form = n.block == FORM_BLOCK;
    n.fields
        .retain(|f| !e.hide_fields.contains(f) || (form && required.contains(f)));
    partial_order(&mut n.fields, &e.field_order);
    let order = &e.child_order;
    n.children
        .sort_by_key(|c| order.iter().position(|o| *o == c.id).unwrap_or(usize::MAX));
    n.children
        .retain(|c| !set_for(nodes, page, &c.id, t).hidden);
    for c in &mut n.children {
        narrow(c, page, nodes, required, t);
    }
}

/// The routes in menu order (`ids` in the pack's order, then `menu.order` first), each with whether it is hidden.
pub fn menu<'a>(ids: impl Iterator<Item = &'a String>, m: &MenuOverlay) -> Vec<(String, bool)> {
    let mut v: Vec<String> = ids.cloned().collect();
    partial_order(&mut v, &m.order);
    v.into_iter()
        .map(|r| {
            let hidden = m.hidden.contains(&r);
            (r, hidden)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, block: &str, fields: &[&str], children: Vec<ResolvedNode>) -> ResolvedNode {
        ResolvedNode {
            id: id.into(),
            block: block.into(),
            variant: None,
            fields: fields.iter().map(|f| f.to_string()).collect(),
            children,
        }
    }

    /// A form keeps what a command requires, under `requires` (vsc_report's hand-in needs hours and activities, both
    /// nullable) and under a `requires_when` entry (report_section's ratings), besides what a create requires.
    #[test]
    fn a_command_s_required_fields_are_kept() {
        let m = manifest::tutoring();
        let kept = |e: &str| kept_fields(m.blueprint(e).unwrap());
        let vsc = kept("vsc_report");
        assert!(
            vsc.contains("hours") && vsc.contains("activities"),
            "a command's requires is kept: {vsc:?}"
        );
        assert!(!vsc.contains("difficulties"), "{vsc:?}");
        let report = kept("report_section");
        assert!(
            report.contains("rating_overall") && report.contains("summary"),
            "{report:?}"
        );
        assert!(!report.contains("cross_curricular"), "{report:?}");
    }

    fn entry(node: &str, hide: &[&str], order: &[&str]) -> NodeOverlay {
        NodeOverlay {
            page: "p".into(),
            node: node.into(),
            applies_when: AppliesWhen::default(),
            hidden: None,
            hide_fields: Some(hide.iter().map(|f| f.to_string()).collect()),
            field_order: Some(order.iter().map(|f| f.to_string()).collect()),
            child_order: None,
        }
    }

    #[test]
    fn a_required_field_stays_in_its_form_and_nothing_is_ever_added() {
        let mut root = node(
            "root",
            "stack",
            &[],
            vec![
                node("f", FORM_BLOCK, &["a", "b", "c"], vec![]),
                node("t", "table", &["a", "b"], vec![]),
            ],
        );
        let required = BTreeSet::from(["a".to_string()]);
        let nodes = [
            entry("f", &["a", "b"], &["z", "c"]),
            entry("t", &["a"], &["secret", "b"]),
        ];
        narrow(&mut root, "p", &nodes, &required, &Targets::default());
        assert_eq!(
            root.children[0].fields,
            ["c", "a"],
            "a required field stays in its form"
        );
        assert_eq!(
            root.children[1].fields,
            ["b"],
            "a table loses a hidden field even if required"
        );
        // Another page's entries do nothing.
        let mut other = node("t", "table", &["a"], vec![]);
        narrow(&mut other, "q", &nodes, &required, &Targets::default());
        assert_eq!(other.fields, ["a"]);
    }

    #[test]
    fn the_most_specific_entry_that_sets_a_property_answers() {
        let on = |conds: &[(Dimension, &str)], hidden: Option<bool>, hide: Option<&[&str]>| {
            NodeOverlay {
                applies_when: AppliesWhen::new(conds.iter().map(|(d, v)| (*d, v.to_string()))),
                hidden,
                hide_fields: hide.map(|h| h.iter().map(|f| f.to_string()).collect()),
                field_order: None,
                ..entry("t", &[], &[])
            }
        };
        let (phone, tutor) = (
            (Dimension::Platform, "mobile"),
            (Dimension::Audience, "tutor"),
        );
        let shown = |nodes: &[NodeOverlay], conds: &[(Dimension, &str)]| {
            let mut t = Targets::default();
            conds.iter().for_each(|(d, v)| t.set(*d, v));
            let mut root = node(
                "root",
                "stack",
                &[],
                vec![node("t", "table", &["a", "b"], vec![])],
            );
            narrow(&mut root, "p", nodes, &BTreeSet::new(), &t);
            root.children.first().map(|c| c.fields.clone())
        };
        let nodes = [
            on(&[], None, Some(&["a"])),
            on(&[phone], None, Some(&[])),
            on(&[tutor], Some(true), None),
            on(&[phone, tutor], Some(false), None),
        ];
        let some = |f: &[&str]| Some(f.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        assert_eq!(shown(&nodes, &[]), some(&["b"]));
        assert_eq!(
            shown(&nodes, &[phone]),
            some(&["a", "b"]),
            "a target's empty list hides nothing"
        );
        assert_eq!(shown(&nodes, &[tutor]), None);
        assert_eq!(
            shown(&nodes, &[tutor, phone]),
            some(&["a", "b"]),
            "each property has its own most specific entry"
        );
        // A stored document with a tie (publish refuses it) hides what either hides.
        let tie = [
            on(&[phone], Some(false), Some(&["a"])),
            on(&[tutor], Some(true), Some(&["b"])),
        ];
        assert_eq!(
            shown(&tie, &[tutor, phone]),
            None,
            "TARGET TIE: a tie shows what one entry hides"
        );
    }
}
