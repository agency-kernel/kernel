//! Level 2 of a tenant's screen overlay (ADR 030): hide a node or some of its fields, and order its fields and
//! children, by id. [`narrow`] is the one place it is applied, and it can only drop and permute: it never inserts a
//! node or a field, so whatever an overlay names that its input lacks (a field Cedar hides from the principal, an
//! id a pack upgrade removed) stays out.
use std::collections::BTreeSet;

use manifest::Blueprint;
use manifest::ui::ResolvedNode;
use serde::{Deserialize, Serialize};

/// What a tenant sets on one node of one page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeOverlay {
    pub page: String,
    pub node: String,
    /// The node and everything under it are not shown (never the page root).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Fields of the node not shown (a table's default columns are its fields but these).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hide_fields: Vec<String>,
    /// These fields first, in this order; the others follow in the pack's order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub field_order: Vec<String>,
    /// These children first, in this order; the others follow in the pack's order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub child_order: Vec<String>,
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
/// form that drops one could leave its records unable to move on).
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

/// Applies the entries of `page` in `nodes` to the resolved tree under `n` (the page root: never hidden). Only
/// drops and permutes what `n` holds; a required field stays in a form whatever the overlay says.
pub fn narrow(
    n: &mut ResolvedNode,
    page: &str,
    nodes: &[NodeOverlay],
    required: &BTreeSet<String>,
) {
    let entry = |id: &str| nodes.iter().find(|e| e.page == page && e.node == id);
    if let Some(e) = entry(&n.id) {
        let form = n.block == FORM_BLOCK;
        n.fields
            .retain(|f| !e.hide_fields.contains(f) || (form && required.contains(f)));
        partial_order(&mut n.fields, &e.field_order);
        let order = &e.child_order;
        n.children
            .sort_by_key(|c| order.iter().position(|o| *o == c.id).unwrap_or(usize::MAX));
    }
    n.children
        .retain(|c| !entry(&c.id).is_some_and(|e| e.hidden));
    for c in &mut n.children {
        narrow(c, page, nodes, required);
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
        assert!(!report.contains("homework"), "{report:?}");
    }

    fn entry(node: &str, hide: &[&str], order: &[&str]) -> NodeOverlay {
        NodeOverlay {
            page: "p".into(),
            node: node.into(),
            hidden: false,
            hide_fields: hide.iter().map(|f| f.to_string()).collect(),
            field_order: order.iter().map(|f| f.to_string()).collect(),
            child_order: vec![],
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
        narrow(&mut root, "p", &nodes, &required);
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
        narrow(&mut other, "q", &nodes, &required);
        assert_eq!(other.fields, ["a"]);
    }
}
