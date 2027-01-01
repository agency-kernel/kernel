//! Read-model declarations of a blueprint (ref-labels, H8): the `display` template, reference labels, computed
//! columns, counts of related records and lookups (the display of a related record, read at list time).
use serde::Deserialize;
use std::collections::BTreeMap;

use crate::model::{Blueprint, FieldType};

/// Read-model columns of a blueprint. None of them is writable by a caller.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadModel {
    #[serde(default)]
    pub labels: Vec<LabelDecl>,
    #[serde(default)]
    pub computed: Vec<ComputedDecl>,
    #[serde(default)]
    pub counts: Vec<CountDecl>,
    #[serde(default)]
    pub lookups: Vec<LookupDecl>,
    #[serde(default)]
    pub list_labels: Vec<ListLabelsDecl>,
    #[serde(default)]
    pub ratios: Vec<RatioDecl>,
    #[serde(default)]
    pub ages: Vec<AgeDecl>,
    #[serde(default)]
    pub fills: Vec<FillDecl>,
}

impl ReadModel {
    /// The label of the count, ratio or age `name`: the numbers worked out per reader that a measure takes. Never a
    /// fill: its number is a level.
    pub fn measured_label(&self, name: &str) -> Option<&str> {
        let counts = self.counts.iter().map(|c| (&c.name, &c.label));
        let ratios = self.ratios.iter().map(|c| (&c.name, &c.label));
        let ages = self.ages.iter().map(|c| (&c.name, &c.label));
        let mut all = counts.chain(ratios).chain(ages);
        all.find(|(n, _)| *n == name).map(|(_, l)| l.as_str())
    }
}

/// A stored copy of the `display` of the record a `ref` field points at, or of one `field` of it. The kernel sets
/// it on every write of the reference and rewrites it when the target changes (its display, or that field: a
/// moved session's start, G61).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelDecl {
    pub name: String,
    /// The `ref` field whose target's display this column holds.
    pub of: String,
    /// A field of the target copied instead of its display: a visible (not internal) field, json only as a
    /// multi-select of a closed set (`rules.multiple` with `options`), which an access attribute of kind `list` may
    /// read (k-programme-window-site). Needs `type`.
    #[serde(default)]
    pub field: Option<String>,
    /// The column's type with `field`: the target field's own type (checked at load). Without `field`: text.
    #[serde(default, rename = "type")]
    pub ty: Option<FieldType>,
    /// Whose view of the target the label shows under (G-PCB-17): the reader's own (default), or the kernel's
    /// (`kernel`): then whoever reads this record reads the target's display (a tutor reads the school of the pairs
    /// they deliver). Only the display, never a `field`, and only where every field of the display is in the target's
    /// `access.summary` (checked at load), as a lookup's `read: kernel` (G-PCB-15).
    #[serde(default)]
    pub read: LookupRead,
    pub label: String,
}

impl LabelDecl {
    /// The column's type: the copied field's (`type`), else text (a display).
    pub fn column_type(&self) -> FieldType {
        self.ty.unwrap_or(FieldType::Text)
    }
}

/// A closed expression (a CEL subset: the record's own fields, literals, `+ - *`,
/// comparisons, `&& || !`, `?:`, `size()`), stored as a database-generated column.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComputedDecl {
    pub name: String,
    pub expr: String,
    pub label: String,
}

/// The number of records of `entity` whose `by` field holds this record's `on` field (its id by default), counted
/// under the caller's view of `entity` (nobody counts records they cannot see), and, with `where`, only those whose
/// field holds one of the listed values (declared options, of a field of one or of several, or lifecycle states; `null`, on a nullable field, the rows
/// where it holds none). A count into a module's entity reads 0 for a tenant with that module off.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountDecl {
    pub name: String,
    pub entity: String,
    pub by: String,
    /// The field of this record `by` holds (default: the id, and then `by` is a ref to this entity).
    #[serde(default)]
    pub on: Option<String>,
    #[serde(default, rename = "where")]
    pub where_in: BTreeMap<String, Vec<Option<String>>>,
    /// Only the rows whose this date or instant is in the tenant's today or later (the sessions still to come).
    #[serde(default)]
    pub from_today: Option<String>,
    /// Only the rows whose date or instant is in a span of the agency's calendar (`this_school_year`), none while no
    /// such span holds today.
    #[serde(default)]
    pub in_span: Option<CountSpan>,
    /// Instead of `on`: a list of units of this record (what a membership manages). The rows counted are those whose
    /// `by`, a unit, is one of them or below one.
    #[serde(default)]
    pub within: Option<String>,
    /// Only the rows whose whole number reaches this one (a tutor with one place left).
    #[serde(default)]
    pub at_least: BTreeMap<String, i64>,
    /// Only the rows whose person has a window that holds one of this record's person (a tutor free when the pupil is).
    #[serde(default)]
    pub meets: Option<CountMeets>,
    /// Only the rows of a record that is as this says (attendances at sessions that were held).
    #[serde(default)]
    pub belongs_to: Option<CountBelongsTo>,
    /// Counted through a list (G24): the counted rows are those whose `by` is one of the items of `through.list` on
    /// the rows of `through.entity` whose `through.by` holds this record's `on`, each distinct `by` counted once.
    /// Both reads are under the caller's own view: a list on a row the caller cannot see counts nothing.
    #[serde(default)]
    pub through: Option<CountThrough>,
    /// Instead of the number of rows, the sum of a measure of them (G-PCA2-1: hours given are the summed lengths of
    /// the sessions done). 0 when there is none.
    #[serde(default)]
    pub sum: Option<CountSum>,
    /// Instead of the number of rows, the number of distinct people (G-PCB-19: who a session expects, not only who
    /// joined): the values of a uuid field of the counted rows together with uuid fields of this record, each value
    /// counted once, none counted for a null.
    #[serde(default)]
    pub distinct: Option<CountDistinct>,
    /// Instead of the number of rows, the whole days from a date of this record to the earliest date of them (how long
    /// someone waited for their first pair): 0 when that one is not later, none without either.
    #[serde(default)]
    pub days_to_first: Option<CountDaysToFirst>,
    pub label: String,
}

/// The record a counted row belongs to: the one its `on` names, which the caller sees and whose fields hold one of the
/// listed values (as `where` of the count).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountBelongsTo {
    /// A reference of the counted entity to one record, never internal.
    pub on: String,
    #[serde(rename = "where")]
    pub where_in: BTreeMap<String, Vec<Option<String>>>,
}

/// What a distinct count counts (G-PCB-19): `of` on the counted rows (a participation's party) and the values of
/// `with`, fields of the counted-into record itself (a session's provider and beneficiary), counted even before any
/// row names them. The record's own fields are those its reader reads with it; the rows stay under the reader's view.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountDistinct {
    /// A uuid field of the counted entity, never internal.
    pub of: String,
    /// Uuid fields of this record, never internal.
    #[serde(default)]
    pub with: Vec<String>,
}

/// A window of the counted row's person (the count's `by`) that holds one of this record's (its `on`): two records of the
/// same `entity`, each read under the caller's own view, the counted one's from no later and to no earlier.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountMeets {
    pub entity: String,
    /// The uuid field of `entity` that names whose window it is.
    pub by: String,
    /// Both windows hold one of these declared values.
    #[serde(default, rename = "where")]
    pub where_in: BTreeMap<String, Vec<String>>,
    /// Fields both windows hold the same value of (the weekday); a window without one meets nothing.
    pub same: Vec<String>,
    /// Two whole-number fields `[from, to]`: the minutes of the day.
    pub holds: [String; 2],
    /// Two date fields `[from, to]`, a null `to` for no end: both windows must hold a common day, today or later.
    pub days: [String; 2],
    /// Only the counted people whose own record the caller sees and holds these values (who has not left).
    #[serde(default)]
    pub person: Option<CountPerson>,
}

/// The record of a counted person: the row of `entity` whose `by`, a uuid, is them.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountPerson {
    pub entity: String,
    pub by: String,
    #[serde(rename = "where")]
    pub where_in: BTreeMap<String, Vec<String>>,
}

/// The two dates of a wait, neither internal.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountDaysToFirst {
    /// A date field of this record.
    pub from: String,
    /// A date field of the counted entity.
    pub to: String,
}

/// The rows a count keeps by the agency's calendar.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountSpan {
    /// A date or timestamp field of the counted entity, never internal.
    pub field: String,
    /// One of [`crate::CALENDAR_SPANS`], which the pack's calendar gives.
    pub span: String,
}

/// What a summing count adds up on each counted row: exactly one of the two.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountSum {
    /// Two timestamp fields of the counted entity, `[from, to]`: whole minutes from one to the other (a row missing
    /// either adds nothing).
    #[serde(default)]
    pub minutes_between: Option<[String; 2]>,
    /// A whole-number field of the counted entity (G-PCW-41: the places a provider offers, `capacity.slots`).
    #[serde(default)]
    pub of: Option<String>,
}

impl CountSum {
    /// The counted entity's fields the sum reads.
    pub fn fields(&self) -> impl Iterator<Item = &String> {
        self.minutes_between.iter().flatten().chain(&self.of)
    }
}

/// A whole percentage of two counts of the same blueprint (G-PCA2-1: attendance rate, present over recorded), rounded
/// to the nearest integer, null when `over` is 0. Read with the counts, under the same reader's view, so it shows
/// nothing those counts do not. Sorts and filters like a count.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RatioDecl {
    pub name: String,
    /// The numerator: a count of this blueprint.
    pub of: String,
    /// The denominator: a count of this blueprint.
    pub over: String,
    pub label: String,
}

/// How far a count fills another (G-PCW-41: a provider's pairs against the places they offer), as a level, the matching
/// module's grade (ADR 022): what is left is `over - of`, capped by `room` when `over` is not 0 (the ledger's places
/// left, which pairs the reader cannot see took too); 2 when nothing is left, 0 when `of` is 0 and every place is
/// left, 1 otherwise. An `over` of 0 reads as `over_default` (a provider who gave no capacity takes one pair). Read with
/// the counts, under the same reader's view, so it shows nothing those counts do not. Sorts and filters like a count;
/// `levels` labels each value, in order.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FillDecl {
    pub name: String,
    /// A plain count of this blueprint.
    pub of: String,
    /// A count of this blueprint, plain or summed.
    pub over: String,
    /// A count of this blueprint, plain or summed, capping what is left.
    #[serde(default)]
    pub room: Option<String>,
    /// What an `over` of 0 reads as: at least 1.
    pub over_default: u32,
    /// The labels of the levels 0, 1 and 2.
    pub levels: [String; 3],
    pub label: String,
}

/// Whole months from a date field of this record to the tenant's today (G-PCA2-1: seniority since entry), read at
/// read time (nothing stored goes stale), null when the field is. Sorts and filters like a count.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgeDecl {
    pub name: String,
    /// A date field of this record, never internal.
    pub of: String,
    pub unit: AgeUnit,
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgeUnit {
    Months,
}

/// The hop of a count through a list (G24): a guardian's children are the `children` of the guardian's memberships.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountThrough {
    pub entity: String,
    /// A uuid field of `entity` holding this record's `on`.
    pub by: String,
    /// A uuid-list field of `entity` (`schema: uuid_list`) whose items the counted rows' `by` holds.
    pub list: String,
}

/// The `display` of the first record of `entity` (in id order) whose `by` field holds this record's `on` field (its
/// id by default), read on list rows at read time under the reader's own view of `entity`: a reader who may not see
/// any such record reads null, so a lookup never shows more than the record itself would (G73: a membership's person
/// and unit). Nothing is stored, so `by` need not be unique (a person's user id on `individual`) and nothing goes
/// stale. Sortable and filterable (G-PCC-PW1: units by their site's city): the masked output is sorted, and a filter
/// term renders the same masked read, so a hidden target matches no value; a text one may be searched. Reads null for a tenant
/// with the target's module off.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LookupDecl {
    pub name: String,
    pub entity: String,
    /// A uuid field of `entity` (or its id) holding this record's `on`.
    pub by: String,
    /// The field of this record `by` holds (default: the id).
    #[serde(default)]
    pub on: Option<String>,
    /// The field of the target to show instead of its display (G130: a session's start on its participations):
    /// a plain field, never internal or json; an instant reads as RFC 3339 text in UTC.
    #[serde(default)]
    pub field: Option<String>,
    /// Whose view of the target the lookup reads under (G-PCB-15): the reader's own (default), or the kernel's
    /// (`kernel`): then whoever reads this record reads the target's display, even where they may not read the
    /// target (a session's provider reads the name of each participant). Only the display, never a `field`, and
    /// only where every field of the display is in the target's `access.summary` (checked at load).
    #[serde(default)]
    pub read: LookupRead,
    /// Who else reads the target's display, on the records that name them: narrower than `read: kernel`, with its
    /// load checks. Everyone else keeps their own view of the target.
    #[serde(default)]
    pub shown_to: Vec<ShownTo>,
    /// Shown only with the consent of the person it is about: a bool field of the target that person alone sets
    /// (`access.own_only`). With `field`, which may then be internal, and `shown_to`: only the people it names read the
    /// value, while the target's bool is true and this record is in one of `states`. Everyone else reads null here,
    /// whatever their view of the target.
    #[serde(default)]
    pub shared_by: Option<String>,
    /// The lifecycle states of this record in which a shared field shows (with `shared_by` only).
    #[serde(default)]
    pub states: Vec<String>,
    /// Which rows of the target may share it, by fields with declared options (with `shared_by` only): a person with
    /// several records shares through the one meant.
    #[serde(default, rename = "where")]
    pub where_in: BTreeMap<String, Vec<String>>,
    pub label: String,
}

/// A reader the record itself names (see [`LookupDecl::shown_to`]), by a uuid field of it holding a user id: either
/// `field` or `guardians_of`. Whoever may create such records is not one of them: they choose whom it names.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShownTo {
    /// The person in the field.
    pub field: Option<String>,
    /// A guardian (legal authority, their memberships' `children`) of the person in the field.
    pub guardians_of: Option<String>,
    /// The role they hold, and for a guardian the role the child is listed under.
    pub role: String,
    /// Only while the agency's setting lists a value (a `text_list` key).
    pub setting: Option<ListedIn>,
    /// Only from so many hours before a time of the record (an `int` key).
    pub from: Option<TimeEdge>,
    /// Only until so many days after a time of the record (an `int` key; negative: no limit). No time yet: shown.
    pub until: Option<TimeEdge>,
    /// The other ways such a record ends before its time in `until`, whose limit then counts from the earliest.
    pub over: Option<OverBefore>,
}

/// See [`ShownTo::over`]. In `state` the record is over whatever its times say: while a limit applies, the name is gone.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverBefore {
    /// A date field: its last local day, in the time zone the text field `zone` holds. None yet: no such end.
    pub last_day: String,
    pub zone: String,
    pub state: String,
}

/// See [`ShownTo::setting`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListedIn {
    pub key: String,
    pub value: String,
}

/// A time field of the record and the setting that moves it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeEdge {
    pub field: String,
    pub key: String,
}

/// See [`LookupDecl::read`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LookupRead {
    #[default]
    Caller,
    Kernel,
}

/// The labels of a list of references (G-PCA-6): `of` is a ref list (G79), and the column reads, on list rows, as a
/// JSON list of `{id, label}`, one per id in the field's order, `label` the display of that record under the
/// reader's own view of the target: null for a record the reader may not see (or a tenant with the target's module
/// off), so it never shows more than opening each record would. Read at read time like a lookup: nothing stored,
/// nothing stale. Null when the field is. Never sorted, filtered or searched.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListLabelsDecl {
    pub name: String,
    /// The ref-list field whose items are labelled.
    pub of: String,
    pub label: String,
}

impl ReadModel {
    /// The reference or ref list whose names the column `name` shows (a label or a list label).
    pub(crate) fn named(&self, name: &str) -> Option<&str> {
        (self.labels.iter().map(|l| (&l.name, &l.of)))
            .chain(self.list_labels.iter().map(|l| (&l.name, &l.of)))
            .find(|(n, _)| *n == name)
            .map(|(_, of)| of.as_str())
    }
}

impl Blueprint {
    /// Names of the declared read-model columns (labels, computed, counts, lookups, list labels), in declaration
    /// order.
    pub fn read_columns(&self) -> impl Iterator<Item = &str> {
        self.read_labels().map(|(name, _)| name)
    }
    /// The declared read-model columns, each with its label's key.
    pub fn read_labels(&self) -> impl Iterator<Item = (&str, &str)> {
        let r = &self.read_model;
        let of = |(name, label)| (String::as_str(name), String::as_str(label));
        (r.labels.iter().map(|c| (&c.name, &c.label)))
            .chain(r.computed.iter().map(|c| (&c.name, &c.label)))
            .chain(r.counts.iter().map(|c| (&c.name, &c.label)))
            .chain(r.lookups.iter().map(|c| (&c.name, &c.label)))
            .chain(r.list_labels.iter().map(|c| (&c.name, &c.label)))
            .chain(r.ratios.iter().map(|c| (&c.name, &c.label)))
            .chain(r.ages.iter().map(|c| (&c.name, &c.label)))
            .chain(r.fills.iter().map(|c| (&c.name, &c.label)))
            .map(of)
    }
    /// Whether `name` is a read-model column that sorts and filters as a count: a count, a ratio, an age or a fill.
    pub fn is_count_like(&self, name: &str) -> bool {
        let r = &self.read_model;
        r.counts.iter().any(|c| c.name == name)
            || r.ratios.iter().any(|c| c.name == name)
            || r.ages.iter().any(|c| c.name == name)
            || r.fills.iter().any(|c| c.name == name)
    }
    /// The `{field}` placeholders of the display template.
    pub fn display_fields(&self) -> Vec<&str> {
        self.display
            .as_deref()
            .map(template_fields)
            .unwrap_or_default()
    }
}

/// Placeholders of a `{field}` template, in order.
pub fn template_fields(t: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut rest = t;
    while let Some(i) = rest.find('{') {
        let after = &rest[i + 1..];
        let Some(j) = after.find('}') else { break };
        out.push(&after[..j]);
        rest = &after[j + 1..];
    }
    out
}

/// Fills a `{field}` template; a missing or null value is empty, and the result is trimmed.
pub fn render_template(t: &str, value: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = t;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let Some(j) = after.find('}') else {
            out.push_str(&rest[i..]);
            rest = "";
            break;
        };
        out.push_str(&value(&after[..j]).unwrap_or_default());
        rest = &after[j + 1..];
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}
