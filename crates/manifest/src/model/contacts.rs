//! One contact, one person (`unique_contacts` of a blueprint): the fields that hold a person's contacts, which of them
//! the agency keeps to one person each, and the family that may share one. The kernel applies it (`kernel::contacts`).
use super::*;

/// How two values of a contact field compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContactKind {
    /// Without surrounding spaces and without case.
    Email,
    /// By its digits and a leading `+` (`00` at the start is read as `+`).
    Phone,
}

/// `unique_contacts`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UniqueContactsDecl {
    /// The contact fields, each a free text field, and how its values compare.
    pub fields: BTreeMap<String, ContactKind>,
    /// Each contact field's timestamp: when a code sent to that contact proved it. The kernel alone writes it, and
    /// clears it when the contact changes.
    pub proven: BTreeMap<String, String>,
    /// The `text_list` key naming the fields that are unique now; its `allowed` values are exactly `fields`.
    pub setting: String,
    /// Who may hold the same contact: a guardian and their children.
    pub shared_by: FamilyDecl,
    /// The reason (409) of a write that gives a person a contact the writer sees on someone else.
    pub refused: String,
}

/// The links of a family: a record of `entity` says that the person `by` is the guardian of the people in `list`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FamilyDecl {
    /// This blueprint's uuid field that the links name a person by.
    pub on: String,
    pub entity: String,
    pub by: String,
    pub list: String,
    /// Text fields of `entity` equal to a literal (`{ role: parent }`).
    pub r#where: BTreeMap<String, String>,
}

impl UniqueContactsDecl {
    /// Checks the declaration against its blueprint, the registry and the reasons; the message names what is wrong.
    pub fn check(&self, m: &Manifest, b: &Blueprint) -> Result<(), String> {
        if self.fields.is_empty() {
            return Err("fields names at least one contact".into());
        }
        for name in self.fields.keys() {
            b.field(name)
                .filter(|f| f.ty == FieldType::Text && f.rules.options.is_empty())
                .ok_or_else(|| format!("{name} is not a free text field"))?;
        }
        if !self.proven.keys().eq(self.fields.keys()) {
            return Err("proven gives each of fields its timestamp, and nothing else".into());
        }
        // Without a list a create or an update sets every field.
        let open = |l: Option<&Vec<String>>, f: &String| l.is_none_or(|l| l.contains(f));
        for f in self.proven.values() {
            let stamp = b
                .field(f)
                .is_some_and(|x| x.ty == FieldType::Timestamp && x.nullable && x.default.is_none());
            let set = open(b.create.as_ref().and_then(|c| c.fields.as_ref()), f)
                || open(b.update.as_ref().and_then(|u| u.fields.as_ref()), f)
                || (b.commands.values()).any(|c| c.fields.contains(f) || c.set.contains_key(f));
            if !stamp || set {
                return Err(format!(
                    "proven {f}: a nullable timestamp no create, update or command sets"
                ));
            }
        }
        let key = m
            .key(&self.setting)
            .filter(|k| k.ty == KeyType::TextList)
            .ok_or_else(|| format!("{} is no text_list key", self.setting))?;
        let allowed: BTreeSet<&String> = key.allowed.iter().collect();
        if allowed != self.fields.keys().collect() {
            return Err(format!(
                "{} does not allow exactly the fields",
                self.setting
            ));
        }
        let of = &self.shared_by;
        let uuid = |b: &Blueprint, f: &str| b.field(f).is_some_and(|f| f.ty == FieldType::Uuid);
        let link = m.blueprints.iter().find(|x| x.entity == of.entity);
        let ok = uuid(b, &of.on)
            && link.is_some_and(|l| {
                uuid(l, &of.by)
                    && l.field(&of.list).is_some_and(|f| f.ty == FieldType::Json)
                    && !of.r#where.is_empty()
                    && of
                        .r#where
                        .keys()
                        .all(|k| l.field(k).is_some_and(|f| f.ty == FieldType::Text))
            });
        if !ok {
            return Err(format!(
                "shared_by: {} and {}.{} are uuids, {}.{} a list, where on its text fields",
                of.on, of.entity, of.by, of.entity, of.list
            ));
        }
        match m.reason(&self.refused) {
            Some(r) if r.status == 409 => Ok(()),
            _ => Err(format!("reason {} is not declared with 409", self.refused)),
        }
    }
}
