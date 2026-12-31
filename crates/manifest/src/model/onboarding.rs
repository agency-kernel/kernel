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
    /// The checks across records when a person hands in their profile (none: no such check).
    #[serde(default)]
    pub hand_in: Option<HandInDecl>,
}

/// Checks across records when a person hands in their profile (their `accept` step) and again when the staff approve
/// it (a `review` step), as rows may have changed in between; never on each save. The person offers at least as many
/// distinct weekly slots as they want pupils, and each slot lies inside one window of a programme they chose (when
/// they teach remotely) or inside the in-person hours (when they teach in person). The module reads these names; it
/// names no field, entity or setting of the pack itself.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandInDecl {
    /// The journeys whose `accept` and `review` steps check it.
    pub journeys: Vec<String>,
    /// The subject's nullable int field: the pupils wanted, so the fewest distinct slots (null: no check).
    pub wanted: String,
    /// The subject's json list of the programmes chosen (ids of the slot entity's `programme` field).
    pub programmes: String,
    pub modes: HandInModes,
    pub slots: HandInSlots,
    /// The in-person hours, two int settings; none: an in-person slot has no hours to keep.
    #[serde(default)]
    pub in_person_hours: Option<HandInHours>,
}

/// The subject's json list of the ways the person teaches, and the two values the check reads.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandInModes {
    pub field: String,
    pub remote: String,
    pub in_person: String,
}

/// The weekly windows: one entity holds the person's slots (`owner` is the person's actor) and the programmes'
/// windows (`programme` is set). It has the window shape: `kind`, `status`, `weekday` (null: every day),
/// `start_minute`, `end_minute`, `valid_until` and `time_zone` (null: the tenant's). A row counts when its `kind` is
/// `offered` (one of the field's options) and its `status` is `current` (a state of its lifecycle).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandInSlots {
    pub entity: String,
    pub owner: String,
    pub programme: String,
    pub offered: String,
    pub current: String,
}

/// The two int settings bounding an in-person slot, in minutes after local midnight.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandInHours {
    pub start: String,
    pub end: String,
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
    /// A `sign` step's signatures (ADR 050); only a `sign` step has one.
    #[serde(default)]
    pub sign: Option<SignDecl>,
}

/// Where a `sign` step keeps its signatures (ADR 050). Each signature is a new row of `entity`, of the signature shape
/// (`onboarding::SIGNATURE_SHAPE`), created by the module alone and never changed: the entity has no update fields
/// and no command. Signing again after a renewal adds a row; the earlier rows stay.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignDecl {
    pub entity: String,
    /// Its uuid field naming the subject record (a `ref` to the journey's subject).
    pub record: String,
    /// The declared int setting: the version of the commitments the person signs, written on the row.
    pub version: String,
    /// Signed in person: a place is required and image rights may be given. Otherwise the body has neither.
    #[serde(default)]
    pub in_person: bool,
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
    /// The person signs the commitments with their initials (ADR 050): a signature row, then the date.
    Sign,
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
