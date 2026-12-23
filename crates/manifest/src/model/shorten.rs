//! Names kept short (`shorten:` of a blueprint): how many letters of a text field are stored depends on the values a
//! record holds in another field and on three declared settings, so an agency changes it without a release (a pupil's
//! surname kept to two letters for the delivery modes the agency lists). The kernel applies it on every write
//! (`kernel::shorten`), and the entity metadata serves it with the tenant's values, so a form shows the same limit.
use super::*;

/// What the `mixed` setting may say: a record that holds both a listed value and another one keeps the whole text
/// (`full`) or is shortened too (`shorten`).
pub const MIXED: [&str; 2] = ["full", "shorten"];

/// One shortened field.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShortenDecl {
    /// The text field stored short.
    pub field: String,
    /// Text fields shown next to it (a first name). When the short text and these equal those of another record the
    /// writer sees, the writer may add letters, one at a time.
    pub with: Vec<String>,
    /// The records it applies to: closed-list fields equal to a literal (`{ kind: learner }`). Empty: every record.
    #[serde(default)]
    pub when: BTreeMap<String, String>,
    /// The field whose value decides: a single choice, or a multi-select.
    pub by: String,
    /// `text_list` key: the values of `by` that shorten (none: the rule is off). It allows only options of `by`.
    pub values: String,
    /// `int` key: how many letters are kept.
    pub letters: String,
    /// `text` key ([`MIXED`]), needed when `by` is a multi-select: what a record holding both kinds of value does.
    #[serde(default)]
    pub mixed: Option<String>,
    /// The reason (422) of a write that sets the field, `by` or a `when` field on a record with no value in `by`
    /// while the rule is on: nothing says whether its text may be kept whole.
    pub refused: String,
}

impl ShortenDecl {
    /// Checks the declaration against its blueprint, the registry and the reasons; the message names what is wrong.
    pub fn check(&self, m: &Manifest, b: &Blueprint) -> Result<(), String> {
        let shown = |name: &str| {
            let f = b
                .field(name)
                .ok_or_else(|| format!("unknown field {name}"))?;
            // A refusal or a kept letter would tell what a hidden field holds.
            if b.access
                .as_ref()
                .is_some_and(|a| a.internal.contains(&f.name))
            {
                return Err(format!("{name} is internal"));
            }
            Ok(f)
        };
        let closed = |f: &Field| f.ty == FieldType::Text && !f.rules.options.is_empty();
        for name in std::iter::once(&self.field).chain(&self.with) {
            let f = shown(name)?;
            if f.ty != FieldType::Text || !f.rules.options.is_empty() {
                return Err(format!("{name} is not a free text field"));
            }
        }
        if self.with.is_empty() || self.with.contains(&self.field) {
            return Err("with names the other fields shown with it, at least one".into());
        }
        for (name, v) in &self.when {
            let f = shown(name)?;
            if !closed(f) || f.nullable || f.default.is_some() || !f.rules.options.contains(v) {
                return Err(format!(
                    "when: {name} is not a required option list holding {v}"
                ));
            }
        }
        let by = shown(&self.by)?;
        let many = by.ty == FieldType::Json && by.rules.multiple && by.ref_to.is_none();
        if by.rules.options.is_empty() || !(many || closed(by)) {
            return Err(format!(
                "{} is neither a single choice nor a multi-select",
                self.by
            ));
        }
        // A command's fields reach the job table as sent (a bulk command): only plain writes set a shortened field.
        if let Some((c, _)) = b
            .commands
            .iter()
            .find(|(_, c)| c.fields.contains(&self.field) || c.set.contains_key(&self.field))
        {
            return Err(format!("command {c} writes {}", self.field));
        }
        let key = |k: &str, ty: KeyType| {
            let d = m.key(k).ok_or_else(|| format!("undeclared key {k}"))?;
            if d.ty != ty {
                return Err(format!("{k} is not a {} key", ty.as_str()));
            }
            // Read for the whole tenant: a value set elsewhere would silently do nothing.
            if d.scopes.contains(&Scope::OrgUnit) || !d.targets.is_empty() {
                return Err(format!("{k} cannot be set per org unit or by target"));
            }
            Ok(d)
        };
        let values = key(&self.values, KeyType::TextList)?;
        if values.allowed.is_empty() || values.allowed.iter().any(|a| !by.rules.options.contains(a))
        {
            return Err(format!(
                "{} must allow only options of {}",
                self.values, self.by
            ));
        }
        if key(&self.letters, KeyType::Int)?.min.is_none_or(|n| n < 1) {
            return Err(format!("{} keeps at least one letter", self.letters));
        }
        match &self.mixed {
            Some(k) if key(k, KeyType::Text)?.allowed != MIXED => {
                return Err(format!("{k} must allow {}", MIXED.join(" and ")));
            }
            Some(_) if !many => {
                return Err(format!(
                    "{} is a single choice: mixed says nothing",
                    self.by
                ));
            }
            None if many => return Err(format!("{} is a multi-select: name mixed", self.by)),
            _ => {}
        }
        match m.reason(&self.refused) {
            Some(d) if d.status == 422 => Ok(()),
            _ => Err(format!("{} is not a declared 422 reason", self.refused)),
        }
    }
}
