//! Whose class opens the learning content (ADR 043): `packs/<pack>/content.yaml` names an entity, its field that points
//! at the class, and the field of the class an agency's page table is written with.
use serde::Deserialize;

use crate::{Blueprint, FieldType, ManifestError, err};

const PATH: &str = "content.yaml";
const FORMAT: &str = "content/1";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContentFile {
    format: String,
    /// Whose page it is.
    pub entity: String,
    /// Its reference to the class.
    pub class: String,
    /// The text that names the class, on the record the reference points at.
    pub code: String,
}

impl ContentFile {
    /// The tables of the person and of the class.
    pub fn tables<'a>(&self, blueprints: &'a [Blueprint]) -> Option<(&'a str, &'a str)> {
        let find = |e: &str| blueprints.iter().find(|b| b.entity == e);
        let person = find(&self.entity)?;
        let f = person.fields.iter().find(|f| f.name == self.class)?;
        let class = find(f.ref_to.as_deref().filter(|_| f.ty == FieldType::Uuid)?)?;
        let code = class.fields.iter().find(|f| f.name == self.code)?;
        (code.ty == FieldType::Text && !code.nullable)
            .then_some((person.table.as_str(), class.table.as_str()))
    }

    pub(crate) fn check(&self, blueprints: &[Blueprint]) -> Result<(), ManifestError> {
        if self.format != FORMAT {
            return Err(err(PATH, format!("format {}", self.format)));
        }
        if self.tables(blueprints).is_none() {
            return Err(err(
                PATH,
                format!(
                    "{}.{}: not a reference to a record with a text {}",
                    self.entity, self.class, self.code
                ),
            ));
        }
        Ok(())
    }
}
