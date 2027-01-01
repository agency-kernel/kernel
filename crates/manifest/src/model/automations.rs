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
    /// What the `counted` triggers count.
    #[serde(default)]
    pub counting: Vec<Counting>,
}

/// The most records a counting reads on each side of now.
pub const COUNTED_AT_MOST: u32 = 60;

/// "Too often", told by the order records stand in: so many without a break, or among the last few that have begun.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Counting {
    pub id: String,
    /// What is counted.
    pub entity: String,
    /// The reference to the record it is counted for, which the alert is about. A record without it is never counted.
    pub of: String,
    /// Text values the record counted for has: for any other, a write plans nothing. The condition of the automation
    /// still says who is told; this spares the jobs that it would end.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub only_for: BTreeMap<String, Vec<String>>,
    /// The timestamp that orders them, those still to come included.
    pub order: String,
    /// Those counted: text fields with options or states, and the values of each. A field may be internal: the pack
    /// decides who is told of the count, and the alert names no record.
    pub counts: BTreeMap<String, Vec<String>>,
    /// Of those, the ones whose command was run by the person the record they are counted for names, read from the
    /// history: what anybody else did, staff who act for them included, is not counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_by: Option<RunBy>,
    /// Those that neither count nor end a run, among the ones not counted.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skips: BTreeMap<String, Vec<String>>,
    /// Values a record takes later without undoing what was counted, an archived one: there the history alone says
    /// whether the command of `run_by` was run, and by whom. Never run, it ends a run as before.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub put_away: BTreeMap<String, Vec<String>>,
    /// In order: when several are reached at once, the first is told and the others count as told.
    pub rules: Vec<CountRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RunBy {
    /// A command of the counted entity; the last time it was run counts.
    pub command: String,
    /// The uuid field of the record counted for that names who must have run it.
    pub field: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CountRule {
    pub id: String,
    /// An `int` key with a `min` of 0: how many. At 0 the rule is off.
    pub count: String,
    /// An `int` key with a `min` of 1: among how many of the last that have begun. Without it: how many in a row, whether
    /// they have begun or not. Fewer than `count` read as `count`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub among_last: Option<String>,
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

/// The payload source that is no field of the record: the day an asked erase begins (`erase_asked` only).
pub const ERASE_DUE: &str = "event.due_at";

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
    /// Someone asked to erase the person a record is about (ADR 048): once for each request, and not when it was called
    /// off before the job ran. The payload may read [`ERASE_DUE`].
    EraseAsked { entity: String },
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
    /// One of `rules` of the counting `by` is reached for a record of `entity`: once for each time it comes to that.
    Counted {
        entity: String,
        by: String,
        rules: Vec<String>,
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
            | Trigger::EraseAsked { entity }
            | Trigger::RelativeTime { entity, .. }
            | Trigger::Counted { entity, .. } => entity,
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
    /// What a tenant may change in this version (ADR 008 amendment of 22 Dec). Part of the fingerprint when
    /// declared; absent from it otherwise, so a version that declares nothing keeps its locked fingerprint.
    #[serde(default, skip_serializing_if = "TenantTuning::is_none")]
    pub tenant: TenantTuning,
}

/// The `tenant:` block of a version: nothing declared means nothing a tenant can change.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TenantTuning {
    /// A tenant may turn the flow off (`automations.off`). A flow the pack needs stays on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_turn_off: bool,
    /// A `relative_time` trigger: the range per unit a tenant's offset may take (`{ minutes: -120 }`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<OffsetRanges>,
    /// A `schedule` trigger: the local times a tenant's `at` may take, both ends included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<AtRange>,
    /// A `schedule` trigger: a tenant picks the weekdays (at least one).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub days: bool,
}

impl TenantTuning {
    pub fn is_none(&self) -> bool {
        *self == TenantTuning::default()
    }
    /// Whether any part of the timing is tenant-tunable.
    pub fn tunable(&self) -> bool {
        self.offset.is_some() || self.at.is_some() || self.days
    }
}

/// One flow's timing as a tenant sets it (`automations.timing`, type `flow_timing`): an `offset` for a
/// `relative_time` trigger, or `at` and `days` (either or both) for a `schedule` trigger.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TenantTiming {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<Offset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<Vec<Weekday>>,
}

impl TenantTiming {
    /// A `flow_timing` value, if `v` is one: flow id to timing, each well formed. An offset names exactly one
    /// unit and no setting (`before`, `after` are the pack's: a tenant moves a reminder by a number), `at` is `HH:MM`, `days` is at least one weekday without repeats, and an offset never goes with `at` or
    /// `days`. Whether the flow allows it is the kernel's check, against the live version.
    pub fn set_of(v: &serde_json::Value) -> Option<BTreeMap<String, TenantTiming>> {
        let map: BTreeMap<String, TenantTiming> = serde_json::from_value(v.clone()).ok()?;
        map.values()
            .all(|t| {
                let offset_ok = t
                    .offset
                    .as_ref()
                    .is_none_or(|o| o.key().is_none() && o.minutes.is_some() != o.days.is_some());
                let at_ok =
                    t.at.as_deref()
                        .is_none_or(|a| chrono::NaiveTime::parse_from_str(a, "%H:%M").is_ok());
                let days_ok = t.days.as_ref().is_none_or(|d| {
                    !d.is_empty()
                        && d.iter().collect::<std::collections::BTreeSet<_>>().len() == d.len()
                });
                let some = t.offset.is_some() || t.at.is_some() || t.days.is_some();
                let mixed = t.offset.is_some() && (t.at.is_some() || t.days.is_some());
                offset_ok && at_ok && days_ok && some && !mixed
            })
            .then_some(map)
    }
}

/// Inclusive bounds of one offset unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    pub min: i64,
    pub max: i64,
}

impl Bounds {
    pub fn holds(&self, v: i64) -> bool {
        self.min <= v && v <= self.max
    }
}

/// The units a tenant's offset may use, each with its range. A unit not listed is not open to tenants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OffsetRanges {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<Bounds>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<Bounds>,
}

impl OffsetRanges {
    /// Whether `o` (exactly one unit, no setting) is in the range of its unit. An offset that names a setting is
    /// outside every range: its number is not the one that would be used.
    pub fn holds(&self, o: &Offset) -> bool {
        if o.key().is_some() {
            return false;
        }
        match (o.minutes, o.days) {
            (Some(m), None) => self.minutes.is_some_and(|b| b.holds(m)),
            (None, Some(d)) => self.days.is_some_and(|b| b.holds(d)),
            _ => false,
        }
    }
}

/// Local times `HH:MM`, `from` not after `to`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AtRange {
    pub from: String,
    pub to: String,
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

#[cfg(test)]
mod tenant_offset_tests {
    use super::*;

    fn offset(v: serde_json::Value) -> Offset {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn a_tenant_offset_that_names_a_setting_is_no_timing_and_in_no_range() {
        let r = OffsetRanges {
            minutes: None,
            days: Some(Bounds { min: -3, max: -1 }),
        };
        assert!(r.holds(&offset(serde_json::json!({ "days": -2 }))));
        for named in [
            serde_json::json!({ "days": -2, "after": "command.replay_window_minutes" }),
            serde_json::json!({ "days": -2, "before": "no.such_key" }),
        ] {
            assert!(
                !r.holds(&offset(named.clone())),
                "AN OFFSET NAMING A SETTING WAS IN RANGE: {named}"
            );
            assert!(
                TenantTiming::set_of(
                    &serde_json::json!({ "session_reminder": { "offset": named } })
                )
                .is_none(),
                "A TENANT OFFSET NAMING A SETTING WAS A TIMING"
            );
        }
    }
}
