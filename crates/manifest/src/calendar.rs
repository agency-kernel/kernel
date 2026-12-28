//! What a pack lets people take into a calendar of their own (ADR 049): `packs/<pack>/calendar.yaml`, one entity with a
//! start and an end, who takes part in a record of it, and for each of its kinds the roles that kind is offered to.
use std::collections::BTreeMap;

use serde::Deserialize;
use serde::de::{Deserializer, Error as _, MapAccess, Visitor};

use crate::{Blueprint, Manifest, ManifestError, err};

pub const PATH: &str = "calendar.yaml";
const FORMAT: &str = "calendar/1";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CalendarFile {
    format: String,
    pub entity: String,
    pub starts: String,
    pub ends: String,
    pub title: String,
    /// References; the first one a record has says where it is.
    pub place: Vec<String>,
    /// A record in one of these states has no entry.
    pub off: Vec<String>,
    pub who: TakesPart,
    /// The field that tells the kinds apart.
    pub kind: String,
    /// Each of its options, with the roles it is offered to. None: it is never written.
    #[serde(deserialize_with = "once_each")]
    pub kinds: BTreeMap<String, Vec<String>>,
}

/// A person takes part when one of `by` names them, or a record joined to it does.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakesPart {
    pub by: Vec<String>,
    #[serde(default)]
    pub joined: Option<JoinedPeople>,
}

/// The records of `entity` that name the session in `of` and a person in `person`, in one of `states`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JoinedPeople {
    pub entity: String,
    pub of: String,
    pub person: String,
    pub states: Vec<String>,
}

/// A kind written twice would keep its last list in silence.
fn once_each<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, Vec<String>>, D::Error> {
    struct Kinds;
    impl<'de> Visitor<'de> for Kinds {
        type Value = BTreeMap<String, Vec<String>>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("the kinds, each with its roles")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Self::Value, A::Error> {
            let mut out = BTreeMap::new();
            while let Some((k, roles)) = m.next_entry::<String, Vec<String>>()? {
                if out.contains_key(&k) {
                    return Err(A::Error::custom(format!("{k} is there twice")));
                }
                out.insert(k, roles);
            }
            Ok(out)
        }
    }
    d.deserialize_map(Kinds)
}

/// `states` are states of `b`, and at least one.
fn known(b: &Blueprint, states: &[String]) -> bool {
    let of = b.lifecycle.as_ref().map(|l| l.states.as_slice());
    let is_one = |s: &String| of.unwrap_or(&[]).iter().any(|d| d.id == *s);
    !states.is_empty() && states.iter().all(is_one)
}

pub(crate) fn check(m: &Manifest) -> Result<(), ManifestError> {
    let Some(c) = &m.calendar else {
        return Ok(());
    };
    let bad = |m: String| Err(err(PATH, m));
    if c.format != FORMAT {
        return bad(format!("format {}", c.format));
    }
    let Some(b) = m.blueprint(&c.entity) else {
        return bad(format!("entity {} not found", c.entity));
    };
    // What the pack says of a session's time, place and people already, the overlap rule and the participants: another
    // field here would put a reason, or someone who has no part in it, in a calendar.
    let Some(o) = &b.conflicts else {
        return bad(format!("{} has no `conflicts`: when is it?", c.entity));
    };
    if (&c.starts, &c.ends) != (&o.starts, &o.ends) {
        return bad(format!("starts, ends: not the times of {}", c.entity));
    }
    if b.display.as_deref() != Some(format!("{{{}}}", c.title).as_str()) {
        return bad(format!("title: {} is not what {} shows", c.title, c.entity));
    }
    let people: Vec<&String> = b.participants.values().flatten().collect();
    // The room its overlap rule guards, or the part of the agency it is in. That rule guards people too: never one.
    let part = |f: &String| {
        let attrs = b.access.iter().flat_map(|a| a.attrs.values());
        attrs
            .into_iter()
            .any(|a| a.closure.is_some() && a.field == *f)
    };
    for f in &c.place {
        let to = b
            .fields
            .iter()
            .find(|d| d.name == *f)
            .and_then(|d| d.ref_to.as_ref());
        if to.is_none() || people.contains(&f) || !(part(f) || o.over.contains(f)) {
            return bad(format!("place: {f} is no place of {}", c.entity));
        }
    }
    if !known(b, &c.off) {
        return bad(format!("off: not states of {}", c.entity));
    }
    // One forgotten would bring back what was taken off.
    if let Some(s) = o.ignore_states.iter().find(|s| !c.off.contains(s)) {
        return bad(format!("off: {s} takes nobody's time"));
    }
    if c.who.by.is_empty() || !c.who.by.iter().all(|f| people.contains(&f)) {
        return bad(format!("who: by names the participants of {}", c.entity));
    }
    if let Some(j) = &c.who.joined {
        let Some(of) = m.blueprint(&j.entity) else {
            return bad(format!("who: entity {} not found", j.entity));
        };
        let same = |r: &crate::ConflictRoster| {
            (&r.entity, &r.by, &r.party) == (&j.entity, &j.of, &j.person)
        };
        if !o.roster.as_ref().is_some_and(same) || !known(of, &j.states) {
            return bad(format!("who: joined is not the roster of {}", c.entity));
        }
    }
    // The kind leaves with every entry, whatever the agency confirmed: the choice that says what a session is, no other.
    let chooses = b.variants.as_ref().and_then(|v| v.by.get("kind"));
    if chooses != Some(&c.kind) {
        return bad(format!("kind: {} is not the kind of {}", c.kind, c.entity));
    }
    let kind = b.fields.iter().find(|d| d.name == c.kind && !d.nullable);
    let options = kind.map_or(&[][..], |d| d.rules.options.as_slice());
    if options.is_empty() {
        return bad(format!(
            "kind: {} is no required choice of {}",
            c.kind, c.entity
        ));
    }
    // A kind added later is decided about, not left out in silence.
    if let Some(o) = options.iter().find(|o| !c.kinds.contains_key(*o)) {
        return bad(format!("kinds: nobody decided about {o}"));
    }
    if let Some(k) = c.kinds.keys().find(|k| !options.contains(k)) {
        return bad(format!("kinds: {k} is no option of {}", c.kind));
    }
    let roles = crate::recipients::declared_roles(m);
    match c.kinds.values().flatten().find(|r| !roles.contains(r)) {
        Some(r) => bad(format!("kinds: {r} is not a role")),
        None => Ok(()),
    }
}
