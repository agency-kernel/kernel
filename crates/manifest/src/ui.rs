//! Screens and UI overlays by target (ADR 012, H5, H10): a route picks one page by `applies_when`, and overlays
//! patch a page's nodes by `applies_when`. One page per module, never a copy per role, mode or platform.
//!
//! The production UI compiler (`docs/ui-config.md`) adds blocks, actions, pruning and capability fallback on top;
//! this part is the targeting: which page, which nodes, which fields, in which order. Overlays can hide, choose a
//! block variant, narrow and reorder fields and reorder children. They can never add a node or a field (the UI never
//! widens what a page shows: a field set is a subset of the page's own).
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::targets::{AppliesWhen, Entry, Targets, resolve};

/// One node of a page tree (`ui/pages/<page>.yaml`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    /// Unique in the page; overlays address nodes by id.
    pub id: String,
    pub block: String,
    /// Block variant (presentation only).
    #[serde(default)]
    pub variant: Option<String>,
    /// Fields of the page's entity the block shows, in order.
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default)]
    pub children: Vec<Node>,
}

impl Node {
    pub fn walk<'a>(&'a self, out: &mut Vec<&'a Node>) {
        out.push(self);
        for c in &self.children {
            c.walk(out);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    #[serde(default)]
    pub format: String,
    pub id: String,
    /// The blueprint whose fields the nodes show.
    pub entity: String,
    pub root: Node,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteVariant {
    #[serde(default)]
    pub applies_when: AppliesWhen,
    pub page: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    /// Exactly one variant has no condition (the default); the most specific match wins.
    pub variants: Vec<RouteVariant>,
}

/// What an overlay sets on one node. Each property is its own slot: the most specific overlay setting it wins.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodePatch {
    #[serde(default)]
    pub hidden: Option<bool>,
    #[serde(default)]
    pub variant: Option<String>,
    /// A subset of the node's own fields, in the order shown.
    #[serde(default)]
    pub fields: Option<Vec<String>>,
    /// The node's children ids, in the order shown (all of them).
    #[serde(default)]
    pub order: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Overlay {
    pub page: String,
    pub node: String,
    #[serde(default)]
    pub applies_when: AppliesWhen,
    pub set: NodePatch,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ScreensFile {
    #[allow(dead_code)]
    pub format: String,
    #[serde(default)]
    pub routes: BTreeMap<String, Route>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OverlaysFile {
    #[allow(dead_code)]
    pub format: String,
    #[serde(default)]
    pub overlays: Vec<Overlay>,
}

/// The pack's UI declarations (`ui/screens.yaml`, `ui/pages/*.yaml`, `ui/overlays.yaml`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ui {
    pub routes: BTreeMap<String, Route>,
    pub pages: BTreeMap<String, Page>,
    pub overlays: Vec<Overlay>,
}

/// A page as one target sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResolvedPage {
    pub route: String,
    pub page: String,
    pub entity: String,
    pub root: ResolvedNode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResolvedNode {
    pub id: String,
    pub block: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<ResolvedNode>,
}

/// The overlay entries of one (page, node) property.
pub(crate) fn property_entries<'a, T>(
    overlays: &'a [Overlay],
    page: &str,
    node: &str,
    get: impl Fn(&'a NodePatch) -> Option<&'a T>,
) -> Vec<Entry<'a, T>> {
    overlays
        .iter()
        .filter(|o| o.page == page && o.node == node)
        .filter_map(|o| {
            get(&o.set).map(|value| Entry {
                when: &o.applies_when,
                value,
            })
        })
        .collect()
}

impl crate::Manifest {
    /// The page a route serves, with every overlay that applies. `targets` is what the request is for (programme,
    /// mode, platform, …): every value must be declared and it may carry no audience (`config.unknown_target`).
    /// The audience is `principal_roles`, which the caller takes from the resolved principal, never from the
    /// client. Unknown targets are refused rather than ignored: overlays only narrow, so ignoring one would
    /// serve the widest page.
    pub fn screen(
        &self,
        route: &str,
        targets: &Targets,
        principal_roles: &std::collections::BTreeSet<String>,
    ) -> Result<ResolvedPage, String> {
        self.targets.check_targets(targets).map_err(|(d, v)| {
            format!(
                "{}: {} {v} is not a target a caller may pass",
                crate::targets::UNKNOWN_TARGET,
                d.as_str()
            )
        })?;
        let mut t = targets.clone();
        t.audience = principal_roles.clone();
        self.ui.resolve(route, &t)
    }
}

impl Ui {
    /// The page a route serves for `t` (already checked, audience included); see [`crate::Manifest::screen`].
    pub(crate) fn resolve(&self, route: &str, t: &Targets) -> Result<ResolvedPage, String> {
        let r = self
            .routes
            .get(route)
            .ok_or_else(|| format!("route {route} is not declared"))?;
        let entries: Vec<Entry<'_, String>> = r
            .variants
            .iter()
            .map(|v| Entry {
                when: &v.applies_when,
                value: &v.page,
            })
            .collect();
        let page_id = resolve(&entries, t)?.ok_or_else(|| format!("route {route}: no default"))?;
        let page = self
            .pages
            .get(page_id)
            .ok_or_else(|| format!("route {route}: page {page_id} is not declared"))?;
        let root = self
            .node(page, &page.root, t)?
            .ok_or_else(|| format!("{page_id}: the root is hidden"))?;
        Ok(ResolvedPage {
            route: route.to_string(),
            page: page.id.clone(),
            entity: page.entity.clone(),
            root,
        })
    }

    fn node(&self, page: &Page, n: &Node, t: &Targets) -> Result<Option<ResolvedNode>, String> {
        let at = |what: &str| format!("{} {} {what}", page.id, n.id);
        let ov = &self.overlays;
        let hidden = resolve(
            &property_entries(ov, &page.id, &n.id, |p| p.hidden.as_ref()),
            t,
        )
        .map_err(|e| at(&e))?;
        if hidden == Some(&true) {
            return Ok(None);
        }
        let variant = resolve(
            &property_entries(ov, &page.id, &n.id, |p| p.variant.as_ref()),
            t,
        )
        .map_err(|e| at(&e))?
        .or(n.variant.as_ref())
        .cloned();
        let fields = resolve(
            &property_entries(ov, &page.id, &n.id, |p| p.fields.as_ref()),
            t,
        )
        .map_err(|e| at(&e))?
        .unwrap_or(&n.fields)
        .clone();
        let order = resolve(
            &property_entries(ov, &page.id, &n.id, |p| p.order.as_ref()),
            t,
        )
        .map_err(|e| at(&e))?;
        let mut kids: Vec<&Node> = n.children.iter().collect();
        if let Some(order) = order {
            kids.sort_by_key(|c| order.iter().position(|o| *o == c.id));
        }
        let mut children = vec![];
        for c in kids {
            if let Some(rc) = self.node(page, c, t)? {
                children.push(rc);
            }
        }
        Ok(Some(ResolvedNode {
            id: n.id.clone(),
            block: n.block.clone(),
            variant,
            fields,
            children,
        }))
    }
}
