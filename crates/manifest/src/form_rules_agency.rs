//! Form rules an agency writes (ADR 033 decisions 14 to 17 and 22), beside those of the blueprint: their format, what
//! one may name and read, and how both make one form. The agency's part only narrows, by the way it is joined
//! ([`join`]). This module evaluates nothing and reads no stored value.
use std::collections::{BTreeMap, BTreeSet};

use cel_parser::ast::IdedExpr;
use kernel_api::ConfigKey;
use serde::{Deserialize, Serialize};

use crate::cel;
use crate::form_rules::{FieldForm, WhenHidden};
use crate::model::{Json, Manifest};
use crate::targets::AppliesWhen;

mod check;
mod live;
mod prove;
mod tree;
pub use check::{AgencyField, AgencyFields, check, kept_fields, required_fields};
pub use live::{Joined, live, read};
pub use tree::{text, tree};

pub(crate) use check::may_open;

/// `agency_rules:` of a blueprint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgencyRules {
    Open,
}

/// One rule as the console writes it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgencyRule {
    pub id: String,
    pub entity: String,
    /// The rule is on this command's inputs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// None: the rule hides a place of a screen, for display only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    #[serde(default, skip_serializing_if = "AppliesWhen::is_empty")]
    pub applies_when: AppliesWhen,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when_hidden: Option<WhenHidden>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
    /// For the console alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A page, or one node of it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub page: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
}

/// Why a rule is refused (decision 19).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// It is not written as a rule is, or another rule has its id.
    Format,
    Limit,
    /// The blueprint takes no rules of an agency.
    NotOpen,
    /// It names something that is not there.
    Unknown,
    /// It asks, or its condition reads, what a rule may not.
    Reads,
    /// What becomes of a hidden value.
    Fate,
    /// It would hide a field that a create or a command cannot do without.
    Blocks,
    /// Two rules name as much and differ.
    Tie,
    /// A condition that no record makes true, unless by an error.
    Never,
    /// Questions that wait for each other.
    Loop,
    /// A field that is asked for and never shown then.
    Unseen,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub why: Why,
    /// Empty when the value holds no rule to name.
    pub rule: String,
    pub field: Option<String>,
    /// For a log, in English.
    pub detail: String,
}

impl AgencyRule {
    fn refusal(&self, why: Why, field: Option<&str>, detail: impl Into<String>) -> Refusal {
        Refusal {
            why,
            rule: self.id.clone(),
            field: field.map(str::to_string),
            detail: detail.into(),
        }
    }
}

/// A refusal of the set, whatever rule is in it.
fn whole(why: Why, detail: String) -> Vec<Refusal> {
    vec![Refusal {
        why,
        rule: String::new(),
        field: None,
        detail,
    }]
}

fn limit(m: &Manifest, key: ConfigKey) -> Result<usize, Vec<Refusal>> {
    m.limit(key).map_err(|e| whole(Why::Limit, e))
}

/// How long a condition of `set` may be to be read at all, whatever is wrong with its rule; none is of a set too long.
pub fn readable(m: &Manifest, set: &Json) -> Option<usize> {
    let bytes = m.limit(ConfigKey("forms.agency_rules_max_bytes")).ok()?;
    let fits = set.to_string().len() <= bytes;
    let chars = m.limit(ConfigKey("forms.expression_max_length"));
    chars.ok().filter(|_| fits)
}

/// Reads a stored or proposed set. Everything wrong with its format, never what its rules mean ([`check`]).
pub fn parse(m: &Manifest, set: &Json) -> Result<Vec<AgencyRule>, Vec<Refusal>> {
    let bytes = limit(m, ConfigKey("forms.agency_rules_max_bytes"))?;
    if set.to_string().len() > bytes {
        return Err(whole(Why::Limit, format!("longer than {bytes} bytes")));
    }
    let Json::Array(items) = set else {
        return Err(whole(Why::Format, "not a list of rules".into()));
    };
    let mut set = Reader::new(m, usize::MAX)?;
    let (mut out, mut wrong) = (vec![], vec![]);
    for item in items {
        match set.next(item) {
            Ok(r) => out.push(r),
            Err(why) => wrong.extend(why),
        }
    }
    if wrong.is_empty() {
        Ok(out)
    } else {
        Err(wrong)
    }
}

/// Rules read one after another, each beside those that were taken before it.
struct Reader<'a> {
    m: &'a Manifest,
    /// The most rules on one entity.
    max: usize,
    /// How many bytes the next ones may take.
    left: usize,
    ids: BTreeSet<String>,
    counts: BTreeMap<String, usize>,
}

impl<'a> Reader<'a> {
    fn new(m: &'a Manifest, left: usize) -> Result<Self, Vec<Refusal>> {
        Ok(Reader {
            m,
            max: limit(m, ConfigKey("forms.agency_rules_max"))?,
            left,
            ids: BTreeSet::new(),
            counts: BTreeMap::new(),
        })
    }

    /// Everything wrong with one rule, or the rule, which then counts.
    fn next(&mut self, item: &Json) -> Result<AgencyRule, Vec<Refusal>> {
        let id = item.get("id").and_then(Json::as_str).unwrap_or_default();
        let named = |why, detail: String| Refusal {
            why,
            rule: id.to_string(),
            field: None,
            detail,
        };
        let mut wrong = vec![];
        if !id.is_empty() && !self.ids.insert(id.to_string()) {
            wrong.push(named(Why::Format, "two rules with this id".into()));
        }
        // With the comma after it.
        let bytes = item.to_string().len() + 1;
        if bytes > self.left {
            wrong.push(named(Why::Limit, "the set is too long with it".into()));
        }
        // A list of values would read as a rule too, each by its place.
        let read = if item.is_object() {
            serde_json::from_value(item.clone()).map_err(|e| e.to_string())
        } else {
            Err("not a rule".into())
        };
        let r: AgencyRule = match read {
            Ok(r) => r,
            Err(e) => {
                wrong.push(named(Why::Format, e));
                return Err(wrong);
            }
        };
        wrong.extend(shape(self.m, &r));
        let n = self.counts.get(&r.entity).copied().unwrap_or_default() + 1;
        if n > self.max {
            let e = format!("more than {} rules on {}", self.max, r.entity);
            wrong.push(r.refusal(Why::Limit, None, e));
        }
        if !wrong.is_empty() {
            return Err(wrong);
        }
        self.left -= bytes;
        self.counts.insert(r.entity.clone(), n);
        Ok(r)
    }
}

/// A condition by itself: within the platform's limits before anything parses it, since an agency writes it, and whole,
/// so that no text closes the brackets [`join`] puts around it.
pub(crate) fn condition(m: &Manifest, src: &str) -> Result<IdedExpr, (Why, String)> {
    let max = m.limit(ConfigKey("forms.expression_max_length"));
    let max = max.map_err(|e| (Why::Limit, e))?;
    cel::bounded(src, max).map_err(|e| (Why::Limit, e))?;
    cel::parse(src).map_err(|e| (Why::Format, e))
}

/// Everything wrong with what a rule is made of, whatever it names.
fn shape(m: &Manifest, r: &AgencyRule) -> Vec<Refusal> {
    let mut out = vec![];
    let mut wrong = |field: Option<&str>, e: &str| out.push(r.refusal(Why::Format, field, e));
    if !crate::validate::ident(&r.id) {
        wrong(None, "an id is lowercase letters, digits and _");
    }
    if r.visible.is_none() && r.required.is_none() && r.read_only.is_none() {
        wrong(None, "names one of visible, required, read_only");
    }
    if r.when_hidden.is_some() && r.visible.is_none() {
        wrong(None, "when_hidden goes with visible");
    }
    let mut named = BTreeSet::new();
    for f in &r.fields {
        if !named.insert(f) {
            wrong(Some(f), "named twice");
        }
    }
    let more = r.required.is_some() || r.read_only.is_some() || r.when_hidden.is_some();
    if r.fields.is_empty() && r.place.is_none() {
        wrong(None, "names a field or a place");
    } else if r.fields.is_empty() && (more || r.command.is_some()) {
        wrong(None, "a place takes visible alone");
    }
    if r.command.is_some() && r.read_only.is_some() {
        wrong(
            None,
            "an input is never read-only: nothing is stored under it",
        );
    }
    let said = [
        ("visible", &r.visible),
        ("required", &r.required),
        ("read_only", &r.read_only),
    ];
    for (what, src) in said {
        if let Some(Err((why, e))) = src.as_ref().map(|src| condition(m, src)) {
            out.push(r.refusal(why, None, format!("{what}: {e}")));
        }
    }
    out
}

/// Decision 15: the form of one field, made of the pack's and the agency's. `asked`: its record cannot do without it, or
/// a rule for other roles may ask for it, so the agency's lock waits for a value; it does as well when a rule here asks.
///
/// Each part stands in its own brackets: one that fails gives, in the joined text, the answer it gives alone. A part of
/// the agency's that is no condition by itself is refused, since it could close them.
pub fn join(
    pack: Option<&FieldForm>,
    agency: &FieldForm,
    asked: bool,
) -> Result<FieldForm, String> {
    for part in agency.exprs() {
        cel::parse(part)?;
    }
    let or = |a: &Option<String>, b: &Option<String>| match (a, b) {
        (Some(a), Some(b)) => Some(format!("{} || {}", bracketed(a), bracketed(b))),
        (a, b) => a.clone().or_else(|| b.clone()),
    };
    let none = FieldForm::default();
    let p = pack.unwrap_or(&none);
    // What the pack asks for stays shown.
    let shown = agency
        .visible
        .as_ref()
        .map(|_| or(&agency.visible, &p.required).unwrap_or_default());
    let visible = match (&p.visible, shown) {
        (Some(p), Some(a)) => Some(format!("{} && {}", bracketed(p), bracketed(&a))),
        (p, a) => a.or_else(|| p.clone()),
    };
    let asked = asked || p.required.is_some() || agency.required.is_some();
    let (always, once_filled) = if asked {
        (None, agency.read_only.clone())
    } else {
        (agency.read_only.clone(), None)
    };
    Ok(FieldForm {
        when_hidden: match (&p.visible, &agency.visible) {
            (None, Some(_)) => agency.when_hidden,
            _ => p.when_hidden,
        },
        visible,
        required: or(&p.required, &agency.required),
        read_only: or(&p.read_only, &always),
        read_only_once_filled: once_filled,
    })
}

/// `src` in brackets that a comment at its end does not take in.
fn bracketed(src: &str) -> String {
    let end = if src.contains("//") { "\n" } else { "" };
    format!("({src}{end})")
}
