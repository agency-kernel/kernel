//! Who reads a record about a person (`access.readers` of a blueprint): the settings that list, per delivery mode of
//! the person, the roles whose holders read it. The access policies stay the ceiling, twice: on the record itself, and
//! on the person, whom each listed role must read on its own.
use super::*;

/// `access.readers`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadersDecl {
    /// The field naming the person the record is about: a required reference no update changes.
    pub of: String,
    /// The person's field that decides which list applies: a multiple choice. A person with several of its options is
    /// read by who is listed for any of them.
    pub by: String,
    /// The option a person with none set is judged by.
    pub unset: String,
    /// The `text_list` key of who reads: entries `<option of by>:<role>`, each one of the key's `allowed` values, so
    /// one value sets every list and a typing error is refused when it is saved.
    pub roles: String,
    /// A `text_list` key: the options of `by` whose people show the record's fields on other records' lists (a lookup,
    /// a count). A person with any other option shows nothing there, whoever reads.
    pub lists: String,
}

impl ReadersDecl {
    /// Checks the declaration against its blueprint and the registry; the message names what is wrong.
    pub fn check(&self, m: &Manifest, b: &Blueprint) -> Result<(), String> {
        let of = b
            .field(&self.of)
            .ok_or_else(|| format!("unknown field {}", self.of))?;
        let target = of
            .single_ref()
            .filter(|_| of.ty == FieldType::Uuid && !of.nullable)
            .ok_or_else(|| format!("{} is not a required reference", self.of))?;
        let fixed = b
            .update
            .as_ref()
            .and_then(|u| u.fields.as_ref())
            .is_some_and(|fs| !fs.contains(&self.of));
        if !fixed {
            return Err(format!("an update may change {}", self.of));
        }
        if !b.commands.is_empty() {
            return Err("a record with commands has none".into());
        }
        // A summary, or a lookup the kernel reads for everyone (which needs one), would pass the lists by.
        if b.access.as_ref().is_some_and(|a| !a.summary.is_empty()) {
            return Err("a record with a summary has none".into());
        }
        let p = m
            .blueprints
            .iter()
            .find(|x| x.entity == target)
            .filter(|x| x.access.is_some())
            .ok_or_else(|| format!("{target} has no access map"))?;
        let by = p
            .field(&self.by)
            .filter(|f| f.ty == FieldType::Json && f.rules.multiple && !f.rules.options.is_empty())
            .ok_or_else(|| format!("{target}.{} is not a multiple choice", self.by))?;
        let options = &by.rules.options;
        if !options.contains(&self.unset) {
            return Err(format!("{} is no option of {}", self.unset, self.by));
        }
        let allowed = |key: &String| {
            m.registry
                .iter()
                .find(|k| k.key == *key && k.ty == KeyType::TextList && !k.allowed.is_empty())
                .map(|k| &k.allowed)
                .ok_or_else(|| format!("{key} is no text_list key with allowed values"))
        };
        for v in allowed(&self.roles)? {
            match v.split_once(':') {
                Some((o, role)) if options.iter().any(|x| x == o) && !role.is_empty() => {}
                _ => return Err(format!("{}: {v} is no {}:role", self.roles, self.by)),
            }
        }
        for v in allowed(&self.lists)? {
            if !options.contains(v) {
                return Err(format!("{}: {v} is no option of {}", self.lists, self.by));
            }
        }
        Ok(())
    }
}
