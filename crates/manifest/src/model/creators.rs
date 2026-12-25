//! Who creates which kind of record (`create.by_role` of a blueprint): a closed-list field and, for each of its
//! values, the setting that lists the roles whose holders create such a record. The access policies stay the ceiling:
//! a role creates what its policies permit, where they permit it, and only if the setting lists it too.
use super::*;

/// `create.by_role`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateByRole {
    /// The field that says what kind of record it is: a required closed list, not internal, without a default.
    pub field: String,
    /// Each option of the field and its `text_list` key: the roles that create a record of that kind. A kind without
    /// a key would be open to every role the policies permit, so each one has its own.
    pub roles: BTreeMap<String, String>,
}

impl CreateByRole {
    /// Checks the declaration against its blueprint and the registry; the message names what is wrong.
    pub fn check(&self, m: &Manifest, b: &Blueprint) -> Result<(), String> {
        let f = b
            .field(&self.field)
            .ok_or_else(|| format!("unknown field {}", self.field))?;
        let closed = f.ty == FieldType::Text && !f.rules.options.is_empty();
        if !closed || f.nullable || f.default.is_some() {
            return Err(format!("{} is not a required option list", self.field));
        }
        if b.access
            .as_ref()
            .is_some_and(|a| a.internal.contains(&f.name))
        {
            return Err(format!("{} is internal", self.field));
        }
        if let Some(v) = self.roles.keys().find(|v| !f.rules.options.contains(v)) {
            return Err(format!("{v} is no option of {}", self.field));
        }
        for v in &f.rules.options {
            let key = self
                .roles
                .get(v)
                .ok_or_else(|| format!("no setting for {v}"))?;
            if !m
                .registry
                .iter()
                .any(|k| k.key == *key && k.ty == KeyType::TextList)
            {
                return Err(format!("{key} is no text_list key"));
            }
        }
        Ok(())
    }
}
