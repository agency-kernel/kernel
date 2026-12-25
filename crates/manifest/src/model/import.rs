//! A table's import (`import` of a blueprint): the columns its file has and what makes a row a duplicate, both the
//! agency's settings. The kernel applies the duplicate rule (`kernel::bulk`); the file itself is the screen's.
use super::*;

/// `import`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportDecl {
    /// The `text_list` key naming the file's columns, in order; its `allowed` values are fields a create takes. An
    /// empty list leaves the columns to the page.
    pub columns: String,
    /// The `text_list` key naming the fields that make two rows the same one when all are equal; its `allowed` values
    /// are text or date fields a create takes. An empty list: no row is a duplicate.
    pub duplicates: String,
    /// The reason (409) of a row that repeats an earlier row of its file, or a record the importer sees.
    pub refused: String,
}

impl ImportDecl {
    /// Checks the declaration against its blueprint, the registry and the reasons; the message names what is wrong.
    pub fn check(&self, m: &Manifest, b: &Blueprint) -> Result<(), String> {
        let created = b.create.as_ref().and_then(|c| c.fields.as_ref());
        for (setting, compared) in [(&self.columns, false), (&self.duplicates, true)] {
            let key = m
                .key(setting)
                .filter(|k| k.ty == KeyType::TextList && !k.allowed.is_empty())
                .ok_or_else(|| format!("{setting} is no text_list key with allowed values"))?;
            for name in &key.allowed {
                let field = b
                    .field(name)
                    .filter(|_| created.is_none_or(|c| c.contains(name)))
                    .ok_or_else(|| format!("{setting} allows {name}, which no create takes"))?;
                if compared && !matches!(field.ty, FieldType::Text | FieldType::Date) {
                    return Err(format!("{setting} allows {name}, no text or date field"));
                }
            }
        }
        match m.reason(&self.refused) {
            Some(r) if r.status == 409 => Ok(()),
            _ => Err(format!("reason {} is not declared with 409", self.refused)),
        }
    }
}
