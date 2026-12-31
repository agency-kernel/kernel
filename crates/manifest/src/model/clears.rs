//! Fields a change empties (`clears:` of a blueprint): someone who comes back has no exit date or reason any more. The
//! kernel empties them in the write that makes the condition true (`kernel::clears`), whoever writes and whatever
//! they send for these fields: a form sends back what it showed.
use serde::Deserialize;

use super::*;

/// Fields emptied by the updates and commands that make `when` true.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClearsDecl {
    /// A condition on the record as the write leaves it and as it was:
    /// `before.status == 'archived' && record.status != 'archived'`.
    pub when: String,
    /// The nullable fields it empties.
    pub fields: Vec<String>,
}

impl ClearsDecl {
    /// The fields a write of `written` may empty: told from the names alone, whatever a row holds.
    pub fn emptied_by(&self, written: impl Fn(&str) -> bool) -> &[String] {
        let read = crate::cel::selected(&self.when, "record");
        if read.iter().any(|f| written(f)) {
            &self.fields
        } else {
            &[]
        }
    }

    /// Checks the declaration against its blueprint; the message names what is wrong. The condition compares the two
    /// states by visible fields the write itself does not empty, so an answer never tells of a hidden one.
    pub(crate) fn check(&self, m: &Manifest, b: &Blueprint) -> Result<(), String> {
        crate::cel::check_bool(&self.when, &crate::cel::rule_env(m, b))
            .map_err(|e| e.to_string())?;
        let roots = crate::cel::idents(&self.when);
        if !roots.contains("before") || roots.iter().any(|r| r != "before" && r != "record") {
            return Err("when: compares before and record, nothing else".into());
        }
        let mut read = std::collections::BTreeSet::new();
        for root in ["record", "before"] {
            if crate::cel::used_whole(&self.when, root) {
                return Err(format!("when: uses {root} other than as {root}.<field>"));
            }
            read.extend(crate::cel::selected(&self.when, root));
        }
        if let Some(f) = read.iter().find(|f| {
            b.field(f).is_none() || crate::sources::internal(b, f) || self.fields.contains(f)
        }) {
            return Err(format!(
                "when: reads {f}, not a visible field it leaves as it is"
            ));
        }
        if self.fields.is_empty() {
            return Err("fields: names none".into());
        }
        let attribute = |f: &str| {
            b.access
                .as_ref()
                .is_some_and(|a| a.attrs.values().any(|x| x.field == f))
        };
        let plain = |f: &str| {
            b.field(f)
                .is_some_and(|x| x.nullable && x.ty != FieldType::File)
        };
        if let Some(f) = (self.fields.iter()).find(|f| !plain(f) || attribute(f)) {
            return Err(format!(
                "fields: {f} is a nullable field, no file and no access attribute"
            ));
        }
        match (self.fields.iter()).find_map(|f| read_before(b, f).map(|by| (f, by))) {
            Some((f, by)) => Err(format!("fields: {f} is read by {by}, before it is emptied")),
            None => Ok(()),
        }
    }
}

/// What a write decides from field `f` before it empties it, and would leave standing on the old value.
fn read_before(b: &Blueprint, f: &str) -> Option<String> {
    let by = |src: &str| {
        ["record", "before"]
            .iter()
            .any(|r| crate::cel::selected(src, r).contains(f))
    };
    if b.clears.iter().any(|c| by(&c.when)) {
        return Some("another clears".into());
    }
    let reads = |src: &String| crate::form_rules::reads(&b.relations, src).contains(f);
    let asks = |r: &&crate::form_rules::FormRule| {
        [&r.visible, &r.required, &r.read_only]
            .into_iter()
            .flatten()
            .any(reads)
    };
    if let Some(r) = b.form_rules.iter().find(asks) {
        return Some(format!("the form rule {}", r.id));
    }
    decided_before(b, f)
}

/// The code, the short text or the list a write works out from field `f` as it was sent.
pub(super) fn decided_before(b: &Blueprint, f: &str) -> Option<String> {
    let coded = |c: &&CodedDecl| c.field == f || c.from == f || c.when.contains_key(f);
    if let Some(c) = b.coded.iter().find(coded) {
        return Some(format!("the code {}", c.field));
    }
    let short = |s: &&ShortenDecl| s.by == f || s.when.contains_key(f);
    if let Some(s) = b.shorten.iter().find(short) {
        return Some(format!("the short text {}", s.field));
    }
    let list = |x: &&Field| {
        let on = x.source.iter().flat_map(|s| &s.depends);
        on.into_iter().any(|d| d.on == f)
            || (x.name == f && x.source.iter().any(|s| !s.fill.is_empty()))
    };
    let x = b.fields.iter().find(list)?;
    Some(format!("the list of {}", x.name))
}
