//! Messaging declarations: notify steps, templates and variants (`messaging.yaml`), blueprint timers.
use super::*;

/// One flow step that sends a message. Its key in the outbox is `(flow, step, recipient, channel, record,
/// occurrence)`, so a replay sends nothing new (GM2).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Notify {
    /// Step id, unique within the timer (the outbox step is `<timer>.<id>`).
    pub id: String,
    /// Uuid field holding the recipient Party: the short form of one `field` set. A step has `to` or `recipients`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// The people the step reaches, each once whatever number of sets name them (automations only).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        with = "serde_yaml_ng::with::singleton_map_recursive"
    )]
    pub recipients: Vec<RecipientSet>,
    /// Sends to the address this text field (`format: email`) of the step's own record holds, not to a contact point of
    /// the one person it names: someone invited has none yet. Read when the message is sent, never stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// The states its record must still be in when the message is sent; elsewhere it is refused, as an invitation
    /// withdrawn, or a session cancelled, while its message waited for the morning. Empty asks for none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub while_in: Vec<String>,
    /// The timestamp of its record until which the message is still sent; empty on the record, it always is. An
    /// invitation that ran out while its message waited is refused, and so is a message that tells this very time when
    /// the record has another one now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    /// Leaves out the person whose act caused the message (an automation on a record event only).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub except_actor: bool,
    /// Each person gets it once for the record, however often the automation runs on it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub once: bool,
    /// Leaves out whoever a row of one of these names: they already did what the message asks (automations only). The
    /// run and its trail are the same whether or not somebody is left out, so a record's history tells nobody.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unless: Vec<AlreadyDone>,
    /// What must be true of the rows around its record, when the message is queued and again when it is sent: a reminder
    /// to join is not sent once the person has joined, however long it waited.
    #[serde(default, skip_serializing_if = "Still::is_empty")]
    pub still: Still,
    /// Leaves out whoever turned this message off in their own settings record: a row of `entity` whose `party` names
    /// them and whose bool `field` is false (with no row, the field's default). Read when the message is queued
    /// (automations only); like `unless`, the run and its trail are the same either way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub honours: Option<Honours>,
    /// Whose address replies go to (one person: a `field` or `through`), found when the message is sent.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "serde_yaml_ng::with::singleton_map_recursive"
    )]
    pub reply_to: Option<RecipientSet>,
    /// The page of the app the step's link opens at its record; fills the template's one `link` variable. A staff
    /// copy is a step of its own, so it has its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<AppLink>,
    pub channel: String,
    /// The channels it goes out on beside `channel`, each a message of its own. An agency changes each one apart
    /// (`messaging.channels`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    /// Those of its channels it goes out on only once an agency asks (`messaging.channels`): a copy for staff, an email
    /// beside the message in the app.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub offered: Vec<String>,
    /// A template declared in `messaging.yaml` (one key, variants by `applies_when`).
    pub template: String,
    /// Contact purpose a contact point must carry (declared in `messaging.yaml`).
    pub purpose: String,
    #[serde(default)]
    pub fallback: Fallback,
    /// Template variables and the record fields they come from; in an automation also a field of a parent of the record,
    /// `<relation>.<field>`. Types are the fields' types; they must equal the template's declared variables (publish
    /// check, GM6).
    #[serde(default)]
    pub payload: BTreeMap<String, String>,
    /// Text variables that show a person's name, each with the label of the step's record that holds it: read as the
    /// person who gets the message, when it is sent or shown, and never stored.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, String>,
    /// Text variables that hold a setting of the agency (a `text` key with a `format`), read when the message is sent or
    /// shown. While one is empty the message is not sent.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, String>,
}

/// One set of people a message step reaches, worked out from its record when the message is queued. The pack names
/// the entities, fields and roles; the kernel knows none of them.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RecipientSet {
    /// The Party in this uuid field of the record.
    Field(String),
    /// The Parties of the rows that reference the record (a session's participants).
    Related(RelatedSet),
    /// The members holding one of these roles over an org unit of the record.
    Staff(StaffSet),
    /// Every guardian of the Party in this uuid field, whether or not the Party can be reached.
    GuardiansOf(String),
    /// Every guardian of a Party, or the Party themself when nobody is their guardian (an adult).
    FamilyOf(FamilySet),
    /// The Party in a field of the record this one references (a session's pair and its referent).
    Through(ThroughSet),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FamilySet {
    /// The record's uuid field holding the Party.
    pub party: String,
    /// Leaves out whoever these uuid fields of the record name: another message tells them. Someone whose only guardian
    /// is left out still has one, so is not written to instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub except: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RelatedSet {
    pub entity: String,
    /// Its field that references the step's record.
    pub by: String,
    /// Its uuid field holding the Party.
    pub party: String,
    /// Text fields and the values a row must hold (`{ role: [learner] }`); empty takes every row.
    #[serde(default, rename = "where", skip_serializing_if = "BTreeMap::is_empty")]
    pub where_in: BTreeMap<String, Vec<String>>,
    /// Leaves out whoever these uuid fields of the step's own record name: another message tells them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub except: Vec<String>,
    /// Keeps only the Parties whose own record says so (the volunteers among a session's participants).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<PersonIs>,
}

/// What a Party's own record must hold: one row whose `by` names them and that holds every listed field's value.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PersonIs {
    pub entity: String,
    /// Its uuid field naming the Party.
    pub by: String,
    /// Fields with options (one value, or a list that holds one of these) and the values wanted.
    #[serde(rename = "where")]
    pub where_in: BTreeMap<String, Vec<String>>,
}

/// Rows a message depends on: at least one of each of `some`, none of any of `none`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Still {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub some: Vec<RowIs>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub none: Vec<RowIs>,
}

impl Still {
    pub fn is_empty(&self) -> bool {
        self.some.is_empty() && self.none.is_empty()
    }
}

/// The rows of `entity` whose `by` references the step's record and that hold all of `where`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RowIs {
    pub entity: String,
    pub by: String,
    /// Its uuid field that must name the person the message is for (whoever else is reached in their place). It may be
    /// internal: each person is only told, or not, of their own part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub party: Option<String>,
    #[serde(rename = "where")]
    pub where_is: BTreeMap<String, Holds>,
}

/// What a field of a row holds: one of these values, or a value at all (`{ set: true }`), or none (`{ set: false }`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Holds {
    OneOf(Vec<String>),
    Set(IsSet),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct IsSet {
    pub set: bool,
}

/// Rows that say a Party did what a message asks: those of `entity` whose `by` references the step's record and that hold
/// every listed value, for the Party their `party` names (a section handed in, for its author).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AlreadyDone {
    pub entity: String,
    pub by: String,
    /// Its uuid field naming the Party. It may be internal: each person is only told, or not, of their own part. Without
    /// it one such row leaves everyone out: nobody can do what the message asks any more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub party: Option<String>,
    /// Text fields and the values a row must hold.
    #[serde(rename = "where")]
    pub where_in: BTreeMap<String, Vec<String>>,
}

/// A person's own choice about a kind of message (`Notify::honours`): the bool `field` of their row of `entity`, the one
/// whose uuid `party` names them.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Honours {
    pub entity: String,
    pub party: String,
    pub field: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StaffSet {
    /// The roles, or `roles_key`: one of the two.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<String>,
    /// The agency's setting (a `text_list` of roles) that lists them, read when the step reaches people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles_key: Option<String>,
    /// The record's field that references an org unit. Empty on a record: nobody.
    pub at: String,
    /// Leaves out whoever these uuid fields of the step's own record name (the author of a report among the staff told
    /// of it), whoever acted. A field may be internal, for one who knows already: only they could notice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub except: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ThroughSet {
    /// The record's field that references the other record (its entity is the field's `ref`).
    pub on: String,
    /// The other record's uuid field holding the Party.
    pub field: String,
}

/// A page of the app and the argument that names the record: `<messaging.app_url>#/<page>?<arg>=<record id>`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AppLink {
    pub page: String,
    #[serde(default = "record_arg")]
    pub arg: String,
    /// The argument that names the agency, for a reader who is signed out: `&<agency>=<tenant id>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agency: Option<String>,
    /// More arguments and the `int` fields of the record they show, read when the message is sent (only on a step with
    /// an `address`, whose record is read then and whose message no inbox shows).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, String>,
}

fn record_arg() -> String {
    "id".into()
}

/// Type of a template variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VarType {
    Text,
    Int,
    Bool,
    Time,
    Date,
    Uuid,
    /// The step's `link`, written when the message is sent; no payload gives it.
    Link,
}

impl VarType {
    /// The type of a variable read from a field of this type.
    pub fn of(field: FieldType) -> Option<Self> {
        use VarType::*;
        [Text, Int, Bool, Time, Date, Uuid]
            .into_iter()
            .find(|v| v.field_type() == Some(field))
    }

    /// The field type a variable of this type is read from; `None` for a link, which no field holds.
    pub fn field_type(self) -> Option<FieldType> {
        Some(match self {
            VarType::Link => return None,
            VarType::Text => FieldType::Text,
            VarType::Int => FieldType::Int,
            VarType::Bool => FieldType::Bool,
            VarType::Time => FieldType::Timestamp,
            VarType::Date => FieldType::Date,
            VarType::Uuid => FieldType::Uuid,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    pub id: String,
    #[serde(default)]
    pub applies_when: AppliesWhen,
    /// Label key of the text; its `{placeholders}` must be declared variables.
    pub text: String,
}

/// One template: one key, typed variables, variants chosen by `applies_when` (never one key per mode).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateDecl {
    pub key: String,
    /// Label key of its name, as staff read it in the list of messages (its `key` without one).
    #[serde(default)]
    pub label: Option<String>,
    /// Always sent: no agency can switch it off (one people cannot do without, as the sign-up code).
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub variables: BTreeMap<String, VarType>,
    /// The variables without which the message is of no use, such as a code to type in: an agency's own text shows
    /// each of them.
    #[serde(default)]
    pub shows: Vec<String>,
    /// The most specific variant whose `applies_when` holds wins (`crate::targets`); exactly one has no condition
    /// (the default); equally specific variants that could both hold are refused at load.
    pub variants: Vec<Variant>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessagingFile {
    #[serde(default)]
    pub format: String,
    /// Channels flow steps and contact points may name.
    #[serde(default)]
    pub channels: Vec<String>,
    /// Contact purposes (a contact point carries some; a step names one).
    #[serde(default)]
    pub purposes: Vec<String>,
    #[serde(default)]
    pub templates: Vec<TemplateDecl>,
    /// By entity, the people its messages go to, by name: what an entry of `messaging.d` calls `to: [family]`.
    #[serde(default, with = "serde_yaml_ng::with::singleton_map_recursive")]
    pub audiences: BTreeMap<String, BTreeMap<String, Vec<RecipientSet>>>,
    /// Where a Party's language is kept (x-locale-per-person): the record of `entity` whose `party` field holds the
    /// Party, its `field` a BCP-47 tag. A message is sent in the reached Party's language; none (no source, no
    /// record, an empty or malformed value) reads the pack's default language.
    #[serde(default)]
    pub recipient_locale: Option<RecipientLocale>,
    /// Where a Party's own time zone is kept (k-reader-time-zone): the record of `entity` whose `party` field holds
    /// the Party, its `field` an IANA zone (`America/New_York`). A message's instants then also read the reached
    /// Party's wall time where it differs from the agency's; none (no source, no record, an empty or unknown zone)
    /// gives the agency's time only.
    #[serde(default)]
    pub recipient_time_zone: Option<RecipientLocale>,
    /// Who the steps' `names` name.
    #[serde(default)]
    pub person_names: Option<PersonNames>,
}

/// The people messages name (`messaging.yaml` `person_names`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonNames {
    /// The entity whose display is a person's name.
    pub entity: String,
    /// Label key of the word said for someone the reader may not see named, or with no record.
    pub unknown: String,
}

/// The record field holding a Party's own value: their language (`messaging.yaml` `recipient_locale`) or their time
/// zone (`recipient_time_zone`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipientLocale {
    /// A declared entity.
    pub entity: String,
    /// Its uuid field holding the Party (the user id people hold in memberships and records).
    pub party: String,
    /// Its text field holding the value (a BCP-47 language, `fr-CA`; an IANA zone, `Europe/Paris`).
    pub field: String,
}

/// A step that sends, with where it is declared: a blueprint timer (`flow` = the entity, `step` =
/// `<timer>.<notify>`) or an automation version (`flow` = `automation.<id>`, `step` = `v<version>.<notify>`).
#[derive(Debug, Clone)]
pub struct FlowStep<'a> {
    /// The blueprint whose fields the payload reads.
    pub blueprint: &'a Blueprint,
    pub flow: String,
    pub step: String,
    pub notify: &'a Notify,
}

impl FlowStep<'_> {
    pub fn flow(&self) -> &str {
        &self.flow
    }
    pub fn step(&self) -> String {
        self.step.clone()
    }
    /// Payload variables with their types (from the fields of the blueprint, or of the parent they name).
    pub fn payload_types(&self, m: &Manifest) -> BTreeMap<String, FieldType> {
        let field = |source: &str| match source.split_once('.') {
            None => Some(self.blueprint.field(source)?.ty),
            Some((name, field)) => match self.blueprint.relations.get(name) {
                Some(parent) => Some(m.blueprint(&parent.entity)?.field(field)?.ty),
                None => (source == ERASE_DUE).then_some(FieldType::Timestamp),
            },
        };
        let payload = self.notify.payload.iter();
        payload
            .filter_map(|(v, f)| Some((v.clone(), field(f)?)))
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimerDecl {
    pub id: String,
    pub field: String,
    /// Declared config key giving minutes after `field`.
    pub offset_key: Option<String>,
    /// Only while this `text_list` key lists this value.
    pub listed: Option<Listed>,
    pub when: String,
    pub notify: Vec<Notify>,
}
