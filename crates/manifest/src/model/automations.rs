//! `automations.yaml`: system principals, triggers, actions and automation versions.
use super::*;

/// `automations.yaml`: system principals and automations (ADR 008 amendment, docs/automations.md). Automations
/// are config, never code: a closed trigger vocabulary, a CEL condition, and actions limited to the blueprint's
/// commands and declared message steps. Versions are immutable (the lock file pins each one's fingerprint);
/// several versions of one automation may be listed, the highest is live, older ones stay until their jobs drain.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutomationsFile {
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub principals: Vec<PrincipalDecl>,
    #[serde(default)]
    pub automations: Vec<AutomationDecl>,
}

/// A system principal an automation acts as. Its rights are the Cedar policies of the role `system_<id>`, and
/// nothing else: no user can hold a `system_` role.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PrincipalDecl {
    pub id: String,
    pub label: String,
}

/// Prefix of the roles of system principals (causes and declared principals). Users never hold one.
pub const SYSTEM_ROLE_PREFIX: &str = "system_";

impl PrincipalDecl {
    /// The Cedar role this principal acts with.
    pub fn role(&self) -> String {
        format!("{SYSTEM_ROLE_PREFIX}{}", self.id)
    }

    /// Its actor id: stable across processes, derived from its id, never a user's (a custom, version 8 uuid). The
    /// kernel's `automations::principal_actor` derives the same id (a server test holds the two equal).
    pub fn actor(&self) -> kernel_api::ActorId {
        let (hi, lo) = stable_hash(&format!("automation-principal:{}", self.id));
        let raw = uuid::Uuid::from_u64_pair(hi, lo);
        kernel_api::ActorId(uuid::Builder::from_custom_bytes(*raw.as_bytes()).into_uuid())
    }
}

impl Manifest {
    /// The request context of the declared principal `id` in `tenant`, for a module that must read as itself (a
    /// matcher's compatibility rules read internal person fields the caller may not see). `None` for an id the
    /// pack does not declare: a module never acts as an undeclared principal.
    pub fn principal_ctx(
        &self,
        tenant: kernel_api::TenantId,
        id: &str,
    ) -> Option<kernel_api::RequestCtx> {
        self.principal(id)
            .map(|p| kernel_api::RequestCtx::principal(tenant, p.actor()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl Weekday {
    pub fn chrono(self) -> chrono::Weekday {
        match self {
            Weekday::Mon => chrono::Weekday::Mon,
            Weekday::Tue => chrono::Weekday::Tue,
            Weekday::Wed => chrono::Weekday::Wed,
            Weekday::Thu => chrono::Weekday::Thu,
            Weekday::Fri => chrono::Weekday::Fri,
            Weekday::Sat => chrono::Weekday::Sat,
            Weekday::Sun => chrono::Weekday::Sun,
        }
    }
}

/// Offset from a record's time field: an exact duration (`minutes`) or calendar days in the tenant's zone
/// (`days`: same wall-clock time, so a day across a DST change is 23 or 25 hours), or what a setting of the agency
/// gives, `before` or `after` that time, in the key's unit (minutes, or calendar days, f-files). Exactly one is given.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Offset {
    pub minutes: Option<i64>,
    pub days: Option<i64>,
    /// An `int` key with a `min` of 0 or more, counting in minutes or days: that many before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// The same, after.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

impl Offset {
    /// The setting that gives it, if one does.
    pub fn key(&self) -> Option<&str> {
        self.before.as_deref().or(self.after.as_deref())
    }
}

/// The closed trigger vocabulary. Entities are blueprint entity names.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Trigger {
    /// A record of the entity was created.
    RecordCreated { entity: String },
    /// A record was updated (any field, or one of `fields`).
    RecordChanged {
        entity: String,
        #[serde(default)]
        fields: Vec<String>,
    },
    /// A record's lifecycle entered one of `states`.
    StateEntered { entity: String, states: Vec<String> },
    /// One of the blueprint `commands` ran on a record (whether or not its state changed): a move that keeps the
    /// state, a cancel. Other writes of the same fields (a series edit) do not trigger it.
    CommandRun {
        entity: String,
        commands: Vec<String>,
    },
    /// An instant relative to a time field of each record (kept current when the field changes).
    RelativeTime {
        entity: String,
        field: String,
        offset: Offset,
        /// Text fields fixed at creation and the values a record holds for it to be planned at all
        /// (`{ meeting_type: [welcome] }`): no job waits for the others.
        #[serde(default, rename = "where", skip_serializing_if = "BTreeMap::is_empty")]
        where_in: BTreeMap<String, Vec<String>>,
    },
    /// Wall-clock times in the tenant's zone (`tenant.time_zone`), on `days` (all days when empty); each firing
    /// runs the automation for every record of `for_each` the principal can see and `filter` selects (the
    /// condition then decides per record).
    Schedule {
        at: String,
        #[serde(default)]
        days: Vec<Weekday>,
        for_each: String,
        /// CEL over `record` and `now` (the firing's instant) in the subset that compiles to a list filter
        /// ([`crate::fanout`]): the fan-out reads only matching rows, and its cap counts only them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        filter: Option<String>,
        /// The agency's values the filter compares with, as `settings.<name>`: name to `int` key, read when the
        /// firing reads its records.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        settings: BTreeMap<String, String>,
    },
}

impl Trigger {
    /// The settings a schedule's filter reads, name to key.
    pub fn settings(&self) -> &BTreeMap<String, String> {
        static NONE: BTreeMap<String, String> = BTreeMap::new();
        match self {
            Trigger::Schedule { settings, .. } => settings,
            _ => &NONE,
        }
    }
    pub fn entity(&self) -> &str {
        match self {
            Trigger::RecordCreated { entity }
            | Trigger::RecordChanged { entity, .. }
            | Trigger::StateEntered { entity, .. }
            | Trigger::CommandRun { entity, .. }
            | Trigger::RelativeTime { entity, .. } => entity,
            Trigger::Schedule { for_each, .. } => for_each,
        }
    }
}

/// What an automation may do: a blueprint command on the record (through the kernel's one door) or a declared
/// message step (an outbox row, sent after commit).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Command(CommandAction),
    Notify(Box<Notify>),
}

/// A blueprint command an automation runs on the record, with the inputs it gives (`action_inputs`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CommandAction {
    pub name: String,
    /// Input name to value, read as the command's declared input type.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub inputs: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AutomationDecl {
    pub id: String,
    pub version: i64,
    pub label: String,
    /// A declared principal.
    pub run_as: String,
    #[serde(with = "serde_yaml_ng::with::singleton_map")]
    pub trigger: Trigger,
    /// CEL over `record` (its fields), `event` (`kind`, `from`, `to`, `at`, and `actor` for record events: who made
    /// the write) and `now`; absent = always.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    /// Only when there are too many like it over a period, and that was not told yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeated: Option<Repeated>,
    #[serde(with = "serde_yaml_ng::with::singleton_map_recursive")]
    pub actions: Vec<Action>,
    /// `shadow`: runs evaluate and record what they would do, and write and send nothing (ADR 008, GC3). Part of
    /// the version, so going live is a new version. A tenant or the platform can also shadow a live version
    /// (`automations.shadow`).
    #[serde(default, skip_serializing_if = "RunMode::is_live")]
    pub mode: RunMode,
    /// A duty, not a convenience (a sensitive file that must go in time): no `automations.paused` or
    /// `automations.shadow` may name it, and a run reads neither for it. Commands only: people may always refuse
    /// a message. It runs with its entity's module off too, and a schedule's firing reaches every record its filter
    /// selects, however many (`automations.fanout_max` cuts others).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub always_runs: bool,
    /// Its condition reads internal fields of its own record (ADR 004 field masks). Its runs are then in the record's
    /// history only for who may `view_internal` the record, its messages reach nobody else, and it runs no command.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub internal: bool,
    /// Settings of the tenant the condition reads as `settings.<name>`: a name to a declared key of type int, bool,
    /// text or text_list, read when the job runs.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, String>,
}

/// "Too often": the run goes on once the records that share something with its own, over the last `days`, are `count` or
/// more, and no run of this automation has acted for them within those days. A pair that goes on so is told of again a
/// period later, not at each one.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Repeated {
    /// The reference they share. A record without it is never counted.
    pub by: String,
    /// The timestamp they are placed in time by. A record without it is not counted.
    pub at: String,
    /// The records left out: those whose field holds a value the agency lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub except: Option<LeftOut>,
    /// An `int` key with a `min` of 0 or more: how many. At 0 the automation never runs.
    pub count: String,
    /// An `int` key with a `min` of 1 or more: over how many days.
    pub days: String,
}

/// See [`Repeated::except`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LeftOut {
    /// A text field, or a stored label.
    pub field: String,
    /// A `text_list` key.
    pub key: String,
}

/// How a version runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunMode {
    #[default]
    Live,
    Shadow,
}

impl RunMode {
    pub fn is_live(&self) -> bool {
        *self == RunMode::Live
    }
}

impl AutomationDecl {
    /// The outbox flow of its message steps.
    pub fn flow(&self) -> String {
        format!("automation.{}", self.id)
    }
    /// The outbox step of one of its message steps (versioned: a pinned run sends its own version's steps).
    pub fn step(&self, notify: &str) -> String {
        format!("v{}.{notify}", self.version)
    }
    /// Stable fingerprint of the definition (FNV-1a over its canonical JSON). A locked version keeps it.
    pub fn fingerprint(&self) -> String {
        let text = serde_json::to_string(self).unwrap_or_default();
        format!("{:016x}", stable_hash(&text).0)
    }
}

/// Two independent 64-bit FNV-1a hashes of a text: stable across processes and builds (unlike `std`'s hasher).
/// Not cryptographic: for fingerprints and stable ids derived from declared names.
pub fn stable_hash(text: &str) -> (u64, u64) {
    const PRIME: u64 = 0x0100_0000_01b3;
    const SEEDS: [u64; 2] = [0xcbf2_9ce4_8422_2325, 0x8422_2325_cbf2_9ce4];
    let h = |seed: u64| {
        text.bytes()
            .fold(seed, |x, b| (x ^ u64::from(b)).wrapping_mul(PRIME))
    };
    (h(SEEDS[0]), h(SEEDS[1]))
}
