//! What a person did, for their own activity feed (`feed:` of a blueprint): the sessions they gave, the reports they
//! handed in. Each entity declares which of its records count and which date they bear; the server merges them, newest
//! first, from the reader's own lists (`GET /v1/me/activity`). Nothing is stored for it.
use std::collections::BTreeSet;

use super::*;

/// The setting that says which kinds an agency shows.
pub const FEED_KINDS: &str = "activity_feed.kinds";

/// One kind of event, from the records of one entity. A kind declared again there finds the person another way (a
/// session's main tutor, or one on its roster): a record found twice is one entry.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeedDecl {
    /// Its name in the feed, one of [`FEED_KINDS`], worded by `feed.<kind>`.
    pub kind: String,
    /// Whose it is: an access attribute that is a user, or `<related set>.<field>`, a field of the set's rows that names
    /// a user.
    pub person: String,
    /// The records that count: closed-list fields and the values each may hold. All must fit.
    pub when: BTreeMap<String, Vec<String>>,
    /// The timestamp it is dated and sorted by. A record without one is not in the feed.
    pub at: String,
    /// The fields served with it.
    pub shows: Vec<String>,
    /// The record it is about, when that is another one (a report's session).
    #[serde(default)]
    pub about: Option<AboutDecl>,
}

/// See [`FeedDecl::about`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AboutDecl {
    /// The reference that names it.
    pub by: String,
    /// Its fields served, where the reader sees it.
    pub shows: Vec<String>,
}

/// `name` is a column of `b` a reader is served.
fn served(b: &Blueprint, name: &str) -> Result<(), String> {
    match crate::validate::column_type(b, name) {
        None => Err(format!("unknown field {name}")),
        Some(_) if crate::sources::internal(b, name) => Err(format!("{name} is internal")),
        Some(_) => Ok(()),
    }
}

impl FeedDecl {
    /// Checks the declaration against its blueprint; the message names what is wrong.
    pub fn check(&self, m: &Manifest, b: &Blueprint) -> Result<(), String> {
        if !b.generic_api {
            return Err("only a generic entity's records can be opened from a feed".into());
        }
        // The field may be internal: it is only ever asked for the caller's own id, and never served.
        let user = |b: &Blueprint, is: &dyn Fn(&str, &AttrDecl) -> bool| {
            let mut attrs = b.access.iter().flat_map(|a| &a.attrs);
            attrs.any(|(n, a)| a.ref_type.as_deref() == Some("User") && is(n, a))
        };
        let person = match self.person.split_once('.') {
            None => user(b, &|n, _| n == self.person),
            Some((set, field)) => b.list.related.iter().any(|r| {
                r.name == set
                    && r.fields.iter().any(|f| f == field)
                    && (m.blueprint(&r.entity)).is_some_and(|c| user(c, &|_, a| a.field == field))
            }),
        };
        if !person {
            return Err(format!("person: {} names no user", self.person));
        }
        served(b, &self.at)?;
        let filterable = |f: &String| b.list.filter.contains(f);
        let at = &self.at;
        if b.field(at).map(|f| f.ty) != Some(FieldType::Timestamp) {
            return Err(format!("at: {at} is not a timestamp of its own"));
        }
        if !b.list.sort.contains(at) {
            return Err(format!("at: the list does not sort by {at}"));
        }
        if !filterable(at) {
            return Err(format!("at: the list does not filter by {at}"));
        }
        if self.when.is_empty() || self.shows.is_empty() {
            return Err("when and shows each name at least one field".into());
        }
        for (name, values) in &self.when {
            served(b, name)?;
            // One value of its own: a list of values or another record's is not compared this way.
            let Some(own) = b.field(name).filter(|f| f.ty == FieldType::Text) else {
                return Err(format!("when: {name} is not one text of its own"));
            };
            if values.is_empty() || !filterable(name) {
                return Err(format!("when: {name} is not filterable, or lists no value"));
            }
            // A value nothing can hold would leave the feed empty without a word.
            let known = closed(b, own);
            if let Some(v) = values.iter().find(|v| !known.contains(v)) {
                return Err(format!("when: {name} never holds {v}"));
            }
        }
        for name in &self.shows {
            served(b, name)?;
        }
        if let Some(a) = &self.about {
            served(b, &a.by)?;
            let to = (b.field(&a.by).and_then(Field::single_ref)).and_then(|e| m.blueprint(e));
            let Some(to) = to.filter(|to| to.generic_api && !a.shows.is_empty()) else {
                return Err(format!("about: {} references no record to show", a.by));
            };
            for name in &a.shows {
                served(to, name).map_err(|e| format!("about: {e}"))?;
                if to.field(name).is_none() {
                    return Err(format!("about: {name} is not its own field"));
                }
            }
        }
        Ok(())
    }
}

/// The values a field can hold: its lifecycle's states, or its options.
fn closed(b: &Blueprint, f: &Field) -> Vec<String> {
    match &b.lifecycle {
        Some(lc) if lc.field == f.name => lc.states.iter().map(|s| s.id.clone()).collect(),
        _ => f.rules.options.clone(),
    }
}

/// A kind reads one entity and always shows the same of it, and the setting allows exactly the kinds declared.
pub fn check_feeds(m: &Manifest) -> Result<(), String> {
    let mut kinds = BTreeMap::new();
    for b in &m.blueprints {
        for d in &b.feed {
            let says = (&b.entity, &d.at, &d.shows, &d.about);
            if *kinds.entry(d.kind.as_str()).or_insert(says) != says {
                return Err(format!(
                    "feed kind {} is declared twice, with other records, dates or fields",
                    d.kind
                ));
            }
        }
    }
    if kinds.is_empty() {
        return Ok(());
    }
    let allowed: BTreeSet<&str> = (m.key(FEED_KINDS).into_iter())
        .flat_map(|k| k.allowed.iter().map(String::as_str))
        .collect();
    if !allowed.iter().eq(kinds.keys()) {
        let kinds: Vec<&str> = kinds.into_keys().collect();
        return Err(format!(
            "{FEED_KINDS} must allow the feed kinds: {}",
            kinds.join(", ")
        ));
    }
    Ok(())
}
