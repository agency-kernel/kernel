//! A code read from another field (`coded:` of a blueprint): a site's district from its postal code. The declaration
//! holds the tables, the tenant's setting names the one in use, and the kernel applies it to every create and update
//! (`kernel::coded`). With no table in use the field is typed by hand.
use std::collections::BTreeMap;

use serde::Deserialize;

use super::*;

/// One field filled from another.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodedDecl {
    /// The nullable text field that holds the code. A write may also send it: it must then be the one read.
    pub field: String,
    /// The text field the code is read from.
    pub from: String,
    /// The records it applies to: those that leave this field empty, or give it one of these values whatever the case
    /// (`{ country: [FR, France] }`). Empty: every record.
    #[serde(default)]
    pub when: BTreeMap<String, Vec<String>>,
    /// `text` key naming the table in use, or [`CodedDecl::NONE`]. It allows only the tables below and that word.
    pub setting: String,
    pub tables: BTreeMap<String, CodeTable>,
    /// The reason (422) of a write that sends another code than the one read.
    pub refused: String,
}

/// The codes of numbers, by how each number starts.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodeTable {
    /// How many digits a number has. One short is read with a zero in front, as a spreadsheet drops it.
    pub digits: u8,
    /// The first digits and the code they mean. The longest that fits decides; a number none fits has no code.
    pub prefixes: BTreeMap<String, String>,
}

impl CodeTable {
    /// The code of `number`, spaces aside.
    pub fn code(&self, number: &str) -> Option<&str> {
        let digits: String = number.chars().filter(|c| !c.is_whitespace()).collect();
        let want = usize::from(self.digits);
        if !digits.chars().all(|c| c.is_ascii_digit()) || !(want - 1..=want).contains(&digits.len())
        {
            return None;
        }
        let number = format!("{digits:0>want$}");
        (1..=want)
            .rev()
            .find_map(|n| self.prefixes.get(&number[..n]))
            .map(String::as_str)
    }
}

impl CodedDecl {
    /// The setting's value while no table is in use.
    pub const NONE: &'static str = "none";

    /// Checks the declaration against its blueprint, the registry and the reasons; the message names what is wrong.
    pub fn check(&self, m: &Manifest, b: &Blueprint) -> Result<(), String> {
        let text = |name: &str| {
            let f = b
                .field(name)
                .ok_or_else(|| format!("unknown field {name}"))?;
            // A refusal would tell what a hidden field holds.
            let hidden = b
                .access
                .as_ref()
                .is_some_and(|a| a.internal.contains(&f.name));
            if f.ty != FieldType::Text || !f.rules.options.is_empty() || hidden {
                return Err(format!("{name} is not a free text field everyone reads"));
            }
            Ok(f)
        };
        let field = text(&self.field)?;
        if !field.nullable || self.from == self.field || self.when.contains_key(&self.field) {
            return Err(format!("{} is nullable and read from others", self.field));
        }
        for name in std::iter::once(&self.from).chain(self.when.keys()) {
            text(name)?;
        }
        // Only a plain write reads the code before its checks and tells its event of it.
        for name in [&self.field, &self.from]
            .into_iter()
            .chain(self.when.keys())
        {
            let writes = |c: &CommandDecl| c.fields.contains(name) || c.set.contains_key(name);
            if b.commands.iter().any(|(_, c)| writes(c)) {
                return Err(format!("a command writes {name}"));
            }
        }
        if b.locks.iter().any(|l| l.fields.contains(&self.field)) {
            return Err(format!("{} can be locked", self.field));
        }
        if self.when.values().any(Vec::is_empty) {
            return Err("when: a field with no value".into());
        }
        let max = field.rules.max_len.unwrap_or(u32::MAX) as usize;
        for (name, t) in &self.tables {
            let digits = usize::from(t.digits);
            let number = |p: &String| {
                (1..=digits).contains(&p.len()) && p.chars().all(|c| c.is_ascii_digit())
            };
            if digits < 2
                || t.prefixes.is_empty()
                || !t.prefixes.keys().all(number)
                || t.prefixes
                    .values()
                    .any(|c| c.is_empty() || c.chars().count() > max)
            {
                return Err(format!(
                    "table {name}: first digits of a number of {digits}, each with a code {} may hold",
                    self.field
                ));
            }
        }
        let d = m
            .key(&self.setting)
            .ok_or_else(|| format!("undeclared key {}", self.setting))?;
        // Read for the whole tenant: a value set elsewhere would silently do nothing.
        if d.ty != KeyType::Text || d.scopes.contains(&Scope::OrgUnit) || !d.targets.is_empty() {
            return Err(format!("{} is not a text key of the tenant", self.setting));
        }
        let known = |a: &String| a == Self::NONE || self.tables.contains_key(a);
        if self.tables.contains_key(Self::NONE)
            || !d.allowed.iter().any(|a| a == Self::NONE)
            || !d.allowed.iter().all(known)
        {
            return Err(format!(
                "{} must allow {} and only the tables declared here",
                self.setting,
                Self::NONE
            ));
        }
        match m.reason(&self.refused) {
            Some(d) if d.status == 422 => Ok(()),
            _ => Err(format!("{} is not a declared 422 reason", self.refused)),
        }
    }
}
