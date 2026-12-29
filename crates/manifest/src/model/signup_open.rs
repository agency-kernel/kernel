//! A sign-up opened at once (`open` of the sign-up blueprint, f-self-signup): what the kernel creates when an agency
//! opens a request of one of its types without a coordinator's accept (`kernel::identity::signup_open`). The pack
//! names the requester's own record, how it is filled from the request, and the role each type of request gets.
use super::*;

/// `open`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignupOpenDecl {
    /// The declared principal (`automations.yaml` `principals`) the opening runs as: the pack's policies name its
    /// role alone, never the identity callback's, which other webhooks share.
    pub run_as: String,
    /// The entity of the requester's own record.
    pub entity: String,
    /// That record's uuid field the kernel sets to the requester's new user id.
    pub actor: String,
    /// The request's text field whose value picks the type (one with options).
    pub by: String,
    /// Each type a request may open as: the membership role it gets and the record's fixed values.
    pub types: BTreeMap<String, SignupOpenType>,
    /// The record's fields filled from the request's (`target: source`). A text source of a `multiple` json target
    /// becomes a list of one; a null stays null.
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    /// The record's fixed values, for every type.
    #[serde(default)]
    pub set: BTreeMap<String, String>,
}

/// One type of `open.types`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignupOpenType {
    /// The role of the requester's membership, at the request's org unit (the kernel checks it against the role
    /// order when it loads the pack).
    pub role: String,
    /// The record's fixed values for this type.
    #[serde(default)]
    pub set: BTreeMap<String, String>,
}

impl SignupOpenDecl {
    /// Checks the declaration against the sign-up blueprint `b` and the record's; the message names what is wrong.
    pub fn check(&self, m: &Manifest, b: &Blueprint) -> Result<(), String> {
        if m.principal(&self.run_as).is_none() {
            return Err(format!(
                "run_as: {} is not a declared principal",
                self.run_as
            ));
        }
        let by = b
            .field(&self.by)
            .filter(|f| f.ty == FieldType::Text && !f.rules.options.is_empty())
            .ok_or_else(|| format!("by: {} is not a text field with options", self.by))?;
        if self.types.is_empty() {
            return Err("types names at least one type".into());
        }
        let t = m
            .blueprints
            .iter()
            .find(|x| x.entity == self.entity)
            .ok_or_else(|| format!("entity: no blueprint {}", self.entity))?;
        t.field(&self.actor)
            .filter(|f| f.ty == FieldType::Uuid)
            .ok_or_else(|| format!("actor: {} is no uuid field of {}", self.actor, self.entity))?;
        // Every field the kernel fills is one a create of the record may set, and is filled once per type.
        let creatable = |f: &str| {
            t.create
                .as_ref()
                .and_then(|c| c.fields.as_ref())
                .is_none_or(|l| l.iter().any(|x| x == f))
        };
        let field = |f: &str| {
            t.field(f)
                .filter(|_| creatable(f))
                .ok_or_else(|| format!("{f} is not a create field of {}", self.entity))
        };
        let text = |f: &str, v: &String| {
            let x = field(f)?;
            if x.ty == FieldType::Text
                && (x.rules.options.is_empty() || x.rules.options.contains(v))
            {
                Ok(())
            } else {
                Err(format!("set {f}: {v} is not one of its text values"))
            }
        };
        for (to, from) in &self.fields {
            let target = field(to)?;
            let source = b
                .field(from)
                .ok_or_else(|| format!("fields {to}: {from} is no field of the request"))?;
            let listed = target.ty == FieldType::Json && target.rules.multiple;
            if source.ty != target.ty && !(listed && source.ty == FieldType::Text) {
                return Err(format!("fields {to}: {from} is not of its type"));
            }
        }
        for (f, v) in &self.set {
            text(f, v)?;
        }
        let common: Vec<&String> = self.fields.keys().chain(self.set.keys()).collect();
        let mut seen: BTreeSet<&String> = BTreeSet::new();
        if let Some(f) = common
            .iter()
            .find(|f| **f == &self.actor || !seen.insert(f))
        {
            return Err(format!("{f} is set twice"));
        }
        for (name, ty) in &self.types {
            if !by.rules.options.contains(name) {
                return Err(format!("types {name}: not an option of {}", self.by));
            }
            if ty.role.trim().is_empty() {
                return Err(format!("types {name}: a role"));
            }
            for (f, v) in &ty.set {
                if seen.contains(f) || f == &self.actor {
                    return Err(format!("types {name}: {f} is set twice"));
                }
                text(f, v)?;
            }
        }
        Ok(())
    }
}
