//! Blueprints: fields, lifecycle, commands with inputs, guards and locks, relations, derived fields, access.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldType {
    Uuid,
    Text,
    Int,
    /// An exact decimal (x-decimal-field): `rules.scale` decimals, 18 digits in all, never a float.
    Decimal,
    Bool,
    Timestamp,
    Date,
    Json,
    /// One file of the record (ADR 031): the record holds its metadata (name, sniffed type, size, digest), the
    /// bytes live behind the `Files` port. Written only through that port (an upload), never by a record write.
    File,
}

/// What a `file` field takes (ADR 031): at most `max_mb` (which only lowers `files.max_bytes`) of one of `types`,
/// each told by the file's content, never by its name or the client's declared type.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileDecl {
    #[serde(default)]
    pub max_mb: Option<u32>,
    pub types: Vec<FileKind>,
    /// The blueprint's timestamp field the kernel sets to the time of each upload and empties with the file, so an
    /// automation can count from it. Nobody writes it.
    #[serde(default)]
    pub stamp: Option<String>,
    /// Written once (a signed copy): the first upload stays, and no later write replaces or deletes it, whoever asks
    /// (`file.written_once`); no command clears it. Only erasing the person (ADR 048) removes it.
    #[serde(default)]
    pub once: bool,
    /// The date the server reads in the file before the record exists, for the form to fill in (`/v1/file-dates`).
    #[serde(default)]
    pub reads: Option<FileReads>,
}

/// `file.reads`: the date a PDF gives soon after one of the words `after` goes to the field `into`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileReads {
    pub into: String,
    pub after: Vec<String>,
}

/// The file types a field may take: a closed kernel list with no active content (no SVG, HTML or script). `csv` and
/// `txt` are both UTF-8 text without NUL and cannot be told apart by content: a text file takes the field's text type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Pdf,
    Png,
    Jpeg,
    Webp,
    Csv,
    Txt,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: FieldType,
    #[serde(default)]
    pub nullable: bool,
    /// Column default: a JSON text for `json`, a literal for the other types, `now` for a timestamp set at insert.
    pub default: Option<serde_yaml_ng::Value>,
    /// Declared schema of a `json` field (required for `json`, refused for the other types).
    #[serde(default)]
    pub schema: Option<String>,
    pub label: String,
    /// Value rules the kernel checks on every write; clients read them to validate before sending.
    #[serde(default)]
    pub rules: FieldRules,
    /// Reference to a record of another entity (org units included: the pack's org-unit entity): on every write
    /// the kernel checks that the caller can see the target, else `field.ref_not_found` (404).
    #[serde(rename = "ref")]
    pub ref_to: Option<String>,
    /// A reference whose target the writer must be able to change, not only see (attaching a record to a group
    /// is a change of that group): else `field.ref_not_found` (404), the same answer as a target it cannot see.
    #[serde(default)]
    pub ref_edit: bool,
    /// A reference to a unit of the org tree that a create may also point at a unit where the writer holds a
    /// membership, though they may not open that unit's record: they know it from their own membership. The access
    /// policies still decide the create (a tutor adds a pupil at their own site). So may a `subject_only` command, which
    /// only the person runs on their own record; any other later write asks for the view.
    #[serde(default)]
    pub ref_member: bool,
    /// A reference into this record's branch of the org tree: the target's org-unit field must be this record's
    /// org-unit field or one of its ancestors (the org closure), checked whenever either side is written (create,
    /// update, command), else `field.ref_out_of_scope` (422). A series in a period of another branch would put rows
    /// under that period that its writers cannot see, so a guard or lock reading them would miss them.
    #[serde(default)]
    pub ref_covers: Option<RefCovers>,
    /// Fixed values the targets of a reference must hold (`{ kind: subject }`: reference items of one kind), for a
    /// list of references (`ref` on a json field with `rules: { multiple: true }`, G79): a target that does not is
    /// refused like one the caller cannot see (`field.ref_not_found`).
    #[serde(default)]
    pub ref_where: BTreeMap<String, String>,
    /// The types and size a `file` field takes (required for `file`, refused for the other types).
    #[serde(default)]
    pub file: Option<FileDecl>,
    /// Which targets of a reference (or of each item of a list) may be chosen, given the rest of the record (ADR 035).
    #[serde(default)]
    pub source: Option<crate::sources::SourceDecl>,
}

/// `ref_covers`: `target` names the target's org-unit field, `unit` this record's (each an access attribute with
/// the org closure, checked at load).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefCovers {
    pub target: String,
    pub unit: String,
}

impl Field {
    /// The target of a single reference (a uuid field with `ref`).
    pub fn single_ref(&self) -> Option<&str> {
        if self.ty == FieldType::Json {
            None
        } else {
            self.ref_to.as_deref()
        }
    }

    /// The target of a list of references (G79): a json field with `ref` and `rules: { multiple: true }`, holding a
    /// list of ids. On every write each id is checked as a single reference is (the caller sees the target and it
    /// holds `ref_where`, else `field.ref_not_found`), and an id is listed once (`field.repeated_option`).
    pub fn ref_list(&self) -> Option<&str> {
        if self.ty == FieldType::Json && self.rules.multiple {
            self.ref_to.as_deref()
        } else {
            None
        }
    }

    /// Set at insert from its default and never written by callers (`timestamp` with `default: now`). The kernel
    /// stamps it with the request's clock (the tenant's test-clock shift included), as a command's `set: now`.
    pub fn kernel_owned(&self) -> bool {
        self.ty == FieldType::Timestamp
            && matches!(&self.default, Some(serde_yaml_ng::Value::String(s)) if s == "now")
    }
}

/// Generic value rules of a field (back-office test). Each failure is a reason code with the field as parameter.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FieldRules {
    /// Minimum length in characters (text).
    pub min_len: Option<u32>,
    /// Maximum length in characters (text).
    pub max_len: Option<u32>,
    /// Closed list of values (text; with `multiple`, a json list of them). Labels are
    /// `option.<entity>.<field>.<value>`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// A named format from the core list (`FORMATS`).
    pub format: Option<String>,
    /// The spaces around a text are not kept: a write stores it without them, before its other rules are checked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trim: bool,
    /// Smallest value (int).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    /// Largest value (int).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
    /// A decimal's number of decimals, 0 to 6 (required on `decimal`, refused elsewhere). Its `min` and `max` are in
    /// whole units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<u8>,
    /// Several values (a json field with `options`): a list of distinct options, any number of them (a multi-select).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub multiple: bool,
    /// The most values a `multiple` field holds, options or references. No least: a list is written as it is filled,
    /// and what must hold a value says so (`requires`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_count: Option<u32>,
    /// Known values with a display label (`option.<entity>.<field>.<value>`), served like options to show names, but
    /// NOT a closed list: no write refusal, no database check (G106: a membership's role is tenant data, ADR 004).
    /// Text only, never with `options`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub value_labels: Vec<String>,
}

/// What a generic list may search, filter and sort on. Anything else is refused at the edge.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListDecl {
    /// Text fields a free-text search matches (case-insensitive substring). `<set>.<field>`: a field that the entity of
    /// a `related` set searches itself, on the rows of the set the reader may view (an event by who takes part).
    #[serde(default)]
    pub search: Vec<String>,
    #[serde(default)]
    pub filter: Vec<String>,
    #[serde(default)]
    pub sort: Vec<String>,
    pub default_sort: Option<String>,
    /// Who a row is meant for (G108), read by a list asked for the reader's own (`audience=me`): rows whose `roles`
    /// (a multi-select of role names) is empty or holds one of the reader's roles, and, with a mode asked, whose
    /// `mode` (a closed list) is empty or that mode. Presentation, not access: every row stays readable as before.
    #[serde(default)]
    pub audience: Option<AudienceDecl>,
    /// What a measure may sum, average or take the median of (`metrics.yaml`): number fields, or the time between two
    /// dates or two instants of the record.
    #[serde(default)]
    pub measure: Vec<MeasureField>,
    /// Child rows a list filters by (G-PCW-18): a term `{ "field": <name>, "op": "exists", "where": <filter> }` keeps
    /// the rows with at least one such child the reader may view that matches `where`. See [`RelatedDecl`].
    #[serde(default)]
    pub related: Vec<RelatedDecl>,
}

/// Child rows a list may ask about (G-PCW-18: tutors by an availability slot): the rows of `entity` whose `by` holds
/// this record's `on` (its id by default), only those whose fields hold one of the `where` values, read under the
/// reader's own view of `entity` (a child row they may not view never makes a row match). A filter's conditions on
/// them name only `fields`: filterable fields of `entity`, never internal, never a reference (checked at load).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelatedDecl {
    pub name: String,
    pub entity: String,
    pub by: String,
    #[serde(default)]
    pub on: Option<String>,
    #[serde(default, rename = "where")]
    pub where_in: BTreeMap<String, Vec<String>>,
    pub fields: Vec<String>,
}

/// The fields a list narrows by for the reader (G108). Both filterable, at least one set.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudienceDecl {
    #[serde(default)]
    pub roles: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexDecl {
    pub name: String,
    /// Column names, computed ones included (`fold(name)`: unique whatever the case), optionally followed by ` DESC`. The first must be `tenant_id` (ADR 003).
    pub columns: Vec<String>,
    #[serde(default)]
    pub unique: bool,
    /// A partial index over the rows whose fields equal these literals (`where: { is_current: true, kind:
    /// school_year }`): bool fields, or text fields with options. Unique ones only, with `refused`.
    #[serde(default, rename = "where")]
    pub where_eq: BTreeMap<String, String>,
    /// The reason (409) a write that breaks a partial unique index answers: the rule the pack checks first can race
    /// (two writers both pass it), so the database's refusal must give the same answer.
    #[serde(default)]
    pub refused: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateDecl {
    pub id: String,
    pub label: String,
}

/// A cause that may trigger a transition (ADR 018).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CauseName {
    User,
    Timer,
    Webhook,
    Flow,
}

impl CauseName {
    /// Every cause (the built-in principals' names).
    pub const ALL: [CauseName; 4] = [
        CauseName::User,
        CauseName::Timer,
        CauseName::Webhook,
        CauseName::Flow,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            CauseName::User => "user",
            CauseName::Timer => "timer",
            CauseName::Webhook => "webhook",
            CauseName::Flow => "flow",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transition {
    pub from: String,
    pub to: String,
    pub by: Vec<CauseName>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lifecycle {
    pub field: String,
    pub initial: String,
    pub states: Vec<StateDecl>,
    pub transitions: Vec<Transition>,
    /// States in which the record's fields cannot be updated (409 `lifecycle.read_only`); only commands
    /// declared `from` such a state still run (for example a reactivation).
    #[serde(default)]
    pub read_only: Vec<String>,
}

impl Lifecycle {
    pub fn has_state(&self, s: &str) -> bool {
        self.states.iter().any(|x| x.id == s)
    }
    pub fn allows(&self, from: &str, to: &str, cause: CauseName) -> bool {
        self.transitions
            .iter()
            .any(|t| t.from == from && t.to == to && t.by.contains(&cause))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandDecl {
    pub label: String,
    /// The states it runs from and the state it moves to. Both absent: a command that moves no state and writes
    /// only its `fields` and `set`, allowed only `module_only` on a blueprint without a lifecycle (a module's own
    /// step, for example a date it stamps).
    #[serde(default)]
    pub from: Vec<String>,
    #[serde(default)]
    pub to: Option<String>,
    pub by: Vec<CauseName>,
    /// Only the subject may run it, never someone acting on their behalf (ADR 004).
    #[serde(default)]
    pub subject_only: bool,
    /// A `text_list` key: only a person holding one of the roles it lists runs the command, on the records the policies
    /// let that role edit (403 otherwise). It narrows; it never lets anyone reach more than the policies do.
    pub roles_key: Option<String>,
    /// Field holding the person the command is about (for `subject_only`). It cannot change after create.
    pub subject_field: Option<String>,
    /// Reason code when the record's state does not allow the command (409); default
    /// `lifecycle.transition_not_allowed`.
    pub refused: Option<String>,
    /// What the caller gives with the command (a reason, a detail). Anything else is refused
    /// (`command.input_unknown`); the values are kept in the trail entry of the command.
    #[serde(default)]
    pub inputs: Vec<InputDecl>,
    /// When an input is asked and must be given (ADR 033, [`crate::form_rules_inputs`]).
    #[serde(default)]
    pub form_rules: Vec<crate::form_rules::FormRule>,
    /// Fields that must hold a value when the command runs (not null, not an empty text, not an empty list), on the
    /// record with the caller's fields: one `command.field_required` (409) per missing field, in one answer, before
    /// the guards.
    #[serde(default)]
    pub requires: Vec<String>,
    /// Fields required besides `requires` when the record holds one of the listed values (each entry's `when`
    /// names fields with declared values, all of which must match; `null` matches no value): one form for each
    /// kind of record, for example an in-person and a remote report. Refused the same way as `requires`.
    #[serde(default)]
    pub requires_when: Vec<RequiresWhen>,
    /// `{ field: other }`: `other`, when it holds a value, answers for `field` wherever this command requires it.
    #[serde(default)]
    pub given_by: BTreeMap<String, String>,
    /// Predicates that must hold before anything is written (409 with the guard's reason code otherwise).
    #[serde(default)]
    pub guards: Vec<GuardDecl>,
    /// Not twice on one record within a pause of the agency's (a reminder), read after the guards.
    pub not_again: Option<NotAgainDecl>,
    /// Not to a person who turned such messages off: whoever runs it is told so, and nothing is written.
    pub honours: Option<HonoursDecl>,
    /// Fields the command sets, each from a CEL expression of the field's type (same variables as guards),
    /// for example `signed_at: now`.
    #[serde(default)]
    pub set: BTreeMap<String, String>,
    /// Settings of the tenant its `set` reads as `settings.<name>`, as they are when the command runs: a name to a
    /// declared key of type int, bool, text or text_list. A changed setting rewrites nothing already set.
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
    /// Fields the command may set besides the lifecycle field. Empty: none.
    #[serde(default)]
    pub fields: Vec<String>,
    /// File fields the command empties, their bytes deleted in the same unit of work (ADR 031): a document that is
    /// kept no longer than the decision it serves.
    #[serde(default)]
    pub clears_files: Vec<String>,
    /// Runs only inside a module's unit of work (for example a capacity take, which must be in the same
    /// transaction as the accept it pays for): the generic command edges answer `command.unknown` for it, as for a
    /// command that does not exist. Its row flag still says whether the caller could run it (through the module's
    /// own route).
    #[serde(default)]
    pub module_only: bool,
    /// Checks module code runs on the command, on every path that runs it, in its own transaction, after its guards
    /// and `set` and before the write (ADR 047): each a check the module that provides this entity declares
    /// (`provides.checks`). A refusal answers 409 with the check's reason, like a guard.
    #[serde(default)]
    pub checks: Vec<String>,
}

/// The pause of a command on one record: refused (409, `refused`) until the minutes `within_key` gives have passed since
/// `since`, the timestamp the command itself stamps (`set: now`). A record it never ran on has none.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotAgainDecl {
    pub since: String,
    pub within_key: String,
    pub refused: String,
}

/// The choice of the person a command reaches: refused (409, `refused`) while the one the uuid field `who` names has
/// turned `choice` off in their own settings. The row's flag does not follow it: a person's setting is told to whoever may
/// run the command, when they run it, and to nobody who only reads the row.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HonoursDecl {
    pub who: String,
    pub choice: Honours,
    pub refused: String,
}

/// One conditional `requires` entry of a command: `fields` are required when the record's `when` fields each hold
/// one of their listed values (`None`: no value, the one thing a reference, or a list of them, may be asked).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequiresWhen {
    #[serde(rename = "when")]
    pub when_in: BTreeMap<String, Vec<Option<String>>>,
    /// A condition the entry also needs, read like a guard (`record`, `related`): what is asked may follow the state
    /// of a related record. One that cannot be decided asks (fail closed).
    pub only_if: Option<String>,
    /// The fields the entry may require, whatever the settings say.
    pub fields: Vec<String>,
    /// A `text_list` key: only those of `fields` it lists are required (what an agency asks for on one form).
    pub fields_key: Option<String>,
}

/// Rules of one command input. Types are the blueprint field types.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputDecl {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: FieldType,
    pub label: String,
    #[serde(default)]
    pub required: bool,
    /// Required when this CEL expression over `inputs` is true (for example `inputs.reason == 'other'`).
    pub required_when: Option<String>,
    /// Text: least and most characters; int: least and most value.
    pub min: Option<i64>,
    pub max: Option<i64>,
    /// Text: the closed list of accepted values; each has the label `<label>.<option>`.
    #[serde(default)]
    pub options: Vec<String>,
    /// Text with `options`: the record's own list of them, one per value of a record field (G66, `choices.rs`).
    pub choices: Option<ChoicesDecl>,
    /// Text: a declared format.
    pub format: Option<InputFormat>,
}

/// Formats an input of type text may declare (closed list, checked by the kernel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputFormat {
    Email,
    /// E.164: `+` and 8 to 15 digits.
    Phone,
}

impl InputFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            InputFormat::Email => "email",
            InputFormat::Phone => "phone",
        }
    }
}

/// A predicate a command needs. Variables: `record` (the record before the change), `inputs` (every declared
/// input, null when not given), `related` (the blueprint's relations, read under the caller's access), `now`,
/// `actor` and `subject` (uuid strings).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuardDecl {
    pub require: String,
    /// Declared reason code with status 409.
    pub refused: String,
}

/// Fields that may not change while `when` holds (same variables as guards, without `inputs`), enforced for
/// every writer: updates and commands.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockDecl {
    /// Locked fields; empty means every field.
    #[serde(default)]
    pub fields: Vec<String>,
    pub when: String,
    /// Declared reason code with status 409; default `field.locked`.
    pub refused: Option<String>,
    /// The locked fields may still move later (a date, a timestamp or a number that grows): only a write that makes
    /// one earlier, or clears or sets it from null, is refused. Widening a period that series run in is fine;
    /// shortening it under them is not.
    #[serde(default)]
    pub later: bool,
    /// The blueprint's commands this lock lets through (staff correcting a record that is closed to its author).
    /// Every other writer, a plain update included, stays refused.
    #[serde(default)]
    pub except: Vec<String>,
}

impl LockDecl {
    /// Does the lock hold for a write by `command` (none: a plain update)?
    pub fn binds(&self, command: Option<&str>) -> bool {
        !command.is_some_and(|c| self.except.iter().any(|x| x == c))
    }
}

/// A record rule (planning step 3b). Variables: `record` (the record as written: the row after the create, update
/// or command, defaults and `set` fields included), `related` (the blueprint's relations of that row, read under
/// the caller's access), `now`, `actor` and `subject`. The rule holds only when it gives `true`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleDecl {
    pub require: String,
    /// The rows the rule is about: it asks nothing where this gives anything but `true`. It reads visible fields of the
    /// row only and goes with `on_set`, so a writer who may not see a field `require` reads is refused (`field.hidden`)
    /// on those rows alone, and never told what the field holds. `require` reads a blank text as no value.
    #[serde(default)]
    pub when: Option<String>,
    /// Declared reason code with status 422 (the values are invalid) or 409 (a related record's state forbids it).
    pub refused: String,
    /// Fields whose setting the rule is about (eligibility of the person a field names): the rule is checked only
    /// on a write that sets one of them (a create sets them all), and it is not checked again when a related record
    /// changes. Empty: an invariant, checked on every write and when its related records change.
    #[serde(default)]
    pub on_set: Vec<String>,
    /// With `on_set`: the rule is asked again, of the rows of this entity that point at a related record through the
    /// named relation, when a write of that record changes one of the listed fields of it (a session moves: do those
    /// who deliver it still qualify on the new day?). Read as the kernel, like an invariant.
    #[serde(default)]
    pub also_on: BTreeMap<String, AlsoOn>,
    /// Settings of the tenant the rule reads as `settings.<name>`: a name to a declared key of type int, bool, text or
    /// text_list. Only a rule with `on_set` takes them, so a changed setting refuses no record until its field is set.
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
}

/// When a rule is asked again on a related record's write (`RuleDecl::also_on`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlsoOn {
    /// Fields of the related record; a write that changes none of them asks nothing.
    pub fields: Vec<String>,
    /// Only the rows of this entity where these text fields hold these values: the others are not read, nor counted.
    #[serde(default, rename = "where")]
    pub where_eq: BTreeMap<String, String>,
}

/// Declared conflict rule (planning step 4, §3.1 #3): the record occupies `[starts, ends)` for each value of its
/// `over` fields (a room, a provider, a beneficiary). Another live record of the same entity with the same value
/// in the same field whose range overlaps refuses the write with `refused` (a 409); adjacent ranges do not overlap.
/// Records in `ignore_states` (cancelled, archived) neither block nor are blocked. Null values never conflict.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConflictDecl {
    /// Timestamp fields of the range.
    pub starts: String,
    pub ends: String,
    /// Uuid fields: each is its own occupancy (the same value in another field is no conflict).
    pub over: Vec<String>,
    /// Lifecycle states whose records take no slot.
    #[serde(default)]
    pub ignore_states: Vec<String>,
    /// A reference to the same entity naming a record's group (a joint session's children point at it): a record
    /// never conflicts with its group or with the records whose group it is (they share the slot by design).
    pub group: Option<String>,
    /// `over` fields two records of one group may share (a room); on every other `over` field two members of a
    /// group conflict like any two records (two children with one provider or one beneficiary at once).
    #[serde(default)]
    pub group_shares: Vec<String>,
    /// People who take the slot through a roster entity (an event's organisers), not a field of this record.
    pub roster: Option<ConflictRoster>,
    /// Declared reason code with status 409.
    pub refused: String,
}

/// The rows of `entity` that point at this record (`by`) and hold one of `values` in `field` put their `party` in the
/// record's slot. A person in two live overlapping records is refused, whether each names them on its roster or in a
/// `with` field (one organises an event while providing a session). Checked when either side is written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConflictRoster {
    pub entity: String,
    pub by: String,
    pub party: String,
    pub field: String,
    pub values: Vec<String>,
    /// Uuid fields of this record naming people who take its slot too.
    #[serde(default)]
    pub with: Vec<String>,
    /// States of `entity` in which its person takes no slot (taken off the roster).
    #[serde(default)]
    pub ignore_states: Vec<String>,
}

/// A record related to this one, readable in guards and locks as `related.<name>`: the records of `entity` whose
/// `to` field equals this record's `on` field. One record (or null) unless `many`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelationDecl {
    /// Target blueprint (entity name).
    pub entity: String,
    /// The field of this record `to` holds: an id, or a list of references (`many`; asked by rules with `on_set` only),
    /// and then the records of each of them.
    pub on: String,
    #[serde(default = "id_field")]
    pub to: String,
    #[serde(default)]
    pub many: bool,
    /// Whose rights read the related record for guards, locks and record rules: the caller's view rule (default;
    /// a hidden record refuses the write, lesson S22) or the kernel's (`kernel`), for a record's fixed link to its
    /// parent only (checked at load): the `on` field is a `ref` to the target, set at create (where the `ref` check
    /// requires the creator to see the target) and never written again, so no caller chooses what is read. A child
    /// written by someone who may not see its parent (a co-provider's report section) is then held to the parent.
    #[serde(default)]
    pub read: RelationRead,
    /// Further conditions on the related records, so a rule reads only the rows it needs (and the writer only has
    /// to see those): a target field equal to a literal (`where: { role: learner }`) ...
    #[serde(default, rename = "where")]
    pub where_eq: BTreeMap<String, String>,
    /// ... or to a field of this record (`also: { org_unit_id: site_id }`; a null there finds no record).
    #[serde(default)]
    pub also: BTreeMap<String, String>,
    /// A hop through a list (G78), read like the relation itself, under the caller's view: the records of `entity`
    /// whose `to` is a key the hop gives. See [`RelationThrough`].
    #[serde(default)]
    pub through: Option<RelationThrough>,
    /// With `read: facts`: the only fields a rule reads of the record; every other one is not there for it.
    #[serde(default)]
    pub shows: Vec<String>,
}

/// The hop of a relation through a list (G78: a guardian's children are the `children` of the guardian's parent
/// memberships). The hop's rows are those of `entity` matching `where`, and:
/// - forward (default): whose `by` equals this record's `on`; the keys are the items of their `list`;
/// - `reverse`: whose `list` holds this record's `on`; the keys are their `by`.
///
/// A hop row the caller cannot see refuses the write, as a hidden related record does.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelationThrough {
    pub entity: String,
    /// A uuid field of `entity`.
    pub by: String,
    /// A uuid-list field of `entity` (`schema: uuid_list`).
    pub list: String,
    #[serde(default)]
    pub reverse: bool,
    /// Text fields of `entity` equal to a literal (`where: { role: parent }`).
    #[serde(default, rename = "where")]
    pub where_eq: BTreeMap<String, String>,
}

/// Whose rights read a relation (`RelationDecl::read`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelationRead {
    #[default]
    Caller,
    Kernel,
    /// Only the rows the writer sees, and a hidden row neither refuses the write nor counts: for record rules that
    /// only ask whether a visible row exists (`related.<rel>.exists(...)`, checked at load), so the answer never
    /// depends on a hidden row (same answer for hidden and unknown).
    Visible,
    /// The one record about a person the writer names, whether they see it or not, and of it only the fields in
    /// `shows` (yes or no, a date): for record rules that judge the person at the moment of the write (`on_set`),
    /// where a refusal for a hidden record would stop writes the rule allows (checked at load, `facts`).
    Facts,
}

fn id_field() -> String {
    "id".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DerivedRule {
    pub state: String,
    pub when: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OnEnter {
    /// The states that may have the effect, whatever the settings say.
    pub states: Vec<String>,
    /// A `text_list` key: only those of `states` it lists have it.
    pub states_key: Option<String>,
    /// Only while this `text_list` key lists this value (a kind of session the agency wants a report of).
    pub listed: Option<Listed>,
    /// Only while this `text` key with an allowed list holds this value.
    pub setting: Option<Listed>,
    /// A module effect id, for example `report.draft`.
    pub effect: String,
    /// The entity one record of which [`OnEnter::OPEN`] creates, once: it names the record that entered the state and
    /// nothing else, and its blueprint's create fills the rest (`copy`, `from_settings`). On another effect, the entity
    /// whose own module opens its records after it, in the same kind of job, which that module declares.
    pub opens: Option<String>,
}

impl OnEnter {
    /// The effect that opens a record of the entity `opens` names, in a job of its own ([`Blueprint::open_job`]): what
    /// refuses that record leaves the state it follows as it is.
    pub const OPEN: &'static str = "record.open";
    /// The effects after which another module opens the records `opens` names.
    pub const BEFORE_OTHERS: [&'static str; 1] = ["report.draft"];
}

/// See [`OnEnter::listed`] and [`OnEnter::setting`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listed {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Derived {
    pub applies_in: Vec<String>,
    /// Timestamp fields at which the status is recomputed.
    pub at: Vec<String>,
    pub rules: Vec<DerivedRule>,
    #[serde(default)]
    pub on_enter: Vec<OnEnter>,
}

/// What the clock and the related records say of a record beside its state (where it stands, who is missing): a field no
/// state, guard, lock, record rule or timer reads and no write sets (checked at load), written by the module whenever it
/// derives the status. The first rule that holds gives its value; none, and it is empty.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mark {
    /// A nullable text field with options.
    pub field: String,
    /// Only while this `text_list` key lists this value: else it is empty.
    pub listed: Option<Listed>,
    pub rules: Vec<MarkRule>,
}

/// See [`Mark`]: `when` and `stays` are CEL over what a derived rule reads.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkRule {
    pub value: String,
    pub when: String,
    /// A mark that has this value keeps it while this holds, whatever `when` says by then: a setting changed meanwhile
    /// does not take back what people were told.
    pub stays: Option<String>,
}

impl MarkRule {
    pub fn expressions(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.when.as_str()).chain(self.stays.as_deref())
    }
}

/// Who gets the message when the recipient has no usable contact point (GM8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Fallback {
    /// Nobody: the delivery is refused with `messaging.no_contact_point`.
    #[default]
    None,
    /// A guardian with legal authority (a membership whose `children` lists the recipient).
    Guardian,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttrKind {
    String,
    Long,
    Epoch,
    /// The values of a multi-select (`rules.multiple` with `options`): a policy asks `contains("x")` or `isEmpty()` of it.
    List,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttrDecl {
    pub field: String,
    /// Entity reference (Cedar type: Tenant, OrgUnit or User), or Group: what a membership's `groups` name.
    #[serde(rename = "ref")]
    pub ref_type: Option<String>,
    pub kind: Option<AttrKind>,
    /// Closure table answering `in` on this attribute.
    pub closure: Option<String>,
    /// The people another entity's rows put on the record (its participants): `resource.<attr> in principal` holds
    /// when one of them is the caller. In place of `ref` and `kind`, on the record's `id`; or on a field that names a
    /// person's record (`on: id`), for the account behind it.
    pub through: Option<ThroughDecl>,
}

/// See [`AttrDecl::through`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThroughDecl {
    pub entity: String,
    /// The field of `entity` that names this record.
    pub on: String,
    /// The field of `entity` that names the person: an access attribute of type User there.
    pub to: String,
    /// States of `entity` in which its person is not on the record any more (taken off a roster).
    #[serde(default)]
    pub ignore_states: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccessDecl {
    pub entity_type: String,
    pub attrs: BTreeMap<String, AttrDecl>,
    /// Fields a reader sees only where Cedar permits `view_internal` on the record (ADR 004 field masks): staff
    /// identity, internal review notes. Elsewhere they read as null in every read path (lists, details, exports,
    /// filters, searches, sorts, counts, a write's answer and its preview) and a record's history shows no command
    /// inputs; a write that sets or checks one is refused (`field.hidden`), whatever it holds. Never the lifecycle
    /// field, a variant field, a display field or a field a computed column reads (checked at load).
    #[serde(default)]
    pub internal: Vec<String>,
    /// Fields about health, special needs and the like: an agency cannot make one a filter unless `list.filter` names
    /// it (ADR 039). It hides nothing: that is `internal`.
    #[serde(default)]
    pub sensitive: Vec<String>,
    /// Internal fields the record's own person reads too (G6): shown where `view_internal` is permitted, or where
    /// `view` is and the record's `by` attribute (a `User`) is the caller. Never a filter or a sort; a search matches it as the reader sees it.
    #[serde(default)]
    pub self_view: Option<SelfView>,
    /// Internal fields a guardian reads of the record of a person they have legal authority for (f-guardian-child):
    /// shown where `view_internal` is permitted, or where `view_guardian` is (a pack's guardian policies only) and the
    /// record's `by` attribute (a `User`) is one of the caller's children (`memberships.children`). They write only
    /// what they read. Never a filter, a sort or a search field.
    #[serde(default)]
    pub guardian_view: Option<SelfView>,
    /// Internal fields that say how to reach the record's person: shown where `view_internal` is permitted, or where
    /// `view_contact` is (k-read-scopes: staff who read someone beyond their site). Reading only: a write still needs
    /// `view_internal`. Never a filter, a sort or a search field.
    #[serde(default)]
    pub contact_view: Vec<String>,
    /// Fields the record's own person may change themself (G6 self edit): where they may `view` the row, may
    /// `self_update` it (a pack's self policies only) and its `by` attribute (a `User`) is the caller, acting as
    /// themself; an update that sets any other field needs `edit`. Plain-update fields only, never an access
    /// attribute's field (a self edit changes neither who sees the record nor whose it is), and an internal one only
    /// if `self_view` shows it to the same person (checked at load).
    #[serde(default)]
    pub self_update: Option<SelfView>,
    /// Fields a guardian may change on the record of a person they have legal authority for (f-guardian-child): where
    /// they may `view` the row, may `guardian_update` it (a pack's guardian policies only) and its `by` attribute (a
    /// `User`) is one of their children, acting as themself; an update that sets any other field needs `edit`. Held to
    /// `self_update`'s load checks, with `guardian_view` in the place of `self_view`.
    #[serde(default)]
    pub guardian_update: Option<SelfView>,
    /// The person statuses that close access (k-access-end). A record of this blueprint is a person's (a `User`, the
    /// `by` attribute) in one capacity, its `kind`, and each kind carries roles (`roles`). When every record a
    /// person has of one kind holds one of `closed` in `field`, they lose that kind's roles (the memberships of those
    /// roles, with their scopes, units and children); the other roles stay. With no role left they sign in as nobody,
    /// and nobody acts for them. A person with no record keeps access. Validated at load: a person attribute; a text
    /// field whose options list every closed value; a kind field whose every option carries at least one role; each
    /// role one of `access.role_order`, and each role of the order carried by some kind, so none stays open by
    /// omission or by a misspelling.
    #[serde(default)]
    pub person_status: Option<PersonStatus>,
    /// Rights staff give one person on their own record (k-tutor-creates-pupil): a `bool` field per right, its kinds
    /// and roles. A caller holds a right in one of its roles when a live record of theirs of one of its kinds sets the
    /// field; their policies read it as `Role::"<role>".rights.contains("<field>")`. See [`PersonRight`].
    #[serde(default)]
    pub person_rights: BTreeMap<String, PersonRight>,
    /// The text fields that tell one person from another (k-tutor-creates-pupil): a person the kernel brings in
    /// (`Write::Person`) is refused as `identity.same_person` when a record of the same kind the caller sees holds the
    /// same values, trimmed and without case. One they do not see refuses it as `identity.same_name_here` when it is
    /// at the same unit, and is never told of elsewhere (ADR 006). Needs `person_status`.
    #[serde(default)]
    pub same_person: Vec<String>,
    /// Live pairs (G3): a caller who holds `role` and is a row's `by` attribute (a `User`) while the row's lifecycle
    /// state is one of `states` has the row's `to` attribute (a `User`) among their `Role::"<role>".paired`, read per
    /// request. Only that role's own policies read it (`access::roles`), to tie another entity's person to the
    /// caller: `Role::"tutor".paired.contains(resource.person)`. Pairs of
    /// several blueprints declared for one role add up.
    #[serde(default)]
    pub pairs: Option<PairsDecl>,
    /// Fields a reader who may only `view_summary` a record reads (G41: a guardian reads each child's name, level and
    /// status): where they may `view_summary` the row but not `view` it, the row is listed and read with every other
    /// stored field null, and a list filter, sort or search on any other field is refused for them
    /// (`list.summary_only`), whatever the rows hold. Fields, labels or computed columns of the blueprint, never internal
    /// fields.
    #[serde(default)]
    pub summary: Vec<String>,
    /// Instead of refusing it (`list.summary_only`), a list filtered, sorted, searched or counted by a field outside
    /// `summary` leaves out the rows this reader reads as a summary only: it answers from those they `view`. For a
    /// record whose staff also hold a role that reads a few rows by name (a coordinator who tutors at another
    /// school). Who views none is refused as before.
    #[serde(default)]
    pub summary_beside: bool,
    /// Fields only some roles set: field to the `text_list` key listing them. A create that gives one a value, or an
    /// update that changes it, by a caller who holds none of the roles is refused (`field.role_only`, 403), whatever
    /// else they may edit. Plain-update fields only: no command sets one (checked at load).
    #[serde(default)]
    pub set_by: BTreeMap<String, String>,
    /// `self_update` fields nobody but the record's own person changes, whatever else they may edit: a choice that is
    /// theirs (sharing their phone number). A change by anyone else, or on their behalf, is refused
    /// (`field.own_person_only`, 403). Never set by a create, a copy or a command (checked at load).
    #[serde(default)]
    pub own_only: Vec<String>,
    /// A record about a person: which roles read it, as the agency lists them per mode. See [`ReadersDecl`].
    #[serde(default)]
    pub readers: Option<ReadersDecl>,
    /// Which roles create, command and move which kind of record, as the agency lists them. See [`DoersDecl`].
    #[serde(default)]
    pub doers: Option<DoersDecl>,
    /// Multi-selects that take only the values a setting lists: field to the `text_list` key, whose `allowed` are
    /// options of the field. A write that adds another value is refused (`field.not_an_option`); a value the record
    /// already holds stays, so a narrowed setting never opens a record it limits.
    #[serde(default)]
    pub values_from: BTreeMap<String, String>,
}

/// See [`AccessDecl::pairs`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairsDecl {
    pub role: String,
    /// An access attribute of type `User`: the caller's side of the pair.
    pub by: String,
    /// An access attribute of type `User`: the other side, given to the caller.
    pub to: String,
    /// Lifecycle states in which the pair is live.
    pub states: Vec<String>,
}

/// See [`AccessDecl::person_status`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonStatus {
    /// An access attribute of type `User` naming the record's person.
    pub by: String,
    pub field: String,
    pub closed: Vec<String>,
    /// The text field naming the record's capacity, and the roles each of its options carries.
    pub kind: String,
    pub roles: BTreeMap<String, Vec<String>>,
    /// How an erase leaves the record (ADR 048).
    pub erase: PersonErase,
    /// What refuses that someone sets the value an erase sets ([`PersonErase::to`]): a session under way or to come.
    #[serde(default)]
    pub open: Vec<ToCome>,
}

/// Where an erase puts a person's records, and what refuses it. The record rules of [`PersonStatus::field`] (`on_set`)
/// are asked too, as when someone sets that value.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonErase {
    /// One of [`PersonStatus::closed`].
    pub to: String,
    /// What is still to come for the person and refuses their erase: a session, whoever they are at it.
    #[serde(default)]
    pub to_come: Option<ToCome>,
}

/// A record in one of the states `where` gives whose `starts` is ahead (without it, at any time), and that names the person in one of `by`, or in
/// a record joined to it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToCome {
    pub refused: String,
    pub entity: String,
    #[serde(default)]
    pub starts: Option<String>,
    #[serde(default, rename = "where")]
    pub where_eq: BTreeMap<String, String>,
    pub by: Vec<String>,
    #[serde(default)]
    pub joined: Option<JoinedTo>,
}

/// The records of `entity` that name a [`ToCome`] record in `of` and the person in `by`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JoinedTo {
    pub entity: String,
    pub of: String,
    pub by: String,
    #[serde(default, rename = "where")]
    pub where_eq: BTreeMap<String, String>,
}

/// See [`AccessDecl::self_view`] and [`AccessDecl::self_update`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelfView {
    /// An access attribute of type `User` naming the record's person.
    pub by: String,
    pub fields: Vec<String>,
    /// `self_update` only: fields the record's own person changes themself through a module-only command alone (an
    /// onboarding acceptance, ADR 032), never through the generic edge. A module-only command that sets only these
    /// and `fields` runs under the self edit's grant; a plain update and any other command do not. They are in a
    /// module-only command's fields and in no create, update, edge or `fields` list; the same limits as `fields`
    /// otherwise (checked at load). The row flags and forms offer `fields` only.
    #[serde(default)]
    pub module_fields: Vec<String>,
    /// `self_update` only: some of `fields` are the person's only until a field of the record is set (their answers
    /// before their file is validated). See [`UntilDecl`].
    #[serde(default)]
    pub until: Option<UntilDecl>,
}

/// See [`SelfView::until`] (k-onboarding-own-answers).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UntilDecl {
    /// A field of the record outside the grant. Once it holds a value (a file validated), `fields` are staff's alone
    /// again: the person's grant no longer reaches them on that row.
    pub set: String,
    /// Some of `self_update.fields`.
    pub fields: Vec<String>,
    /// A `text_list` key whose `allowed` are among `fields`: the person changes those the agency lists there, the
    /// others only with `edit`. Its default decides what an agency that sets nothing opens. None: every one.
    #[serde(default)]
    pub open: Option<String>,
}

/// A record's video call (ADR 027): the participant roles whose holders may share their screen in its room; every
/// other participant publishes only camera and microphone. Who else may join besides the participants (row
/// k-video-join-who): a guardian of the holder of a `guardians` role, under their own name, and staff on the records
/// `staff` selects. Organisers (participations with the organiser role) always may.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoDecl {
    #[serde(default)]
    pub screen_share: Vec<String>,
    /// Participant roles whose holders' guardians (a membership whose `children` lists the holder) may join.
    #[serde(default)]
    pub guardians: Vec<String>,
    /// Staff who may join without being a participant, on the records it selects.
    #[serde(default)]
    pub staff: Option<StaffJoin>,
    /// The records whose call is joined by whoever has a place on it: a `beneficiary` participation of their own, or of
    /// someone they have legal authority for (k-collective-join).
    #[serde(default)]
    pub seats: Option<SeatJoin>,
}

/// The records whose `field` (a text field with options) holds one of `values`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeatJoin {
    pub field: String,
    pub values: Vec<String>,
}

/// Staff joining a call they take no part in (row k-video-join-who): a holder of one of `roles`, on a record whose
/// `field` (a text field with options) holds one of `values`, and only one they see under their own view (their
/// scope). Their pass is short (config `video.staff_pass_minutes`) and renewed by the page like any token.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffJoin {
    pub field: String,
    pub values: Vec<String>,
    pub roles: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Blueprint {
    pub format: String,
    pub entity: String,
    pub table: String,
    pub label: String,
    #[serde(default)]
    pub partitioned: bool,
    pub fields: Vec<Field>,
    #[serde(default)]
    pub indexes: Vec<IndexDecl>,
    pub lifecycle: Option<Lifecycle>,
    /// Several lifecycles over the same states, chosen by fields fixed at creation (ADR 018).
    pub variants: Option<LifecycleVariants>,
    #[serde(default)]
    pub commands: BTreeMap<String, CommandDecl>,
    pub derived: Option<Derived>,
    #[serde(default)]
    pub marks: Vec<Mark>,
    /// Named instants: a timestamp field plus a configured offset, read by derived rules and timers.
    #[serde(default)]
    pub instants: Vec<InstantDecl>,
    #[serde(default)]
    pub timers: Vec<TimerDecl>,
    /// Participation roles and the uuid fields whose parties take them (presence, derived status).
    #[serde(default)]
    pub participants: BTreeMap<String, Vec<String>>,
    /// What a record's video call allows by participant role (`participants`).
    pub video: Option<VideoDecl>,
    pub access: Option<AccessDecl>,
    /// Related records guards and locks may read.
    #[serde(default)]
    pub relations: BTreeMap<String, RelationDecl>,
    #[serde(default)]
    pub locks: Vec<LockDecl>,
    /// When a field is shown, required or read-only (ADR 033): enforced on every write, served by the metadata.
    #[serde(default)]
    pub form_rules: Vec<crate::form_rules::FormRule>,
    /// Fields that start from, or stay equal to, those of a related record or of this one (ADR 046).
    #[serde(default)]
    pub follows: Vec<crate::follows::FollowDecl>,
    /// What a write does to the records a relation links (planning step 8): commands run on them, fields copied
    /// to them, their derived status computed again. In the write's unit of work (`CascadeDecl`).
    #[serde(default)]
    pub cascades: Vec<CascadeDecl>,
    /// Record rules: predicates every create, update and command must leave true (end after start, a report on an
    /// occurrence of the same beneficiary), checked by the kernel on the written row for every writer.
    #[serde(default)]
    pub rules: Vec<RuleDecl>,
    /// Text fields stored short, as the tenant's settings say (`ShortenDecl`), on every create and update.
    #[serde(default)]
    pub shorten: Vec<ShortenDecl>,
    /// Codes read from another field (a district from a postal code): see [`CodedDecl`].
    #[serde(default)]
    pub coded: Vec<CodedDecl>,
    /// Numbers a create that names none takes after the others' (see [`GoesLastDecl`]).
    #[serde(default)]
    pub goes_last: Vec<GoesLastDecl>,
    /// How many records of one sort a tenant may have at once (see [`AtMostDecl`]).
    #[serde(default)]
    pub at_most: Vec<AtMostDecl>,
    /// The records that show in a person's own activity feed (`FeedDecl`).
    #[serde(default)]
    pub feed: Vec<FeedDecl>,
    /// Fields an update empties when it makes a condition true (someone who comes back): see [`ClearsDecl`].
    #[serde(default)]
    pub clears: Vec<ClearsDecl>,
    /// Where a change of a closed list ends (someone who comes back waits first): see [`LandsDecl`].
    #[serde(default)]
    pub lands: Vec<LandsDecl>,
    /// Contacts kept to one person each, as the tenant's setting says (`UniqueContactsDecl`).
    #[serde(default)]
    pub unique_contacts: Option<UniqueContactsDecl>,
    /// A sign-up opened at once (f-self-signup): what the kernel creates for a request of an opened type.
    #[serde(default)]
    pub open: Option<SignupOpenDecl>,
    /// Fields whose old and new value stay in the record's history, and who reads them (`HistoryDecl`).
    #[serde(default)]
    pub history: Option<HistoryDecl>,
    /// The columns and the duplicate rule of an import into this table (`ImportDecl`).
    #[serde(default)]
    pub import: Option<ImportDecl>,
    /// Overlap rules (planning step 4): two live records that share a value in one of the `over` fields may not
    /// overlap in time. Checked by the kernel in the write's transaction for every writer.
    pub conflicts: Option<ConflictDecl>,
    /// Generic list contract (search, filter, sort). Without it a list takes filters on no field.
    #[serde(default)]
    pub list: ListDecl,
    /// Served by the generic records edge (`/v1/records/<entity>`). Off: only module routes reach it.
    #[serde(default)]
    pub generic_api: bool,
    /// Fields a plain update may set. Absent: any writable field. Fields only a command should change (a
    /// group assignment) stay out of the list.
    pub update: Option<UpdateDecl>,
    /// Fields a create may set (same rule as `update`). Absent: any writable field.
    pub create: Option<UpdateDecl>,
    /// How a record of this entity is shown where another record references it: a template of `{field}`
    /// placeholders over this blueprint's own fields (`"{last_name} {first_name}"`, `"{code} {name}"`).
    pub display: Option<String>,
    /// Declared read-model columns (H8: no undeclared copies): reference labels kept by the kernel, closed
    /// expressions and counts of related records. Filterable, sortable or searchable only through `list`.
    #[serde(default)]
    pub read_model: ReadModel,
    /// The nodes of a kernel closure (the org tree): each record created here gets its closure rows in the same
    /// write (its own and its parent's ancestors), so a policy on the closure covers it at once. The parent is
    /// fixed once created: no writer changes it (`tree.parent_fixed`), so the closure never needs a rewrite and no
    /// chain can loop.
    pub tree: Option<TreeDecl>,
    /// The records are the agency's calendar: what `this_term` and `this_school_year` mean in a filter.
    pub calendar: Option<CalendarDecl>,
    /// What an erased person leaves here (ADR 048): required, whatever the entity.
    pub erase: Option<crate::erase::EraseDecl>,
    /// Fields a tenant adds (ADR 038): this entity takes them, or its records are their definitions.
    pub tenant_fields: Option<crate::tenant_fields::TenantFields>,
    /// An agency may write form rules on it (ADR 033 decision 14).
    #[serde(default)]
    pub agency_rules: Option<crate::form_rules_agency::AgencyRules>,
}

/// `tree:` of a blueprint (see [`Blueprint::tree`]).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TreeDecl {
    /// The kernel closure the records are nodes of (`CLOSURES`).
    pub closure: String,
    /// The uuid field naming the parent node, a `ref` to this same entity. Null only for a root.
    pub parent: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct UpdateDecl {
    /// The fields this write may set; absent: not closed (only `module_only` then says anything).
    #[serde(default)]
    pub fields: Option<Vec<String>>,
    /// Only a module writes this way (its own route, with its own checks): the generic records edge refuses the
    /// create or update (`record.module_only`) and does not offer it. A matcher's proposals are created this way, so
    /// a client cannot forge a proposal naming a provider who is not a candidate.
    #[serde(default)]
    pub module_only: bool,
    /// Update only: the fields the generic records edge may set (a1-4). Modules, webhooks and flows write the
    /// others through their own routes and checks (presence from joins); the edge refuses any other field
    /// (`field.not_updatable`) and offers these as its update fields.
    #[serde(default)]
    pub edge_fields: Option<Vec<String>>,
    /// Create only (G30): fields the kernel copies from a record's parent when the create leaves them out, as
    /// `field: relation.field` (`site_id: occurrence.site_id`). The relation is a single `read: kernel` link through a
    /// `ref` field (a fixed parent, checked at load), so the copy is made after the `ref` check: only a creator who
    /// sees the parent gets it. A value the writer does send is kept, for the blueprint's own record rules to hold
    /// against the parent. Each copied field has the parent field's type (checked at load).
    #[serde(default)]
    pub copy: BTreeMap<String, String>,
    /// Create only (G35): uuid fields that hold the caller. The kernel fills one the create leaves out with the
    /// caller's user id, and refuses any other value (403, as a create the access rules refuse) before the insert,
    /// so a unique index on the field never answers for another person's row (no 409 on a hidden record).
    #[serde(default)]
    pub as_caller: Vec<String>,
    /// Create only: uuid fields that never hold the caller (who a record is about, where they may not read it yet). The
    /// kernel refuses the caller there (403) before any read or write, whatever their roles, so a unique index
    /// never tells them of a record about them that they do not see.
    #[serde(default)]
    pub not_caller: Vec<String>,
    /// Create only: nullable text fields the kernel fills with the tenant's value of a declared text setting
    /// (`source: legacy.source_name`), null when that is empty; a field with options takes a setting that allows them. Never in `fields`, so no client sends or changes one:
    /// the row keeps the value of the day it was made.
    #[serde(default)]
    pub from_settings: BTreeMap<String, String>,
    /// Create only: one-to-one children a client may create with this record in one step, in the same unit of
    /// work (a school and its site profile). The create body may carry an object under the child's entity name;
    /// the kernel creates this record, then the child with `by` set to its id, each through the same create
    /// checks as on its own (access, rules, closed fields), and keeps neither unless both pass. `by` is a uuid
    /// `ref` of the child to this entity (checked at load); the client never sends it.
    #[serde(default)]
    pub with: Vec<CreateWith>,
    /// Create only: which roles create which kind of record, as the agency's settings say. See [`CreateByRole`].
    #[serde(default)]
    pub by_role: Option<CreateByRole>,
    /// Create only: roles that create one only beside the record it belongs to. See [`CreateBeside`].
    #[serde(default)]
    pub beside: Option<CreateBeside>,
}

/// See [`UpdateDecl::with`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateWith {
    /// The child's entity, also the key of its object in the create body.
    pub entity: String,
    /// The child's field that holds this record's id.
    pub by: String,
}

impl UpdateDecl {
    /// The fields a plain update on the generic records edge may set, where the blueprint closes them.
    pub fn edge_list(&self) -> Option<&Vec<String>> {
        self.edge_fields.as_ref().or(self.fields.as_ref())
    }
}

impl Blueprint {
    /// Whether `f` is a nullable timestamp only the kernel sets: no create, update or command of the blueprint does.
    pub fn stamp_only(&self, f: &str) -> bool {
        // Without a list a create or an update sets every field.
        let open = |l: Option<&Vec<String>>| l.is_none_or(|l| l.iter().any(|x| x == f));
        let stamp = self
            .field(f)
            .is_some_and(|x| x.ty == FieldType::Timestamp && x.nullable && x.default.is_none());
        let command = |c: &CommandDecl| c.fields.iter().any(|x| x == f) || c.set.contains_key(f);
        stamp
            && !open(self.create.as_ref().and_then(|c| c.fields.as_ref()))
            && !open(self.update.as_ref().and_then(|u| u.fields.as_ref()))
            && !self.commands.values().any(command)
    }

    /// Kind of the durable timer job that recomputes the derived status (one per `derived.at` instant).
    pub fn derive_job(&self) -> String {
        format!("{}.derive", self.entity)
    }
    /// Kind of the durable timer job that writes the `marks` again and leaves the status as it is.
    pub fn marks_job(&self) -> String {
        format!("{}.marks", self.entity)
    }
    /// Kind of the durable timer job of the blueprint timer `id`.
    pub fn timer_job(&self, id: &str) -> String {
        format!("{}.timer.{id}", self.entity)
    }
    /// Kind of the durable job that opens the record of `entity` a state asks for ([`OnEnter::opens`]).
    pub fn open_job(&self, entity: &str) -> String {
        format!("{}.starts.{entity}", self.entity)
    }
    /// Is `kind` a job of this blueprint: its derivation, one of its timers, or a record one of its states opens?
    pub fn has_job(&self, kind: &str) -> bool {
        let mut opens = self.all_derived().flat_map(|d| &d.on_enter);
        kind == self.derive_job()
            || (kind == self.marks_job() && !self.marks.is_empty())
            || self.timers.iter().any(|t| self.timer_job(&t.id) == kind)
            || opens.any(|e| e.opens.as_ref().is_some_and(|o| self.open_job(o) == kind))
    }
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name)
    }
}
