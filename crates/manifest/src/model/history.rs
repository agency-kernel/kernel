//! The fields whose old and new value a change leaves in the record's history (`history` of a blueprint), and who may
//! read them. The kernel writes and serves them (`kernel::history`).
use super::*;

/// `history`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryDecl {
    /// The fields whose old and new value are kept with each change of a record.
    pub fields: Vec<String>,
    /// The `text_list` key naming the roles that read them, each on the records that role itself reaches. A field the
    /// reader may not see on the record stays out of its history too.
    pub roles_key: String,
    /// The field that names the record's person: the same roles read when that person used the agency's apps.
    pub sign_ins: Option<String>,
}

impl HistoryDecl {
    /// Checks the declaration against its blueprint and the registry; the message names what is wrong.
    pub fn check(&self, m: &Manifest, b: &Blueprint) -> Result<(), String> {
        if self.fields.is_empty() {
            return Err("fields names at least one field".into());
        }
        for (i, name) in self.fields.iter().enumerate() {
            let f = b
                .field(name)
                .ok_or_else(|| format!("unknown field {name}"))?;
            if self.fields[..i].contains(name) {
                return Err(format!("{name} twice"));
            }
            // A file is told by its digests already; the id and the version say nothing of the record.
            if f.ty == FieldType::File || matches!(name.as_str(), "id" | "version") {
                return Err(format!("{name} has no value to keep"));
            }
            // An id that says of no table what it names could not be checked against what the reader sees.
            if f.ty == FieldType::Uuid && f.ref_to.is_none() {
                return Err(format!("{name} is an id that names no table"));
            }
        }
        if let Some(p) = &self.sign_ins {
            // Shown to whoever reads the record: an internal one would tell a hidden link by its lines.
            let hidden = b.access.iter().any(|a| a.internal.contains(p));
            if hidden || b.field(p).is_none_or(|f| f.ty != FieldType::Uuid) {
                return Err(format!(
                    "sign_ins {p}: not an id everyone who reads the record sees"
                ));
            }
        }
        match &b.access {
            None => return Err("a blueprint nobody reads has no history to show".into()),
            // A record's own list of readers narrows a role: the roles that read a history are asked without it.
            Some(a) if a.readers.is_some() => {
                return Err("a blueprint with readers of its own keeps no history".into());
            }
            Some(_) => {}
        }
        if !m
            .key(&self.roles_key)
            .is_some_and(|k| k.ty == KeyType::TextList)
        {
            return Err(format!("roles_key {}: not a text_list key", self.roles_key));
        }
        Ok(())
    }
}
