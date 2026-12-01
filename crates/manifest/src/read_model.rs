//! Read-model declarations of a blueprint (ref-labels, H8): the `display` template, reference labels, computed
//! columns and counts of related records.
use serde::Deserialize;
use std::collections::BTreeMap;

use crate::model::Blueprint;

/// Read-model columns of a blueprint. None of them is writable by a caller.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadModel {
    #[serde(default)]
    pub labels: Vec<LabelDecl>,
    #[serde(default)]
    pub computed: Vec<ComputedDecl>,
    #[serde(default)]
    pub counts: Vec<CountDecl>,
}

/// A stored copy of the `display` of the record a `ref` field points at. The kernel sets it on every write of
/// the reference and rewrites it when the target changes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelDecl {
    pub name: String,
    /// The `ref` field whose target's display this column holds.
    pub of: String,
    pub label: String,
}

/// A closed expression (a CEL subset: the record's own fields, literals, `+ - *`,
/// comparisons, `&& || !`, `?:`, `size()`), stored as a database-generated column.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComputedDecl {
    pub name: String,
    pub expr: String,
    pub label: String,
}

/// The number of records of `entity` whose `by` field holds this record's `on` field (its id by default), counted
/// under the caller's view of `entity` (nobody counts records they cannot see), and, with `where`, only those whose
/// field holds one of the listed values (declared options or lifecycle states). A count into a module's entity reads
/// 0 for a tenant with that module off.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountDecl {
    pub name: String,
    pub entity: String,
    pub by: String,
    /// The field of this record `by` holds (default: the id, and then `by` is a ref to this entity).
    #[serde(default)]
    pub on: Option<String>,
    #[serde(default, rename = "where")]
    pub where_in: BTreeMap<String, Vec<String>>,
    pub label: String,
}

impl Blueprint {
    /// Names of the declared read-model columns (labels, computed, counts), in declaration order.
    pub fn read_columns(&self) -> impl Iterator<Item = &str> {
        let r = &self.read_model;
        r.labels
            .iter()
            .map(|l| l.name.as_str())
            .chain(r.computed.iter().map(|c| c.name.as_str()))
            .chain(r.counts.iter().map(|c| c.name.as_str()))
    }
    /// The `{field}` placeholders of the display template.
    pub fn display_fields(&self) -> Vec<&str> {
        self.display
            .as_deref()
            .map(template_fields)
            .unwrap_or_default()
    }
}

/// Placeholders of a `{field}` template, in order.
pub fn template_fields(t: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut rest = t;
    while let Some(i) = rest.find('{') {
        let after = &rest[i + 1..];
        let Some(j) = after.find('}') else { break };
        out.push(&after[..j]);
        rest = &after[j + 1..];
    }
    out
}

/// Fills a `{field}` template; a missing or null value is empty, and the result is trimmed.
pub fn render_template(t: &str, value: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = t;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let Some(j) = after.find('}') else {
            out.push_str(&rest[i..]);
            rest = "";
            break;
        };
        out.push_str(&value(&after[..j]).unwrap_or_default());
        rest = &after[j + 1..];
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}
