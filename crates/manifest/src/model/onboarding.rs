//! Onboarding declarations (ADR 032, `packs/<pack>/onboarding.yaml`): the journeys a person goes through, one per
//! audience, with their ordered steps and the dossier status derived from them. The onboarding module
//! (`mod-onboarding`) reads these and names no entity, field or state of the pack itself.
use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct OnboardingFile {
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub journeys: Vec<JourneyDecl>,
}

/// One audience's journey: the first journey whose `when` holds for a person is theirs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JourneyDecl {
    pub id: String,
    pub label: String,
    /// The person's entity (the subject record every step is recorded on).
    pub subject: String,
    /// The subject's uuid field naming the user the person is: the caller is the subject when it is theirs.
    pub actor: String,
    /// CEL over `record` (the subject): who the journey is for.
    pub when: String,
    /// In order: a step is locked until the steps in its `after` are done.
    pub steps: Vec<StepDecl>,
    /// The dossier status: the first rule that holds, CEL over `steps` (step id to done) and `record`. The order is
    /// the precedence; the last rule must be `true`, so every dossier has exactly one status.
    pub status: Vec<DossierRule>,
}

/// One step: done when its date field on the subject is set.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepDecl {
    pub id: String,
    pub label: String,
    /// The subject's nullable date field that records the day the step was done.
    pub done: String,
    /// Steps declared before this one that must be done first.
    #[serde(default)]
    pub after: Vec<String>,
    /// Who does it: the person themself (`subject`), someone else the kernel lets edit the subject (`staff`), or
    /// both. An acceptance is the person's own (`subject` only).
    pub by: Vec<StepBy>,
    pub kind: StepKind,
    /// The subject fields a `form` step writes, checked by the subject blueprint's own rules.
    #[serde(default)]
    pub fields: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepBy {
    Subject,
    Staff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    /// The listed subject fields.
    Form,
    /// Nothing but the date: rules, a charter.
    Accept,
    /// A meeting the person attended (an information or welcome meeting).
    Meeting,
    /// A staff check of the dossier: nothing but the date, by staff only.
    Review,
    /// Ranked wishes stored on the subject (an in-person tutor's schools).
    Wishes,
    /// A second contact checked by a code (the identity lane's sign-up); declared now, done once it lands.
    ContactCheck,
}

/// One dossier status and when it holds.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DossierRule {
    pub id: String,
    pub label: String,
    pub when: String,
}

impl OnboardingFile {
    pub fn journey(&self, id: &str) -> Option<&JourneyDecl> {
        self.journeys.iter().find(|j| j.id == id)
    }
}

impl JourneyDecl {
    pub fn step(&self, id: &str) -> Option<&StepDecl> {
        self.steps.iter().find(|s| s.id == id)
    }
}
