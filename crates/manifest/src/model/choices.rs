//! Choices of a command input that depend on the record (G66): the list of a declared `text_list` config key,
//! targeted by one dimension whose value is a field of the record (a session's delivery mode is its `mode`). The
//! pack sets one list per value (`targeted:` with `applies_when`), and a tenant may narrow them with its own value:
//! a tenant list keeps only what it names, never adds. The input's `options` stay the closed set and its labels.
use super::*;
use crate::targets::Dimension;

/// `choices:` of a text input with `options`. The kernel reads the list for the record's `by` value (the record
/// before the command) and refuses a value outside it with `field.not_an_option`, listing the allowed ones; the
/// entity metadata serves the list of each value of `by`, so a form offers only the record's one.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChoicesDecl {
    /// The config key holding the list: `text_list`, every `allowed` value an option of the input, targeted by
    /// `dimension`, set at the platform, pack or tenant level (never per org unit).
    pub setting: String,
    /// The dimension the record's `by` value names (one value at a time, so never the audience).
    pub dimension: String,
    /// A text field of the blueprint whose options are values of `dimension`, not internal (the refusal lists the
    /// choices, so it must not tell a hidden value).
    pub by: String,
}

impl ChoicesDecl {
    /// The dimension, once checked at load.
    pub fn dim(&self) -> Option<Dimension> {
        Dimension::parse(&self.dimension).filter(|d| *d != Dimension::Audience)
    }

    /// Checks the declaration against its blueprint, the registry and the targeting vocabulary; the message names
    /// what is wrong.
    pub fn check(&self, m: &Manifest, b: &Blueprint, input: &InputDecl) -> Result<(), String> {
        if input.ty != FieldType::Text || input.options.is_empty() {
            return Err("choices need a text input with options".into());
        }
        let dim = self.dim().ok_or_else(|| {
            format!(
                "choices: {} is not a single-valued dimension",
                self.dimension
            )
        })?;
        let by = b
            .field(&self.by)
            .ok_or_else(|| format!("choices: unknown field {}", self.by))?;
        if by.ty != FieldType::Text || by.rules.options.is_empty() || by.rules.multiple {
            return Err(format!(
                "choices: {} is not a text field with options",
                self.by
            ));
        }
        if b.access
            .as_ref()
            .is_some_and(|a| a.internal.contains(&self.by))
        {
            return Err(format!("choices: {} is internal", self.by));
        }
        let values = m.targets.values.get(&dim);
        if let Some(o) = by
            .rules
            .options
            .iter()
            .find(|o| !values.is_some_and(|v| v.contains(*o)))
        {
            return Err(format!(
                "choices: {} value {o} is not a value of {}",
                self.by, self.dimension
            ));
        }
        let key = &self.setting;
        let d = m
            .key(key)
            .ok_or_else(|| format!("choices: undeclared key {key}"))?;
        if d.ty != KeyType::TextList {
            return Err(format!("choices: {key} is not a text_list key"));
        }
        if d.scopes.contains(&Scope::OrgUnit) {
            return Err(format!("choices: {key} cannot be set per org unit"));
        }
        if !d.targets.contains(&self.dimension) {
            return Err(format!(
                "choices: {key} is not targeted by {}",
                self.dimension
            ));
        }
        if d.allowed.is_empty() || d.allowed.iter().any(|a| !input.options.contains(a)) {
            return Err(format!(
                "choices: {key} must allow only options of the input"
            ));
        }
        Ok(())
    }
}
