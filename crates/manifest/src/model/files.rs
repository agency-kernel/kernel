//! The manifest as loaded, and the pack's top-level file formats (`pack.yaml`, registry, reasons, overlays, schemas).
use super::*;

pub type Json = serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub pack: String,
    pub pack_label: String,
    /// In `pack.yaml` order (migration order).
    pub blueprints: Vec<Blueprint>,
    pub registry: Vec<KeyDecl>,
    /// How a console shows each registry key (`config-registry.ui.yaml`, ADR 029); checked against `registry`.
    pub registry_ui: Option<crate::registry_ui::RegistryUi>,
    /// Pack overlay values (ADR 011), validated against the registry.
    pub pack_config: BTreeMap<String, Json>,
    pub reasons: Vec<ReasonDecl>,
    /// The closed list of connection kinds (`packs/core/connections.yaml`, ADR 037); empty without the file.
    pub connection_kinds: Vec<crate::ConnectionKind>,
    /// The closed list of AI features (`packs/core/ai-features.yaml`); empty without the file.
    pub ai_features: Vec<crate::AiFeature>,
    /// English labels by i18n key (core and pack): the reference language (`i18n`).
    pub labels: BTreeMap<String, String>,
    /// Other languages' labels by BCP-47 tag, then key (`i18n/<lang>.yaml`); a missing key reads English.
    pub translations: BTreeMap<String, BTreeMap<String, String>>,
    /// The pack's default Cedar policies.
    pub policies: String,
    /// What an agency may give away on top of them (`access/offers.d/*.yaml`).
    pub offers: Vec<crate::grants::Offer>,
    /// Declared shapes of `json` fields (`packs/<pack>/schemas.yaml`), by name (H9).
    pub schemas: BTreeMap<String, JsonSchema>,
    /// Channels, contact purposes and templates (`messaging.yaml`).
    pub messaging: MessagingFile,
    /// Module manifests (`modules/<id>.yaml`), in `pack.yaml` order. A tenant's enabled set is the value of a
    /// `module_set` config key; blueprints no module provides are platform contracts, always on.
    pub modules: Vec<Module>,
    /// Words a tenant may rename in its glossary (`pack.yaml` `terms`, ADR 030 decision 10), each with its pack text
    /// `term.<id>.one` and `term.<id>.other` per language.
    pub terms: Vec<String>,
    /// Declared automations and the system principals they run as (`automations.yaml`).
    pub automations: AutomationsFile,
    /// The closed targeting vocabulary's values (`targets.yaml`, ADR 011, H10).
    pub targets: Vocabulary,
    /// Pack values that apply only under a condition (`config.yaml` `targeted:`).
    pub targeted_config: Vec<TargetedValue>,
    /// Routes, pages and overlays (`ui/`).
    pub ui: Ui,
    /// The pack's look (`ui/theme.yaml`): values for core design tokens, under the agency's own colours.
    pub theme: crate::theme::Theme,
    /// Matchers (`matching.yaml`, ADR 022).
    pub matching: MatchingFile,
    /// The pack's measures (`metrics.yaml`, ADR 025).
    pub metrics: Vec<MetricDecl>,
    /// Onboarding journeys (`onboarding.yaml`, ADR 032).
    pub onboarding: OnboardingFile,
    /// Popups (`popups.yaml`, ADR 036).
    pub popups: crate::popups::PopupsFile,
    /// What may leave for an outside CRM (`crm.yaml`, ADR 041).
    pub crm: crate::CrmPeople,
    /// Who may be enrolled on an outside training platform (`training.yaml`, ADR 044).
    pub training: crate::TrainingPeople,
    /// Whose class opens the learning content (`content.yaml`, ADR 043).
    pub content: Option<crate::ContentFile>,
    /// The sessions people can take into a calendar of their own (`calendar.yaml`, ADR 049).
    pub calendar: Option<crate::CalendarFile>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SchemasFile {
    #[allow(dead_code)]
    pub format: String,
    pub schemas: BTreeMap<String, JsonSchema>,
}

/// The shape of a structured value (H9: no untyped JSON for business data). A closed vocabulary: scalar kinds, a
/// list of one shape, or an object whose properties are declared (others refused unless `additional` names a shape).
/// A shape name that is not a scalar kind refers to another declared schema.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum JsonSchema {
    List {
        items: String,
    },
    Object {
        #[serde(default)]
        properties: BTreeMap<String, String>,
        /// Properties that may be absent.
        #[serde(default)]
        optional: Vec<String>,
        /// Shape of undeclared properties (a map); absent: undeclared properties are refused.
        #[serde(default)]
        additional: Option<String>,
    },
    /// A text per language: canonical BCP-47 tag to a text of 1 to `max_len` characters.
    Languages {
        max_len: u16,
    },
}

/// Scalar kinds a schema may name.
pub const JSON_SCALARS: [&str; 6] = ["uuid", "text", "int", "bool", "date", "timestamp"];

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PackFile {
    #[allow(dead_code)]
    pub format: String,
    pub id: String,
    pub label: String,
    pub blueprints: Vec<String>,
    #[serde(default)]
    pub modules: Vec<String>,
    #[serde(default)]
    pub terms: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RegistryFile {
    #[allow(dead_code)]
    pub format: String,
    pub keys: Vec<KeyDecl>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReasonsFile {
    #[allow(dead_code)]
    pub format: String,
    pub reasons: Vec<ReasonDecl>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OverlayFile {
    #[allow(dead_code)]
    pub format: String,
    #[allow(dead_code)]
    pub level: String,
    pub values: BTreeMap<String, Json>,
    #[serde(default)]
    pub targeted: Vec<TargetedValue>,
}
