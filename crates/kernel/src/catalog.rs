//! Table metadata. The query builder reads it to add the tenant predicate, check fields and types, and map Cedar
//! attributes to columns; the schema generator reads it to write migrations. Pack tables come from blueprints
//! (`manifest`); the kernel's own tables (closure, trail, config, policies, contact points, outbox, jobs) are declared here.
use crate::messaging::recipient_sets::{Choice, choice};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::{Mutex, OnceLock};

use kernel_api::{ListQuery, Op, Record, Value};
use manifest::targets::{AppliesWhen, Dimension};
use manifest::{AttrKind as BpAttr, CommandDecl, FieldType, Lifecycle, LockDecl, Manifest};

/// Column types the kernel maps to and from `kernel_api::Value`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SqlType {
    Uuid,
    Text,
    Int8,
    /// `numeric(18, scale)`: a decimal field (x-decimal-field).
    Numeric(u8),
    Bool,
    Timestamptz,
    Date,
    Jsonb,
    /// The bytes of a file (kernel `files`, ADR 031): written and read by that module only, never decoded into a
    /// record value.
    Bytea,
}

impl SqlType {
    pub fn sql(self) -> &'static str {
        match self {
            SqlType::Uuid => "uuid",
            SqlType::Text => "text",
            SqlType::Int8 => "int8",
            SqlType::Numeric(s) => match s {
                0 => "numeric(18,0)",
                1 => "numeric(18,1)",
                2 => "numeric(18,2)",
                3 => "numeric(18,3)",
                4 => "numeric(18,4)",
                5 => "numeric(18,5)",
                6 => "numeric(18,6)",
                // The load refuses a scale over 6: never a narrower column that Postgres would round into.
                s => unreachable!("decimal scale {s} is over 6"),
            },
            SqlType::Bool => "boolean",
            SqlType::Timestamptz => "timestamptz",
            SqlType::Date => "date",
            SqlType::Jsonb => "jsonb",
            SqlType::Bytea => "bytea",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: &'static str,
    pub ty: SqlType,
    pub nullable: bool,
    /// Set by the kernel only (tenant column, `updated_at`); modules may not write it.
    pub kernel_owned: bool,
    /// SQL default expression (generated migrations only).
    pub default: Option<&'static str>,
    /// Declared schema of a `jsonb` column (H9), checked by the kernel on every write. Only kernel-internal
    /// columns (typed by their own code, e.g. `config_values.value` by the key's declared type) have none.
    pub schema: Option<&'static str>,
    /// SQL of a database-generated column (a blueprint's computed read-model column).
    pub generated: Option<&'static str>,
}

/// The SQL default of a blueprint `timestamp` field with `default: now` (kept for rows written outside the kernel).
pub(crate) const DEFAULT_NOW: &str = "now()";

impl Column {
    /// A kernel-owned timestamp a blueprint defaults to `now`: the kernel stamps it at insert with the request's
    /// clock (the tenant's test-clock shift included, as a command's `set: now`), never the database's `now()`.
    pub(crate) fn stamped_now(&self) -> bool {
        self.kernel_owned && self.ty == SqlType::Timestamptz && self.default == Some(DEFAULT_NOW)
    }
}

/// See [`Table::create_copy`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateCopy {
    pub field: &'static str,
    pub relation: String,
    pub from: &'static str,
}

/// How a Cedar resource attribute is read from a column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttrKind {
    /// Entity reference stored as a uuid column.
    EntityUuid,
    /// Cedar `String` from a text column.
    String,
    /// Cedar `Long` from an int8 column.
    Long,
    /// Cedar `Long` (epoch seconds) from a timestamptz column.
    EpochSeconds,
    /// Cedar `Set<String>` from a jsonb column holding a list of a closed set of values (a multi-select).
    StringSet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attr {
    pub column: &'static str,
    pub kind: AttrKind,
    /// Cedar entity type of a reference attribute (`None` for strings and numbers). Literals of another type
    /// never equal it.
    pub ent_type: Option<&'static str>,
    /// The column may be NULL: the Cedar attribute is optional, and reading it when absent is an error.
    pub nullable: bool,
    /// The people other rows put on a record (an attribute declared `through`), on the attribute itself: every such
    /// attribute has the column `id`, so the column does not say which. Never an org-unit hierarchy, so apart from
    /// `AccessMap::closures`, which say where a record sits.
    pub people: Option<Box<Closure>>,
}

/// Hierarchy answered by a closure table, or by another entity's rows (`through`): `resource.<column> in [ids]`
/// becomes a sub-select on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Closure {
    pub column: &'static str,
    pub table: &'static str,
    /// The table's column holding what the attribute holds.
    pub below: &'static str,
    /// The table's column the ids are looked up in, and their Cedar type.
    pub above: &'static str,
    pub above_type: Option<&'static str>,
    /// The table's lifecycle field and the states in which a row counts for nothing.
    pub ignored: Option<(&'static str, Vec<String>)>,
}

/// Cedar type of a `through` attribute: the people on one record.
pub const PEOPLE: &str = "People";

/// Cedar view of a table: its entity type, attributes and hierarchies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessMap {
    pub entity_type: &'static str,
    pub attrs: BTreeMap<&'static str, Attr>,
    pub closures: Vec<Closure>,
    /// Cedar type of each entity-reference attribute (schema generation).
    pub ref_types: BTreeMap<&'static str, &'static str>,
    /// Live pairs (blueprint `access.pairs`, G3): read per request into `Role::"<role>".paired`.
    pub pairs: Option<Pairs>,
}

impl AccessMap {
    /// The attributes that place a record in the org tree: those read from a column a closure answers.
    pub fn unit_attrs(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.attrs
            .iter()
            .filter(|(_, at)| self.closures.iter().any(|c| c.column == at.column))
            .map(|(name, _)| *name)
    }
}

/// Columns of a blueprint's live pairs: rows whose `by` column is the caller and whose `state` column is one of
/// `states` give their `to` column to the caller's `role`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pairs {
    pub role: &'static str,
    pub by: &'static str,
    pub to: &'static str,
    pub state: &'static str,
    pub states: Vec<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Index {
    pub name: &'static str,
    /// Column names, optionally with ` DESC`.
    pub columns: Vec<&'static str>,
    pub unique: bool,
    /// A partial index: only the rows matching the predicate are indexed (`where:` of the index declaration).
    pub partial: Option<Partial>,
}

/// The rows a partial unique index covers and the reason a write that breaks it is refused with, so a rule the
/// pack checks before the statement (two writers at once both pass it) still answers its own reason when the
/// database is the one that refuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Partial {
    /// SQL predicate over the table's own columns, rendered from literals the manifest validated.
    pub predicate: &'static str,
    /// The reason a unique violation of this index answers (409), instead of `record.duplicate`.
    pub refused: &'static str,
}

/// A table whose record rules read another one through `relation`: its rows with `on` equal to the written row's
/// `to` value depend on that row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleDependent {
    pub table: &'static str,
    pub relation: String,
    pub on: &'static str,
    pub to: &'static str,
}

/// A blueprint record rule with the kind of its declared reason (409 conflict or 422 invalid).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordRule {
    pub require: String,
    /// The rows it is about (`RuleDecl::when`).
    pub when: Option<String>,
    pub refused: String,
    pub conflict: bool,
    /// Checked only on writes that set one of these fields (`RuleDecl::on_set`); a dependent's rule only by `also_on`.
    pub on_set: Vec<String>,
    /// Asked again of the rows pointing at a related record, by relation, when these fields of it change
    /// (`RuleDecl::also_on`).
    pub also_on: BTreeMap<String, AlsoOn>,
    /// The tenant settings it reads, `settings.<name>` to the key (`RuleDecl::settings`).
    pub settings: BTreeMap<String, String>,
}

/// `manifest::AlsoOn` with catalog names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlsoOn {
    pub fields: Vec<String>,
    pub where_eq: Vec<(&'static str, String)>,
}

fn to_come(
    c: &manifest::ToCome,
    table_of: &dyn Fn(&str) -> Option<&'static str>,
) -> Option<ToCome> {
    let states =
        |w: &BTreeMap<String, String>| w.iter().map(|(f, v)| (intern(f), v.clone())).collect();
    let joined = c.joined.as_ref().and_then(|j| {
        Some(JoinedTo {
            table: table_of(&j.entity)?,
            of: intern(&j.of),
            by: intern(&j.by),
            states: states(&j.where_eq),
        })
    });
    Some(ToCome {
        refused: intern(&c.refused),
        table: table_of(&c.entity)?,
        starts: c.starts.as_deref().map(intern),
        states: states(&c.where_eq),
        by: c.by.iter().map(|f| intern(f)).collect(),
        joined,
    })
}

fn record_rule(m: &Manifest, r: &manifest::RuleDecl) -> RecordRule {
    let also_on = r.also_on.iter().map(|(rel, a)| {
        let where_eq = a.where_eq.iter().map(|(k, v)| (intern(k), v.clone()));
        let a = AlsoOn {
            fields: a.fields.clone(),
            where_eq: where_eq.collect(),
        };
        (rel.clone(), a)
    });
    RecordRule {
        require: r.require.clone(),
        when: r.when.clone(),
        refused: r.refused.clone(),
        conflict: m.reason(&r.refused).is_some_and(|d| d.status == 409),
        on_set: r.on_set.clone(),
        also_on: also_on.collect(),
        settings: r.settings.clone(),
    }
}

impl RecordRule {
    /// Asked again when a record it reads through `relation` changes: an invariant, or a rule that says so.
    pub fn asked_through(&self, relation: &str) -> bool {
        self.invariant() || self.also_on.contains_key(relation)
    }
    /// An invariant (no `on_set`): checked again when a related record changes.
    pub fn invariant(&self) -> bool {
        self.on_set.is_empty()
    }
    /// Whether this write is checked by the rule: `written` is `None` for a create (every field is set).
    pub fn applies(&self, written: Option<&BTreeSet<String>>) -> bool {
        match written {
            _ if self.on_set.is_empty() => true,
            None => true,
            Some(w) => self.on_set.iter().any(|f| w.contains(f)),
        }
    }
}

/// A blueprint's overlap rule (`ConflictDecl`), with catalog names. See `conflicts.rs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflicts {
    pub starts: &'static str,
    pub ends: &'static str,
    pub over: Vec<&'static str>,
    pub ignore_states: Vec<String>,
    /// Same-entity reference naming a record's group (`ConflictDecl::group`, `group_shares`).
    pub group: Option<&'static str>,
    pub group_shares: Vec<&'static str>,
    pub roster: Option<ConflictRoster>,
    pub refused: String,
}

/// `manifest::ConflictRoster`, with catalog names; `entity` names the clash in a refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictRoster {
    pub entity: &'static str,
    pub table: &'static str,
    pub by: &'static str,
    pub party: &'static str,
    pub field: &'static str,
    pub values: Vec<String>,
    pub with: Vec<&'static str>,
    /// The lifecycle field of `table` and the states in which its person takes no slot.
    pub ignored: Option<(&'static str, Vec<String>)>,
}

/// A list of references (`refs`): the target table, and the fixed values its targets must hold (`ref_where`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefList {
    pub target: String,
    pub r#where: Vec<(&'static str, String)>,
}

/// A text field stored short (blueprint `shorten`, kernel `shorten`), with catalog names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shorten {
    pub field: &'static str,
    pub with: Vec<&'static str>,
    pub when: Vec<(&'static str, String)>,
    pub by: &'static str,
    /// The value `by` takes when a create leaves it out (a closed list with a default).
    pub by_default: Option<String>,
    /// The options of `by` and of each `when` field: any other value is refused when the row is written.
    pub options: BTreeMap<&'static str, Vec<String>>,
    /// Config keys: the values that shorten, the letters kept, a record holding both kinds of value.
    pub values: String,
    pub letters: String,
    pub mixed: Option<String>,
    pub refused: String,
}

/// `access.self_update.until` (k-onboarding-own-answers): `fields` are the person's only while `set` holds no
/// value, and only those the agency lists under the `text_list` key `open` (every one without it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UntilGrant {
    pub set: &'static str,
    pub fields: Vec<&'static str>,
    pub open: Option<String>,
}

/// `access.person_status` of a blueprint (k-access-end): the person's column, the status column and its closed
/// values, and the kind column with the roles each kind carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonStatusDecl {
    pub by: &'static str,
    pub field: &'static str,
    pub closed: Vec<String>,
    pub kind: &'static str,
    pub roles: Vec<(String, Vec<String>)>,
    /// `access.person_rights` (k-tutor-creates-pupil): each right's `bool` column, the kinds whose records give it and
    /// the roles that carry it.
    pub rights: Vec<PersonRightDecl>,
    /// The value an erase sets, and what refuses it (ADR 048).
    pub erase_to: String,
    pub to_come: Option<ToCome>,
    /// What refuses that someone sets `erase_to` (`manifest::PersonStatus::open`).
    pub open: Vec<ToCome>,
    /// `access.same_person`: the columns a person the kernel brings in must not share with a record the caller sees.
    pub same: Vec<&'static str>,
}

/// One right of `access.person_rights`: see [`PersonStatusDecl::rights`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonRightDecl {
    pub field: &'static str,
    pub kinds: Vec<String>,
    pub roles: Vec<String>,
}

/// `person_status.erase.to_come` (see `manifest::ToCome`), with catalog names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToCome {
    pub refused: &'static str,
    pub table: &'static str,
    pub starts: Option<&'static str>,
    pub states: Vec<(&'static str, String)>,
    pub by: Vec<&'static str>,
    pub joined: Option<JoinedTo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinedTo {
    pub table: &'static str,
    pub of: &'static str,
    pub by: &'static str,
    pub states: Vec<(&'static str, String)>,
}

/// `unique_contacts` (see `manifest::UniqueContactsDecl`), with catalog names: a row of `links` says that the person
/// `by` is the guardian of the people in `list`, each named by this table's `on`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UniqueContacts {
    pub fields: Vec<(&'static str, manifest::ContactKind)>,
    /// The timestamp of each contact's proof (`proven`), by contact field.
    pub proven: BTreeMap<&'static str, &'static str>,
    pub setting: String,
    /// The field that says whose contacts are free for others, and the setting that lists its values.
    pub free: Option<(&'static str, String)>,
    pub on: &'static str,
    pub links: &'static str,
    pub by: &'static str,
    pub list: &'static str,
    pub r#where: Vec<(&'static str, String)>,
    pub refused: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub name: &'static str,
    /// Every tenant table has one; the builder always binds it.
    pub tenant_column: &'static str,
    pub id_column: &'static str,
    pub columns: Vec<Column>,
    /// Modules may reach it through `Records`. Internal tables (closures, trail) are kernel-only.
    pub exposed: bool,
    /// Without an access map an exposed table is refused (fail closed).
    pub access: Option<AccessMap>,
    pub primary_key: Vec<&'static str>,
    /// Hash-partitioned by tenant (16 partitions).
    pub partitioned: bool,
    pub indexes: Vec<Index>,
    /// State machine of the lifecycle field (blueprint), enforced by the kernel on every write. With variants it
    /// holds the shared states and field; each record runs its variant's lifecycle ([`Table::lifecycle_of`]).
    pub lifecycle: Option<Lifecycle>,
    /// Lifecycle variants (ADR 018), chosen by fields fixed at creation.
    pub variants: Option<Variants>,
    /// Named commands (blueprint).
    pub commands: BTreeMap<String, CommandDecl>,
    /// The choice each command that `honours` one reads, by command.
    pub(crate) honours: BTreeMap<String, Choice>,
    /// Records guards and locks may read (blueprint `relations`), by name.
    pub relations: BTreeMap<String, Relation>,
    /// Instants guards may read (blueprint `instants`): a field plus or minus a declared setting.
    pub instants: Vec<manifest::InstantDecl>,
    /// What a write of a record does to the records its relations link (blueprint `cascades`, planning step 8).
    pub cascades: Vec<manifest::CascadeDecl>,
    /// Field locks (blueprint), enforced on every update and command.
    pub locks: Vec<LockDecl>,
    /// Form rules (blueprint `form_rules`, ADR 033), applied by [`crate::form_rules`] on every write.
    pub form: crate::form_rules::Form,
    /// Fields that follow a related record (blueprint `follows`, ADR 046), applied by [`crate::follows`].
    pub follows: Vec<crate::follows::Follow>,
    /// Entries of other tables, or of this one, that follow records of this table.
    pub followed: Vec<crate::follows::Followed>,
    /// Value rules per field (blueprint), checked on every write.
    pub rules: BTreeMap<&'static str, manifest::FieldRules>,
    /// Record rules (blueprint `rules`), checked on the written row of every create, update and command.
    pub record_rules: Vec<RecordRule>,
    /// Text fields stored short (blueprint `shorten`), on the row of every create and update.
    pub shorten: Vec<Shorten>,
    /// Codes read from another field (blueprint `coded`), on every create and update.
    pub coded: Vec<manifest::CodedDecl>,
    /// Numbers a create that names none takes after the others' (blueprint `goes_last`, kernel `placed`).
    pub goes_last: Vec<crate::placed::GoesLast>,
    /// The most records of one sort (blueprint `at_most`, kernel `placed`).
    pub at_most: Vec<manifest::AtMostDecl>,
    /// Fields an update empties when it makes a condition true (blueprint `clears`).
    pub clears: Vec<manifest::ClearsDecl>,
    /// Where a change of a closed list ends (blueprint `lands`).
    pub lands: Vec<manifest::LandsDecl>,
    /// Contacts kept to one person each (blueprint `unique_contacts`, kernel `contacts`).
    pub unique_contacts: Option<UniqueContacts>,
    /// What a sign-up opened at once creates (blueprint `open`, kernel `identity::signup_open`), and the table of its
    /// record.
    pub open: Option<(manifest::SignupOpenDecl, &'static str)>,
    /// Fields whose old and new value stay in the trail, and the key naming who reads them (blueprint `history`).
    pub history: Option<manifest::HistoryDecl>,
    /// What makes an imported row a duplicate (blueprint `import`, kernel `bulk`).
    pub import: Option<manifest::ImportDecl>,
    /// Records whose record rules read this table through a relation: when a row here is written, their rules are
    /// checked again in the same transaction (a cross-record rule holds whichever side is written).
    pub rule_dependents: Vec<RuleDependent>,
    /// Overlap rule (blueprint `conflicts`), checked on the written row of every create, update and command.
    pub conflicts: Option<Conflicts>,
    /// Generic list contract: searchable, filterable and sortable fields (blueprint).
    pub list: manifest::ListDecl,
    /// Reference fields → target table: checked on every write against the caller's view of the target.
    pub refs: BTreeMap<&'static str, String>,
    /// Reference fields whose target the writer must be able to change (`ref_edit`), not only see.
    pub ref_edit: Vec<&'static str>,
    /// Reference fields that a create, or a command on the person's own record, may point at a unit of the writer's
    /// own memberships (`ref_member`).
    pub ref_member: Vec<&'static str>,
    /// References whose target's org unit must cover this record's (`ref_covers`), checked when either side is
    /// written.
    pub ref_covers: Vec<RefCover>,
    /// Lists of references (`refs`, G79): field → target table and the values its targets must hold (`ref_where`).
    /// Each id is checked on every write against the caller's view of the target, as a `ref` is.
    pub ref_lists: BTreeMap<&'static str, RefList>,
    /// Fixed values the target of a single reference must hold (`ref_where`, G88: a level is a reference item of
    /// kind level), checked with the target's visibility on every write.
    pub ref_where: BTreeMap<&'static str, Vec<(&'static str, String)>>,
    /// Which targets a reference field takes given the rest of the record (blueprint `source`, ADR 035).
    pub sources: BTreeMap<&'static str, crate::sources::Source>,
    /// Fields a plain update may set (`None`: any writable field).
    pub update_fields: Option<Vec<String>>,
    /// The ones a person sets on the records edge (`update.edge_fields`, else the same): the `edit` flag is about them.
    pub edge_fields: Option<Vec<String>>,
    /// Fields a create may set (`None`: any writable field).
    pub create_fields: Option<Vec<String>>,
    /// The create is a module's (`create.module_only`): no generic path makes one (`record.module_only`).
    pub create_module_only: bool,
    /// The update is a module's (`update.module_only`): no generic path, a bulk update included, writes it.
    pub update_module_only: bool,
    /// Which roles create which kind of record (`create.by_role`, kernel `creators`).
    pub create_by_role: Option<manifest::CreateByRole>,
    /// Roles that create one only beside the record it belongs to (`create.beside`, kernel `doers`).
    pub create_beside: Option<manifest::CreateBeside>,
    /// Who reads a record about a person, as the agency lists it (blueprint `access.readers`, kernel `readers`).
    pub readers: Option<Readers>,
    /// Which roles do what with which kind of record, as the agency lists them (blueprint `access.doers`, kernel `doers`).
    pub doers: Option<crate::doers::Doers>,
    /// One-to-one children a client creates with this record in one step (`create.with`): `(entity, table, by)`.
    pub create_with: Vec<(&'static str, &'static str, &'static str)>,
    /// Fields a create copies from its parent when it leaves them out (blueprint `create.copy`, G30): this
    /// table's field, the relation (a single `read: kernel` link) and the parent's field.
    pub create_copy: Vec<CreateCopy>,
    /// Fields a create sets to the caller (blueprint `create.as_caller`, G35): see `self_edit::as_caller`.
    pub create_as_caller: Vec<&'static str>,
    /// Fields a create never sets to the caller (blueprint `create.not_caller`): see `self_edit::not_caller`.
    pub create_not_caller: Vec<&'static str>,
    /// Fields a create stamps from a tenant's setting (blueprint `create.from_settings`): see `config::stamp_settings`.
    pub create_from_settings: Vec<(&'static str, String)>,
    /// Fields only the roles a setting lists may set (blueprint `access.set_by`): field, key.
    pub set_by: Vec<(String, String)>,
    /// Fields only the row's own person changes (blueprint `access.own_only`), a part of `self_update`'s.
    pub own_only: Vec<&'static str>,
    /// Multi-selects that take only the values a setting lists (blueprint `access.values_from`): field, key.
    pub values_from: Vec<(String, String)>,
    /// Display template of this table's records where others reference them (`{field}` placeholders).
    pub display: Option<String>,
    /// Reference label columns of this table (H8), set by the kernel from the target's display.
    pub labels: Vec<LabelCol>,
    /// Fields shown only to readers Cedar permits `view_internal` on the row (blueprint `access.internal`).
    pub internal: Vec<&'static str>,
    /// The part it plays for the fields a tenant adds (ADR 038), with its entity's name.
    pub tenant_fields: Option<(manifest::tenant_fields::TenantFields, &'static str)>,
    /// The entity's name when an agency may write form rules on it (blueprint `agency_rules: open`, ADR 033).
    pub agency_rules: Option<&'static str>,
    /// Internal fields the row's own person reads too (`access.self_view`): the person attribute and the fields.
    pub self_view: Option<(&'static str, Vec<&'static str>)>,
    /// Internal fields a guardian reads of their child's row too (`access.guardian_view`): the person attribute and
    /// the fields.
    pub guardian_view: Option<(&'static str, Vec<&'static str>)>,
    /// Internal fields that say how to reach the row's person (`access.contact_view`), read under `view_contact` too.
    pub contact_view: Vec<&'static str>,
    /// The fields a reader who may only `view_summary` a row reads (`access.summary`, G41): see `masks::read_view`.
    pub summary: Vec<&'static str>,
    /// `access.summary_beside`: see [`crate::masks::ReadView::refuses`].
    pub summary_beside: bool,
    /// Fields the row's own person may change themself (`access.self_update`): the person attribute and the fields.
    pub self_update: Option<(&'static str, Vec<&'static str>)>,
    /// `access.self_update.module_fields`: fields the row's own person changes themself through a module-only
    /// command alone. Its self-edit check takes them with `self_update`'s; a plain update's does not.
    pub self_update_module: Vec<&'static str>,
    /// Fields a guardian may change on their child's row (`access.guardian_update`): the person attribute and the
    /// fields.
    pub guardian_update: Option<(&'static str, Vec<&'static str>)>,
    /// `access.self_update.until`: the person's fields that close once a column is set.
    pub self_update_until: Option<UntilGrant>,
    /// The statuses that close a person's access (`access.person_status`, k-access-end).
    pub person_status: Option<PersonStatusDecl>,
    /// Label columns of other tables that copy this table's display: rewritten when a record here changes.
    pub label_dependents: Vec<LabelDependent>,
    /// Counts of related records (read model), computed per request under the caller's view of the related table.
    pub counts: Vec<CountCol>,
    /// Lookups (read model, G73): the display of a related record, computed per request under the caller's view of
    /// the related table, on list rows.
    pub lookups: Vec<LookupCol>,
    /// Child rows a list filters by with `exists` (G-PCW-18, blueprint `list.related`).
    pub related: Vec<RelatedCol>,
    /// The nodes of a kernel closure (blueprint `tree`): a create adds the node's closure rows (kernel `tree`).
    pub tree: Option<Tree>,
    /// The `file` fields and what each takes (ADR 031): written by the files port only (kernel `files`).
    pub files: BTreeMap<&'static str, manifest::FileDecl>,
    /// Each way a record belongs to a person and what goes when they are erased (ADR 048, kernel `erase`).
    pub erase: Vec<crate::erase::Way>,
    /// Every field that names a person, one a way of the block leaves in place included.
    pub names_people: Vec<&'static str>,
}

/// Records that are the nodes of a closure: `parent` names the parent node, fixed once created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tree {
    pub closure: &'static str,
    pub parent: &'static str,
}

/// `field` points at a row of `target` whose `target_unit` is this record's `unit` or one of its ancestors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefCover {
    pub field: &'static str,
    pub target: &'static str,
    pub target_unit: &'static str,
    pub unit: &'static str,
}

/// A stored reference label: `column` holds the display of the record `of` points at, in table `target`, or its
/// `field` where the label copies one field (G61).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelCol {
    pub column: &'static str,
    pub of: &'static str,
    pub target: &'static str,
    pub field: Option<&'static str>,
    /// Shown under the kernel's view of `target` (G-PCB-17: `read: kernel`), not the reader's: its display only.
    pub kernel: bool,
}

/// `table.column` copies the display (or `field`) of the record its `of` field points at (the table holding this
/// entry).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelDependent {
    pub table: &'static str,
    pub column: &'static str,
    pub of: &'static str,
    pub field: Option<&'static str>,
}

/// `name` = the display of the first row of `table` (in id order) whose `by` column holds this record's `on` column
/// (its id by default), among the rows the reader sees.
/// `access.readers` (see `manifest::ReadersDecl`): `of` names a row of `table`, whose choice `by` picks the lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Readers {
    pub of: &'static str,
    pub table: &'static str,
    pub by: &'static str,
    /// Every option of `by`.
    pub options: Vec<String>,
    pub unset: String,
    pub roles: String,
    pub lists: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupCol {
    pub name: &'static str,
    pub table: &'static str,
    pub by: &'static str,
    pub on: Option<&'static str>,
    /// The target's field shown instead of its display (G130); `None`: the display.
    pub field: Option<&'static str>,
    /// The value's type: the field's own (G-PCC-PW1: a number sorts and filters as a number), text for the display
    /// and for an instant (RFC 3339 in UTC, G130).
    pub ty: SqlType,
    /// The field is an instant: shown as text, filtered as the instant it is.
    pub instant: bool,
    /// List labels (G-PCA-6): `by` is a ref list of this record (`on` unused), and `name` the `{id, label}` of each
    /// of its items, a label the display of that row of `table` among the rows the reader sees.
    pub list: bool,
    /// Read under the kernel's view of `table` (G-PCB-15: `read: kernel`), not the reader's: its display only.
    pub kernel: bool,
    /// Who else reads the display of `table`, whatever their view of it.
    pub shown_to: Vec<ShownCol>,
    /// Shown to `shown_to` alone, with the consent of the person it is about.
    pub shared: Option<SharedCol>,
    /// `field` is internal to `table` (G-PCW-8: a membership's person's email), not shared: each row shows it only where
    /// the reader reads it on that row of `table` as staff (`view_internal`, or `view_contact` for a contact field).
    pub internal: bool,
}

/// A lookup's `shared_by`: its field shows while `by` of the looked-up row is true and `state` of the listed row is one
/// of `states`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedCol {
    pub by: &'static str,
    pub state: &'static str,
    pub states: Vec<String>,
    /// The looked-up rows it is read from: each column holds one of its values.
    pub where_in: Vec<(&'static str, Vec<String>)>,
}

/// A reader a record names (`shown_to`): `column` holds them, or with `guardian` a child their `role` lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownCol {
    pub column: &'static str,
    pub role: String,
    pub guardian: bool,
    /// Only while this setting lists this value.
    pub setting: Option<(String, String)>,
    /// Only from the setting's hours before this time of the record.
    pub from: Option<(&'static str, String)>,
    /// Only until the setting's days after this time of the record.
    pub until: Option<(&'static str, String)>,
    /// With `until`: how else the record ends.
    pub over: Option<OverCols>,
}

/// The record is also over after the local day in `last_day` (in the time zone `zone` holds), and while `status` is
/// `state`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverCols {
    pub last_day: &'static str,
    pub zone: &'static str,
    pub status: &'static str,
    pub state: String,
}

/// Child rows a list filters by (G-PCW-18): the rows of `table` whose `by` column holds this record's `on` column
/// (its id by default) and whose `where_in` columns hold one of the listed values; a filter's conditions on them name
/// only `fields` (filterable plain fields, never internal: checked at load).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelatedCol {
    pub name: &'static str,
    pub table: &'static str,
    pub by: &'static str,
    pub on: Option<&'static str>,
    pub where_in: Vec<(&'static str, Vec<String>)>,
    pub fields: Vec<&'static str>,
    /// The child table (`table`), filled once every table is built.
    pub child: Option<Box<Table>>,
}

/// `name` = the number of rows of `table` whose `by` column holds this record's `on` column (its id by default),
/// and, with `where_in`, whose columns hold one of the listed values (`None`: no value, `IS NULL`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountCol {
    pub name: &'static str,
    pub table: &'static str,
    pub by: &'static str,
    /// This record's column `by` holds (`None`: the id column).
    pub on: Option<&'static str>,
    pub where_in: Vec<(&'static str, Vec<Option<String>>)>,
    /// The column of `table` that must be in the tenant's today or later.
    pub from_today: Option<&'static str>,
    /// The column of `table` that must be in a span of the agency's calendar (its place in `CALENDAR_SPANS`).
    pub in_span: Option<(&'static str, usize)>,
    /// Instead of `on`: this record's list of units, `by` one of them or below one.
    pub within: Option<&'static str>,
    /// Whole-number columns of `table` and the least each may hold.
    pub at_least: Vec<(&'static str, i64)>,
    pub meets: Option<MeetsCol>,
    /// The table of the record each counted row belongs to, the column that names it, and what it must hold.
    pub belongs_to: Option<BelongsToCol>,
    /// Counted through a list (G24): `by` holds an item of `list` on the rows of `table` whose `by` holds `on`.
    pub through: Option<ThroughCol>,
    /// What the column reads (G-PCA2-1): the rows' number, a sum over them, a ratio of two counts, an age.
    pub measure: Measure,
}

/// See `manifest::CountBelongsTo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BelongsToCol {
    pub table: &'static str,
    pub on: &'static str,
    pub where_in: Vec<(&'static str, Vec<Option<String>>)>,
}

/// The value of a read-model count column. A ratio, a fill or an age has no related table of its own: its `table` is the
/// listed table itself and its `by` the id, never read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Measure {
    Rows,
    /// Whole minutes from `from` to `to` (timestamps of the counted table), summed over the counted rows.
    SumMinutes {
        from: &'static str,
        to: &'static str,
    },
    /// The sum of a whole-number column `of` of the counted rows, 0 when there is none (G-PCW-41).
    SumOf {
        of: &'static str,
    },
    /// How far the count `of` fills the count `over`, what is left capped by the count `room` (G-PCW-41, the matching
    /// module's grade): 2 when nothing is left, 0 when `of` is 0 and every place is, else 1; an `over` of 0 reads as
    /// `over_default` (and no cap).
    Fill {
        of: &'static str,
        over: &'static str,
        room: Option<&'static str>,
        over_default: u32,
    },
    /// `of` over `over` (two counts of the same table) as a whole percentage, null when `over` is 0.
    Ratio {
        of: &'static str,
        over: &'static str,
    },
    /// Whole days from the listed row's date column `from` to the earliest `to` of the counted rows, at least 0, null
    /// when either is missing.
    DaysToFirst {
        from: &'static str,
        to: &'static str,
    },
    /// Whole months from the listed row's date column `of` to the tenant's today, null when it holds none.
    MonthsSince {
        of: &'static str,
    },
    /// The distinct values of `of` (a uuid column of the counted rows) and of the listed row's own uuid columns
    /// `with`, nulls left out (G-PCB-19).
    Distinct {
        of: &'static str,
        with: Vec<&'static str>,
    },
}

/// The hop of a count through a uuid list (G24).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThroughCol {
    pub table: &'static str,
    pub by: &'static str,
    pub list: &'static str,
}

/// The windows a count compares (`CountMeets`): the counted row's person's, and the listed row's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeetsCol {
    pub table: &'static str,
    pub by: &'static str,
    pub where_in: Vec<(&'static str, Vec<String>)>,
    pub same: Vec<&'static str>,
    pub holds: [&'static str; 2],
    pub days: [&'static str; 2],
    pub person: Option<PersonCol>,
}

/// The record of a counted person: a row of `table` whose `by` is them, holding `where_in`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonCol {
    pub table: &'static str,
    pub by: &'static str,
    pub where_in: Vec<(&'static str, Vec<String>)>,
}

/// `related.<name>`: rows of `table` whose `to` column equals this record's `on` column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relation {
    pub table: &'static str,
    pub on: &'static str,
    pub to: &'static str,
    pub many: bool,
    /// Read with the kernel's rights for guards, locks and rules (`read: kernel`, a fixed parent link).
    pub kernel_read: bool,
    /// Only the rows the caller sees, hidden ones neither refusing nor counting (`read: visible`, record rules
    /// asking whether a visible row exists; checked at load).
    pub visible: bool,
    /// Read whoever writes, and only these fields of the record (`read: facts`, checked at load); empty: not one.
    pub facts: Vec<&'static str>,
    /// Narrowing conditions (`where`): a target column equal to a text literal.
    pub where_eq: Vec<(&'static str, String)>,
    /// Narrowing conditions (`also`): a target column equal to a column of the reading record.
    pub also: Vec<(&'static str, &'static str)>,
    /// A hop through a list (`through`, G78): the keys `to` takes come from rows of another table, see
    /// `Kernel::relation_lookups`.
    pub through: Option<RelThrough>,
}

/// See [`Relation::through`] (`manifest::RelationThrough`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelThrough {
    pub table: &'static str,
    pub by: &'static str,
    pub list: &'static str,
    pub reverse: bool,
    pub where_eq: Vec<(&'static str, String)>,
}

impl Relation {
    /// The one lookup of the records this relation reaches from `rec`: `to` equal to `rec.on`, and every narrowing
    /// condition. Every read of a relation (guards and rules, row flags, field masks, cascades) starts here, so they
    /// all read the same rows. `None` when `on` or a narrowing field of `rec` is null: no record is related. A
    /// relation with a hop (`through`) has no one lookup: `Kernel::relation_lookups` reads the hop first (`None`
    /// here, so a reader that skips the hop finds nothing).
    pub(crate) fn lookup(&self, rec: &Record) -> Option<ListQuery> {
        if self.through.is_some() {
            return None;
        }
        match rec.get(self.on) {
            // A list of ids has a lookup for each: `Relation::lookups`.
            None | Some(Value::Null | Value::Json(_)) => None,
            Some(v) => self.lookup_of(rec, v.clone()),
        }
    }

    /// The lookups of a relation without a hop: its one lookup, or one for each id of the list `on` holds.
    pub(crate) fn lookups(&self, rec: &Record) -> Vec<ListQuery> {
        let Some(Value::Json(serde_json::Value::Array(ids))) = rec.get(self.on) else {
            return self.lookup(rec).into_iter().collect();
        };
        let ids: BTreeSet<uuid::Uuid> = (ids.iter())
            .filter_map(|i| i.as_str().and_then(|x| x.parse().ok()))
            .collect();
        (ids.into_iter())
            .filter_map(|i| self.lookup_of(rec, Value::Uuid(i)))
            .collect()
    }

    fn lookup_of(&self, rec: &Record, key: Value) -> Option<ListQuery> {
        let present = |c: &str| rec.get(c).filter(|v| **v != Value::Null).cloned();
        let mut q = ListQuery::default().filter(self.to, Op::Eq, key);
        for (tc, lit) in &self.where_eq {
            q = q.filter(tc, Op::Eq, Value::Text(lit.clone()));
        }
        for (tc, own) in &self.also {
            q = q.filter(tc, Op::Eq, present(own)?);
        }
        Some(q)
    }
}

impl Table {
    pub fn column(&self, name: &str) -> Option<&Column> {
        self.columns.iter().find(|c| c.name == name)
    }
}

/// Lifecycle variants of a table, compiled from the blueprint (validated at load: every value combination of the
/// `by` fields finds exactly one variant).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variants {
    /// Dimension, the field that gives it, and the field's default (used at create when the field is not given).
    pub by: Vec<(Dimension, &'static str, Option<String>)>,
    pub list: Vec<VariantRun>,
}

/// One variant: its condition and the lifecycle it runs (base plus its own).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantRun {
    pub when: AppliesWhen,
    pub lifecycle: Lifecycle,
}

impl Variants {
    fn compile(b: &manifest::Blueprint) -> Option<Self> {
        b.variants.as_ref()?;
        let by = b
            .variant_fields()
            .into_iter()
            .map(|(d, f)| {
                let default = b.field(f).and_then(|x| match &x.default {
                    Some(serde_yaml_ng::Value::String(s)) => Some(s.clone()),
                    _ => None,
                });
                (d, intern(f), default)
            })
            .collect();
        let list = b
            .variants
            .iter()
            .flat_map(|v| v.list.iter())
            .filter_map(|v| {
                let mut t = manifest::targets::Targets::default();
                for (d, x) in v.applies_when.conditions() {
                    t.set(d, x);
                }
                let c = b.variant_for(&t).ok().flatten()?;
                Some(VariantRun {
                    when: v.applies_when.clone(),
                    lifecycle: c.lifecycle,
                })
            })
            .collect();
        Some(Variants { by, list })
    }

    /// The variant of a record whose fixed fields read `value` (absent: the field's default).
    pub fn of<'v>(&self, value: impl Fn(&str) -> Option<&'v str>) -> Option<&VariantRun> {
        let mut t = manifest::targets::Targets::default();
        for (d, f, default) in &self.by {
            if let Some(v) = value(f).or(default.as_deref()) {
                t.set(*d, v);
            }
        }
        let idx: Vec<usize> = (0..self.list.len()).collect();
        let entries: Vec<manifest::targets::Entry<'_, usize>> = self
            .list
            .iter()
            .zip(&idx)
            .map(|(v, i)| manifest::targets::Entry {
                when: &v.when,
                value: i,
            })
            .collect();
        let i = manifest::targets::resolve(&entries, &t).ok().flatten()?;
        self.list.get(*i)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    /// Migration order: kernel tables first, then the pack's in `pack.yaml` order.
    order: Vec<&'static str>,
    tables: BTreeMap<&'static str, Table>,
    /// The pack's declared json schemas (H9).
    schemas: BTreeMap<String, manifest::JsonSchema>,
    /// The most an agency may give away through its policy overlay.
    pub(crate) offers: Vec<manifest::grants::Offer>,
}

/// Interns names read from blueprints. Catalogs are built a handful of times per process (one per pack load),
/// and every name is kept once, so memory stays bounded while the builder keeps `&'static str` names.
pub(crate) fn intern(s: &str) -> &'static str {
    static NAMES: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut set = NAMES
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    if let Some(n) = set.get(s) {
        return n;
    }
    let n: &'static str = Box::leak(s.to_string().into_boxed_str());
    set.insert(n);
    n
}

fn col(name: &'static str, ty: SqlType, nullable: bool) -> Column {
    Column {
        name,
        ty,
        nullable,
        kernel_owned: false,
        default: None,
        schema: None,
        generated: None,
    }
}

fn kernel_col(name: &'static str, ty: SqlType, default: Option<&'static str>) -> Column {
    Column {
        name,
        ty,
        nullable: false,
        kernel_owned: true,
        default,
        schema: None,
        generated: None,
    }
}

fn internal(
    name: &'static str,
    id: &'static str,
    columns: Vec<Column>,
    pk: Vec<&'static str>,
    indexes: Vec<Index>,
) -> Table {
    Table {
        name,
        tenant_column: "tenant_id",
        id_column: id,
        columns,
        exposed: false,
        access: None,
        primary_key: pk,
        partitioned: false,
        indexes,
        lifecycle: None,
        variants: None,
        commands: BTreeMap::new(),
        relations: BTreeMap::new(),
        instants: vec![],
        cascades: vec![],
        locks: vec![],
        shorten: vec![],
        coded: vec![],
        goes_last: vec![],
        at_most: vec![],
        clears: vec![],
        lands: vec![],
        unique_contacts: None,
        honours: BTreeMap::new(),
        open: None,
        history: None,
        import: None,
        form: Default::default(),
        follows: vec![],
        followed: vec![],
        record_rules: vec![],
        rule_dependents: vec![],
        conflicts: None,
        rules: BTreeMap::new(),
        list: manifest::ListDecl::default(),
        refs: BTreeMap::new(),
        ref_edit: vec![],
        ref_member: vec![],
        ref_covers: vec![],
        ref_lists: BTreeMap::new(),
        ref_where: BTreeMap::new(),
        sources: BTreeMap::new(),
        update_fields: None,
        edge_fields: None,
        create_fields: None,
        create_with: vec![],
        create_module_only: false,
        update_module_only: false,
        create_by_role: None,
        create_beside: None,
        readers: None,
        doers: None,
        create_copy: vec![],
        create_as_caller: vec![],
        create_not_caller: vec![],
        create_from_settings: vec![],
        set_by: vec![],
        own_only: vec![],
        values_from: vec![],
        display: None,
        labels: vec![],
        internal: vec![],
        tenant_fields: None,
        agency_rules: None,
        self_view: None,
        guardian_view: None,
        contact_view: vec![],
        person_status: None,
        summary: vec![],
        summary_beside: false,
        self_update: None,
        self_update_module: Vec::new(),
        guardian_update: None,
        self_update_until: None,
        label_dependents: vec![],
        counts: vec![],
        lookups: vec![],
        related: vec![],
        tree: None,
        files: BTreeMap::new(),
        erase: vec![],
        names_people: vec![],
    }
}

/// The kernel's own tenant tables.
pub(crate) fn kernel_tables() -> Vec<Table> {
    use SqlType::*;
    let t = || kernel_col("tenant_id", Uuid, None);
    vec![
        // Org tree closure (self links included): answers Cedar `in` on the org hierarchy (ADR 004).
        internal(
            "org_closure",
            "descendant",
            vec![
                t(),
                col("ancestor", Uuid, false),
                col("descendant", Uuid, false),
            ],
            vec!["tenant_id", "ancestor", "descendant"],
            vec![],
        ),
        // Every write: who acted, for whom, why, and the state change (domain model: Event / Trail).
        internal(
            "trail",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("entity", Text, false),
                col("record_id", Uuid, false),
                col("action", Text, false),
                col("actor_id", Uuid, false),
                col("subject_id", Uuid, false),
                col("cause", Text, false),
                col("from_state", Text, true),
                col("to_state", Text, true),
                // The command's declared inputs as given (a reason, a detail), null for plain writes.
                col("inputs", Jsonb, true),
                // The old and the new value of the fields a blueprint keeps (`history`): `{field: [old, new]}`.
                col("changes", Jsonb, true),
                Column {
                    default: Some("now()"),
                    ..col("at", Timestamptz, false)
                },
            ],
            vec!["tenant_id", "id"],
            vec![
                Index {
                    name: "trail_record",
                    columns: vec!["tenant_id", "record_id"],
                    unique: false,
                    partial: None,
                },
                // The newest changes of all records of an entity (`histories`).
                Index {
                    name: "trail_entity_at",
                    columns: vec!["tenant_id", "entity", "at"],
                    unique: false,
                    partial: None,
                },
            ],
        ),
        // Tenant overlay of declared config keys (ADR 011, 024).
        internal(
            "config_values",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("key", Text, false),
                col("value", Jsonb, false),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "config_values_key",
                columns: vec!["tenant_id", "key"],
                unique: true,
                partial: None,
            }],
        ),
        // The version of a tenant's settings (its `config_values`): one row per tenant, one more on every change
        // of a tenant value. `PATCH /v1/settings` compares it on the row locked `FOR UPDATE` (409 when stale).
        internal(
            "config_versions",
            "id",
            vec![t(), col("id", Uuid, false), col("version", Int8, false)],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "config_versions_tenant",
                columns: vec!["tenant_id"],
                unique: true,
                partial: None,
            }],
        ),
        // bo-screens: tenant screen overlays (ADR 030, `ui_overlays`): one row per tenant, the draft and live
        // `screen-overlays/1` documents and their version (compared on every save and publish).
        internal(
            "ui_overlays",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("draft", Jsonb, false),
                col("live", Jsonb, false),
                col("version", Int8, false),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "ui_overlays_tenant",
                columns: vec!["tenant_id"],
                unique: true,
                partial: None,
            }],
        ),
        // end bo-screens
        // A tenant's config draft (ADR 029 decision 6, `config_versions` module): at most one per tenant, the
        // settings version it was started from and its changes by key (`null` removes a tenant value).
        internal(
            "config_drafts",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("base_version", Int8, false),
                col("changes", Jsonb, false),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "config_drafts_tenant",
                columns: vec!["tenant_id"],
                unique: true,
                partial: None,
            }],
        ),
        // Published tenant config (ADR 029 decision 6): the whole tenant overlay at each version a publish or a
        // restore wrote, with its reason. Written once, never updated: a restore is a new row.
        internal(
            "config_snapshots",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("version", Int8, false),
                col("overlay", Jsonb, false),
                col("reason", Text, false),
                // The kernel wrote the reason: a low-risk publish without one (ADR 029 amendment of 23 Dec). The
                // default stays: the previous image does not name the column during a rolling deploy.
                Column {
                    default: Some("false"),
                    ..col("reason_generated", Bool, false)
                },
                col("published_by", Uuid, false),
                col("published_at", Timestamptz, false),
                col("restored_from", Int8, true),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "config_snapshots_version",
                columns: vec!["tenant_id", "version"],
                unique: true,
                partial: None,
            }],
        ),
        // Files on records (ADR 031, kernel `files`): the bytes of one record's `file` field, its metadata in the
        // record. One row per record and field; the bytes are never decoded into a record value.
        internal(
            "files",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("entity", Text, false),
                col("record_id", Uuid, false),
                col("field", Text, false),
                col("size", Int8, false),
                col("sha256", Text, false),
                col("bytes", Bytea, false),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "files_record_field",
                columns: vec!["tenant_id", "entity", "record_id", "field"],
                unique: true,
                partial: None,
            }],
        ),
        // A tenant's own popups (ADR 036 decision 8, `popups_tenant`): one row per tenant, the draft and live
        // `popups/1` documents and their version (compared on every save and publish).
        internal(
            "popups",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("draft", Jsonb, false),
                col("live", Jsonb, false),
                col("version", Int8, false),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "popups_tenant",
                columns: vec!["tenant_id"],
                unique: true,
                partial: None,
            }],
        ),
        // Popup marks (ADR 036, `popups`): one row per person, popup and revision, written by that person only.
        internal(
            "popup_marks",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("actor_id", Uuid, false),
                col("popup", Text, false),
                col("revision", Int8, false),
                col("shown_at", Timestamptz, true),
                col("closed_at", Timestamptz, true),
                col("snoozed_until", Timestamptz, true),
                col("snoozes", Int8, false),
                col("done_at", Timestamptz, true),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "popup_marks_once",
                columns: vec!["tenant_id", "actor_id", "popup", "revision"],
                unique: true,
                partial: None,
            }],
        ),
        // Org-unit level of declared config keys (ADR 011): one value per unit and key, read along the unit's
        // branch of the org closure (`org_scope`). Its own table, so the tenant level's one-row-per-key read and
        // index are unchanged.
        internal(
            "org_unit_config_values",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("org_unit_id", Uuid, false),
                col("key", Text, false),
                col("value", Jsonb, false),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "org_unit_config_values_key",
                columns: vec!["tenant_id", "key", "org_unit_id"],
                unique: true,
                partial: None,
            }],
        ),
        // The tenant's groups (ADR 011, 26 Dec): a name the admin chose, a label, and conditions on the closed
        // vocabulary and the tenant's own units. Never a list of people. Written by a publish or a restore only.
        internal(
            "config_groups",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("name", Text, false),
                col("label", Text, false),
                col("conditions", Jsonb, false),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "config_groups_name",
                columns: vec!["tenant_id", "name"],
                unique: true,
                partial: None,
            }],
        ),
        // One value per group and key; a group removed takes its values in the same publish.
        internal(
            "config_group_values",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("group_name", Text, false),
                col("key", Text, false),
                col("value", Jsonb, false),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "config_group_values_key",
                columns: vec!["tenant_id", "group_name", "key"],
                unique: true,
                partial: None,
            }],
        ),
        // Sign-in links (ADR 006, 018, kernel `identity`): which global account signs in as which person (Party, the
        // `actor_id` of memberships) in this tenant. One person per account and one account per person per tenant.
        // Written only by an accepted invitation; never exposed to the records API.
        internal(
            "account_links",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("account_id", Uuid, false),
                col("actor_id", Uuid, false),
                Column {
                    default: Some("now()"),
                    ..col("linked_at", Timestamptz, false)
                },
            ],
            vec!["tenant_id", "id"],
            vec![
                Index {
                    name: "account_links_account",
                    columns: vec!["tenant_id", "account_id"],
                    unique: true,
                    partial: None,
                },
                Index {
                    name: "account_links_actor",
                    columns: vec!["tenant_id", "actor_id"],
                    unique: true,
                    partial: None,
                },
            ],
        ),
        // Sign-up codes (f-self-signup, kernel `identity::codes`): a 6-digit code sent once to an email address or a
        // phone number by a person signed in with the identity provider who has no membership yet (`account`: a hash
        // of their issuer and subject). Only hashes are kept (the code's and, once it is checked, the one-use
        // proof's); never exposed to the records API.
        internal(
            "signup_codes",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("account", Text, false),
                col("channel", Text, false),
                col("address", Text, false),
                col("code_hash", Text, false),
                col("expires_at", Timestamptz, false),
                Column {
                    default: Some("0"),
                    ..col("attempts", Int8, false)
                },
                col("sent_at", Timestamptz, false),
                col("proof_hash", Text, true),
                col("used_at", Timestamptz, true),
                // Left through an adapter then: an SMS counts in the agency's month (`messaging::dispatch`).
                col("left_at", Timestamptz, true),
            ],
            vec!["tenant_id", "id"],
            vec![
                Index {
                    name: "signup_codes_address",
                    columns: vec!["tenant_id", "channel", "address"],
                    unique: false,
                    partial: None,
                },
                Index {
                    name: "signup_codes_left_on",
                    columns: vec!["tenant_id", "channel", "left_at"],
                    unique: false,
                    partial: None,
                },
            ],
        ),
        // Client diagnostics (k-client-diagnostics, `diagnostics` module): crash reports and failed calls the apps send,
        // scrubbed of names, emails and content before they are kept. No actor, no address, and only the hour they
        // came in: they say what broke, never who. Purged after the tenant's `diagnostics.retention_days`; read by
        // a platform operator only under a live support grant of theirs, never through the records API.
        internal(
            "client_diagnostics",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("kind", Text, false),
                col("client", Text, false),
                col("app_version", Text, false),
                col("platform", Text, false),
                col("route", Text, true),
                col("call_code", Text, true),
                col("call_step", Text, true),
                col("message", Text, false),
                col("stack", Text, true),
                col("hour", Timestamptz, false),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "client_diagnostics_hour",
                columns: vec!["tenant_id", "hour"],
                unique: false,
                partial: None,
            }],
        ),
        // When a member used the agency's apps (k-person-history, `sign_ins` module): the time and the kind of device,
        // no address and no page. Deleted after the tenant's `people.sign_in_days`; read from the person's record by
        // the roles the tenant lists, never through the records API.
        internal(
            "sign_ins",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("actor_id", Uuid, false),
                col("at", Timestamptz, false),
                col("device", Text, false),
                col("os", Text, false),
                col("browser", Text, false),
            ],
            vec!["tenant_id", "id"],
            vec![
                Index {
                    name: "sign_ins_actor",
                    columns: vec!["tenant_id", "actor_id", "at"],
                    unique: false,
                    partial: None,
                },
                Index {
                    name: "sign_ins_at",
                    columns: vec!["tenant_id", "at"],
                    unique: false,
                    partial: None,
                },
            ],
        ),
        // Family codes (f-family-code, kernel `identity::family`): a 6-digit code that links a guardian to the person
        // (`actor_id`) of a record guardians read. Only the code's hash is kept (the same for every row: codes are
        // found by it); `used_by` is the guardian membership that used it. Never exposed to the records API.
        internal(
            "family_codes",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("actor_id", Uuid, false),
                col("code_hash", Text, false),
                col("issued_by", Uuid, false),
                col("issued_at", Timestamptz, false),
                col("expires_at", Timestamptz, false),
                col("used_at", Timestamptz, true),
                col("used_by", Uuid, true),
                // The record the code was issued for: at use it must still name the person (a corrected link
                // voids the code). Codes from before have none and are refused.
                col("entity", Text, true),
                col("record_id", Uuid, true),
            ],
            vec!["tenant_id", "id"],
            vec![
                Index {
                    name: "family_codes_hash",
                    columns: vec!["tenant_id", "code_hash"],
                    unique: false,
                    partial: None,
                },
                // At most one open code per person (`identity::family::PERSON_LOCK` orders the issues).
                Index {
                    name: "family_codes_open",
                    columns: vec!["tenant_id", "actor_id"],
                    unique: true,
                    partial: Some(Partial {
                        predicate: "used_at IS NULL",
                        refused: "identity.code_limit",
                    }),
                },
            ],
        ),
        // A family code's tries, right or wrong, by the caller (`actor_id`, over all their guardian memberships;
        // `identity.family_code_tries_per_hour`) and the membership they named.
        internal(
            "family_code_tries",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("actor_id", Uuid, false),
                col("membership_id", Uuid, false),
                col("tried_at", Timestamptz, false),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "family_code_tries_caller",
                columns: vec!["tenant_id", "actor_id", "tried_at"],
                unique: false,
                partial: None,
            }],
        ),
        // Contact points (ADR 006): the only addresses messaging uses. Login identifiers never are. A point is usable
        // when verified, not opted out, and its `purposes` (text list) holds the step's purpose; `preferred` first.
        internal(
            "contact_points",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("party_id", Uuid, false),
                col("channel", Text, false),
                col("value", Text, false),
                Column {
                    default: Some("false"),
                    ..col("verified", Bool, false)
                },
                Column {
                    default: Some("'[]'"),
                    ..col("purposes", Jsonb, false)
                },
                Column {
                    default: Some("false"),
                    ..col("preferred", Bool, false)
                },
                Column {
                    default: Some("false"),
                    ..col("opted_out", Bool, false)
                },
                // A push device's platform and when it last registered (ADR 045); none on other channels.
                col("platform", Text, true),
                col("seen_at", Timestamptz, true),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "contact_points_party",
                columns: vec!["tenant_id", "party_id", "channel"],
                unique: false,
                partial: None,
            }],
        ),
        // Transactional outbox (ADR 007, docs/messaging.md): one row per (flow step, recipient, channel, record,
        // occurrence), written in the transaction of the command that causes it. The unique index is what makes a
        // replay send nothing new (GM2); dispatchers claim rows with a lease and retry with backoff.
        internal(
            "deliveries",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("flow", Text, false),
                col("step", Text, false),
                col("recipient_id", Uuid, false),
                col("channel", Text, false),
                col("record_id", Uuid, false),
                col("occurrence_key", Text, false),
                col("template", Text, false),
                col("params", Jsonb, false),
                col("targets", Jsonb, false),
                Column {
                    default: Some("'pending'"),
                    ..col("state", Text, false)
                },
                Column {
                    default: Some("0"),
                    ..col("attempts", Int8, false)
                },
                col("next_at", Timestamptz, false),
                col("lease_owner", Uuid, true),
                col("lease_until", Timestamptz, true),
                col("reached_id", Uuid, true),
                col("route", Text, true),
                col("mode", Text, true),
                col("variant", Text, true),
                col("provider_ref", Text, true),
                col("reason", Jsonb, true),
                col("sent_at", Timestamptz, true),
                // The owner's read mark of an inbox message (`crate::inbox`); NULL is unread.
                col("read_at", Timestamptz, true),
                Column {
                    default: Some("now()"),
                    ..col("created_at", Timestamptz, false)
                },
            ],
            vec!["tenant_id", "id"],
            vec![
                Index {
                    name: "deliveries_once",
                    columns: vec![
                        "tenant_id",
                        "flow",
                        "step",
                        "recipient_id",
                        "channel",
                        "record_id",
                        "occurrence_key",
                    ],
                    unique: true,
                    partial: None,
                },
                Index {
                    name: "deliveries_due",
                    columns: vec!["tenant_id", "state", "next_at"],
                    unique: false,
                    partial: None,
                },
                // What an erase finds by the record it empties.
                Index {
                    name: "deliveries_record",
                    columns: vec!["tenant_id", "record_id"],
                    unique: false,
                    partial: None,
                },
                Index {
                    name: "deliveries_sent_to",
                    columns: vec!["tenant_id", "reached_id", "channel", "sent_at"],
                    unique: false,
                    partial: None,
                },
                Index {
                    name: "deliveries_log",
                    columns: vec!["tenant_id", "channel", "created_at", "id"],
                    unique: false,
                    partial: None,
                },
                Index {
                    name: "deliveries_sent_on",
                    columns: vec!["tenant_id", "channel", "sent_at"],
                    unique: false,
                    partial: None,
                },
            ],
        ),
        // Saved list views (docs/filters.md): config data per person (`role` NULL) or shared with a role. The
        // definition is typed by the kernel (`views::Definition`) and checked against the entity's list contract
        // when saved and again when read.
        internal(
            "saved_views",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("entity", Text, false),
                col("name", Text, false),
                col("owner_id", Uuid, false),
                col("role", Text, true),
                col("definition", Jsonb, false),
                kernel_col("created_at", Timestamptz, Some("now()")),
                kernel_col("updated_at", Timestamptz, Some("now()")),
            ],
            vec!["tenant_id", "id"],
            vec![
                Index {
                    name: "saved_views_owner",
                    columns: vec!["tenant_id", "entity", "owner_id"],
                    unique: false,
                    partial: None,
                },
                Index {
                    name: "saved_views_role",
                    columns: vec!["tenant_id", "entity", "role"],
                    unique: false,
                    partial: None,
                },
            ],
        ),
        // A person's own preferences (k-user-prefs, `crate::user_prefs`): one row per person, the keys the platform
        // keeps (`prefs.kept`) with short text values. Read and written by its owner only (every query is bound to
        // the caller's actor); filters are not here, saved views keep them.
        internal(
            "user_prefs",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("owner_id", Uuid, false),
                col("prefs", Jsonb, false),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "user_prefs_owner",
                columns: vec!["tenant_id", "owner_id"],
                unique: true,
                partial: None,
            }],
        ),
        // The values of the fields a tenant adds (ADR 038, kernel `tenant_fields`): one row per record that has any,
        // `vals` an object by code. Never read or written but through the kernel's reader rule and record writes.
        internal(
            "tenant_field_values",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("table_name", Text, false),
                col("record_id", Uuid, false),
                col("vals", Jsonb, false),
                kernel_col("updated_at", Timestamptz, Some("now()")),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "tenant_field_values_record",
                columns: vec!["tenant_id", "table_name", "record_id"],
                unique: true,
                partial: None,
            }],
        ),
        // What a `counted` automation already told of (`automations::counted`): for one record and one rule, the ids of
        // those it counted, and whether the rule is still reached.
        internal(
            "counts_told",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("flow", Text, false),
                col("rule", Text, false),
                col("record_id", Uuid, false),
                col("told", Jsonb, false),
                col("reached", Bool, false),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "counts_told_once",
                columns: vec!["tenant_id", "record_id", "flow", "rule"],
                unique: true,
                partial: None,
            }],
        ),
        // Durable jobs (ADR 008 amendment, docs/automations.md): one row per automation run or schedule firing,
        // planned in the transaction of the write that causes it, claimed with the lease core (`crate::lease`).
        // `job_key` is unique per tenant: planning the same run twice adds nothing. `spec` is the automation
        // version the job is pinned to, copied at planning, so a later version never changes a planned run.
        internal(
            "jobs",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("kind", Text, false),
                col("flow", Text, false),
                col("version", Int8, false),
                col("job_key", Text, false),
                col("entity", Text, false),
                col("record_id", Uuid, true),
                col("spec", Jsonb, false),
                col("event", Jsonb, false),
                Column {
                    default: Some("0"),
                    ..col("depth", Int8, false)
                },
                Column {
                    default: Some("'pending'"),
                    ..col("state", Text, false)
                },
                Column {
                    default: Some("0"),
                    ..col("attempts", Int8, false)
                },
                col("next_at", Timestamptz, false),
                // When the job was meant to run (business time): due-at-once jobs carry the epoch in `next_at`,
                // so claims take jobs in this order and a burst of them cannot starve a job due earlier.
                col("planned_at", Timestamptz, false),
                col("lease_owner", Uuid, true),
                col("lease_until", Timestamptz, true),
                col("reason", Jsonb, true),
                Column {
                    default: Some("now()"),
                    ..col("created_at", Timestamptz, false)
                },
            ],
            vec!["tenant_id", "id"],
            vec![
                Index {
                    name: "jobs_once",
                    columns: vec!["tenant_id", "job_key"],
                    unique: true,
                    partial: None,
                },
                Index {
                    name: "jobs_due",
                    columns: vec!["tenant_id", "state", "next_at"],
                    unique: false,
                    partial: None,
                },
                // What an erase finds by the record it empties.
                Index {
                    name: "jobs_record",
                    columns: vec!["tenant_id", "record_id"],
                    unique: false,
                    partial: None,
                },
            ],
        ),
        // Command replay keys (`crate::replay`): one row per (actor, key), written in the transaction of the command
        // it answers for, with the result the edge returned. `created_at` is the tenant's business clock, so the
        // replay window follows a test clock.
        internal(
            "command_replays",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("actor_id", Uuid, false),
                col("replay_key", Text, false),
                col("fingerprint", Text, false),
                col("result", Jsonb, true),
                col("created_at", Timestamptz, false),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "command_replays_once",
                columns: vec!["tenant_id", "actor_id", "replay_key"],
                unique: true,
                partial: None,
            }],
        ),
        // Published Cedar policy sets per tenant (roles as tenant data, ADR 004). Highest version is live. `kind`:
        // `replace`, a whole set (every row written before the overlay, ADR 004), or `add`, an overlay whose
        // structured `grants` are compiled at run time and added to the pack's set (`source` stays empty).
        internal(
            "access_policies",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("version", Int8, false),
                col("source", Text, false),
                Column {
                    default: Some("now()"),
                    ..col("published_at", Timestamptz, false)
                },
                Column {
                    default: Some("'replace'"),
                    ..col("kind", Text, false)
                },
                col("grants", Jsonb, true),
                // ADR 004 branch 2: the admin's reason, who published, and the version a restore brought back.
                col("reason", Text, true),
                col("published_by", Uuid, true),
                col("restored_from", Int8, true),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "access_policies_version",
                columns: vec!["tenant_id", "version DESC"],
                unique: true,
                partial: None,
            }],
        ),
        // c-secrets: a tenant's provider credentials (ADR 034), one row per declared secret key, sealed by the
        // kernel before the write (nonce and ciphertext as base64); the database never holds a value in clear.
        internal(
            "tenant_secrets",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("name", Text, false),
                col("version", Int8, false),
                col("sealed", Text, false),
                col("key_id", Text, false),
                col("set_by", Uuid, false),
                Column {
                    default: Some("now()"),
                    ..col("set_at", Timestamptz, false)
                },
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "tenant_secrets_name",
                columns: vec!["tenant_id", "name"],
                unique: true,
                partial: None,
            }],
        ),
        // k-inbound-signed: the provider messages handled so far (`crate::inbound`), one row per provider and message
        // id, written in the transaction of what the message did. No body: only what tells a repeat apart.
        internal(
            "inbound_messages",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("source", Text, false),
                col("message_id", Text, false),
                col("kind", Text, false),
                col("received_at", Timestamptz, false),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "inbound_messages_once",
                columns: vec!["tenant_id", "source", "message_id"],
                unique: true,
                partial: None,
            }],
        ),
        // c-provider-config: a tenant's provider connection per kind (ADR 037 decision 1). `settings` holds no
        // secret (a secret key is refused there); `version` names what a test proved; `proven`: it has been `on`
        // since it was created, moved to this provider or lifted from `off` (held messages, decision 1).
        internal(
            "tenant_connections",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("kind", Text, false),
                col("provider", Text, false),
                col("state", Text, false),
                col("settings", Jsonb, false),
                col("version", Int8, false),
                col("proven", Bool, false),
                col("last_failure", Text, true),
                col("changed_by", Uuid, false),
                Column {
                    default: Some("now()"),
                    ..col("changed_at", Timestamptz, false)
                },
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "tenant_connections_kind",
                columns: vec!["tenant_id", "kind"],
                unique: true,
                partial: None,
            }],
        ),
        // c-ai-port: one row per AI call (`crate::ai`), never the question or the answer. `tokens` counts against the
        // month's limit: the most the call can use until it is settled, then what it used.
        internal(
            "ai_calls",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("feature", Text, false),
                col("service", Text, false),
                col("model", Text, false),
                col("person_id", Uuid, false),
                col("tokens", Int8, false),
                col("tokens_in", Int8, true),
                col("tokens_out", Int8, true),
                col("made_at", Timestamptz, false),
                col("settled_at", Timestamptz, true),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "ai_calls_month",
                columns: vec!["tenant_id", "made_at"],
                unique: false,
                partial: None,
            }],
        ),
        // c-crm-sync (ADR 041, `crate::crm`): one row per person the tenant's CRM has or is to get. `id` is the person's
        // key there. Never a value: the CRM's names of the fields sent, and a hash.
        internal(
            "crm_people",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("person_id", Uuid, false),
                Column {
                    default: Some("'pending'"),
                    ..col("state", Text, false)
                },
                Column {
                    default: Some("0"),
                    ..col("attempts", Int8, false)
                },
                col("next_at", Timestamptz, false),
                col("lease_owner", Uuid, true),
                col("lease_until", Timestamptz, true),
                col("reason", Jsonb, true),
                Column {
                    default: Some("'[]'"),
                    ..col("sent_names", Jsonb, false)
                },
                col("sent_hash", Text, true),
            ],
            vec!["tenant_id", "id"],
            vec![
                Index {
                    name: "crm_people_once",
                    columns: vec!["tenant_id", "person_id"],
                    unique: true,
                    partial: None,
                },
                Index {
                    name: "crm_people_due",
                    columns: vec!["tenant_id", "state", "next_at"],
                    unique: false,
                    partial: None,
                },
            ],
        ),
        internal(
            "crm_runs",
            "id",
            vec![t(), col("id", Uuid, false), col("day", Date, false)],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "crm_runs_once",
                columns: vec!["tenant_id", "day"],
                unique: true,
                partial: None,
            }],
        ),
        // k-account-delete (ADR 048, `crate::erase::request`): a request to erase a person, or a stop of one. Ids and
        // times only: it is the proof afterwards.
        internal(
            "erasures",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("person_id", Uuid, false),
                col("record_id", Uuid, true),
                Column {
                    default: Some("'[]'"),
                    ..col("known_as", Jsonb, false)
                },
                col("asked_by", Uuid, true),
                col("asked_at", Timestamptz, true),
                col("due_at", Timestamptz, true),
                col("held_by", Uuid, true),
                col("held_at", Timestamptz, true),
                col("started_at", Timestamptz, true),
                col("ended_at", Timestamptz, true),
                col("ended_by", Uuid, true),
                col("refused", Text, true),
                col("refused_at", Timestamptz, true),
                col("next_at", Timestamptz, true),
                col("emptied", Int8, true),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "erasures_open",
                columns: vec!["tenant_id", "person_id"],
                unique: true,
                partial: Some(Partial {
                    predicate: "ended_at IS NULL",
                    refused: "record.duplicate",
                }),
            }],
        ),
        // One row per flow and local date a schedule fired (ADR 008 amendment of 22 Dec): a timing change cannot
        // make a flow fire twice the same day, whatever the order of the change and the firing.
        internal(
            "automation_days",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("flow", Text, false),
                col("day", Date, false),
            ],
            vec!["tenant_id", "id"],
            vec![Index {
                name: "automation_days_once",
                columns: vec!["tenant_id", "flow", "day"],
                unique: true,
                partial: None,
            }],
        ),
        // c-training-platform (ADR 044, `crate::training`): one row per person enrolled, or to enrol, on the tenant's
        // training platform. `id` is the person's key there. Nothing of the person.
        internal(
            "training_people",
            "id",
            vec![
                t(),
                col("id", Uuid, false),
                col("person_id", Uuid, false),
                Column {
                    default: Some("'pending'"),
                    ..col("state", Text, false)
                },
                Column {
                    default: Some("0"),
                    ..col("attempts", Int8, false)
                },
                col("next_at", Timestamptz, false),
                col("lease_owner", Uuid, true),
                col("lease_until", Timestamptz, true),
                col("reason", Jsonb, true),
                Column {
                    default: Some("false"),
                    ..col("enrolled", Bool, false)
                },
            ],
            vec!["tenant_id", "id"],
            vec![
                Index {
                    name: "training_people_once",
                    columns: vec!["tenant_id", "person_id"],
                    unique: true,
                    partial: None,
                },
                Index {
                    name: "training_people_due",
                    columns: vec!["tenant_id", "state", "next_at"],
                    unique: false,
                    partial: None,
                },
            ],
        ),
    ]
}

/// A partial index's predicate, `column = literal` joined by AND in column order. The manifest checked each column is a
/// bool or a text field of options and each literal one of its values, so nothing here is quoted from free text.
fn partial_of(b: &manifest::Blueprint, i: &manifest::IndexDecl) -> Option<Partial> {
    if i.where_eq.is_empty() {
        return None;
    }
    let predicate = i
        .where_eq
        .iter()
        .map(|(c, v)| match b.field(c).map(|f| f.ty) {
            Some(manifest::FieldType::Bool) => format!("{c} = {v}"),
            _ => format!("{c} = '{}'", v.replace('\'', "''")),
        })
        .collect::<Vec<_>>()
        .join(" AND ");
    Some(Partial {
        predicate: intern(&predicate),
        refused: intern(i.refused.as_deref().unwrap_or("record.duplicate")),
    })
}

fn sql_default(f: &manifest::Field) -> Option<&'static str> {
    let d = f.default.as_ref()?;
    let lit = match d {
        serde_yaml_ng::Value::String(s) if f.ty == manifest::FieldType::Timestamp && s == "now" => {
            DEFAULT_NOW.into()
        }
        serde_yaml_ng::Value::String(s) => format!("'{}'", s.replace('\'', "''")),
        serde_yaml_ng::Value::Bool(b) => b.to_string(),
        serde_yaml_ng::Value::Number(n) => n.to_string(),
        _ => return None,
    };
    Some(intern(&lit))
}

impl Catalog {
    pub fn table(&self, name: &str) -> Option<&Table> {
        self.tables.get(name)
    }
    /// Tests: the access map of the table holding `entity_type`, to break it on purpose.
    #[cfg(test)]
    pub(crate) fn access_of_mut(&mut self, entity_type: &str) -> Option<&mut AccessMap> {
        self.tables
            .values_mut()
            .filter_map(|t| t.access.as_mut())
            .find(|a| a.entity_type == entity_type)
    }
    /// Tables in migration order.
    pub fn tables(&self) -> impl Iterator<Item = &Table> {
        self.order.iter().map(|n| &self.tables[n])
    }
    /// The entity types that sit in the org tree (an access map with a closure table), each with the attributes that
    /// place its records in a unit (`AccessMap::unit_attrs`): what kernel `reach` judges a role's policies over.
    pub fn unit_attrs_by_type(&self) -> BTreeMap<&'static str, BTreeSet<&'static str>> {
        self.tables()
            .filter_map(|t| t.access.as_ref())
            .filter(|a| !a.closures.is_empty())
            .map(|a| (a.entity_type, a.unit_attrs().collect()))
            .collect()
    }
    /// Every right of `access.person_rights` the blueprints declare, by its field (k-tutor-creates-pupil).
    pub fn person_rights(&self) -> Vec<String> {
        let all = self.tables().filter_map(|t| t.person_status.as_ref());
        let mut out: Vec<String> = all
            .flat_map(|ps| ps.rights.iter().map(|r| r.field.to_string()))
            .collect();
        out.sort();
        out.dedup();
        out
    }
    pub fn tenant_table_names(&self) -> BTreeSet<String> {
        self.tables.keys().map(|k| k.to_string()).collect()
    }

    /// Kernel tables plus one table per blueprint. Field order is the column order; the kernel adds `tenant_id`
    /// first and `version` and `updated_at` last.
    pub fn from_manifest(m: &Manifest) -> Self {
        let mut tables: Vec<Table> = kernel_tables();
        let table_of = |entity: &str| {
            m.blueprints
                .iter()
                .find(|x| x.entity == entity)
                .map(|x| intern(&x.table))
        };
        for b in &m.blueprints {
            let mut columns = vec![kernel_col("tenant_id", SqlType::Uuid, None)];
            for f in &b.fields {
                columns.push(Column {
                    name: intern(&f.name),
                    ty: field_sql_type(f),
                    nullable: f.nullable,
                    // A file is written only through the files port (ADR 031): a record write naming it is
                    // refused (`field.kernel_owned`), though its field may be listed as one a role may upload.
                    // So is the time a contact was proved (`unique_contacts.proven`, kernel `contact_codes`).
                    kernel_owned: f.kernel_owned()
                        || f.ty == FieldType::File
                        || (b.unique_contacts.iter())
                            .any(|u| u.proven.values().any(|p| *p == f.name))
                        // And the time of a file's upload.
                        || b.fields.iter().filter_map(|x| x.file.as_ref()).any(|d| {
                            d.stamp.as_deref() == Some(f.name.as_str())
                        }),
                    default: sql_default(f),
                    schema: f.schema.as_deref().map(intern),
                    generated: None,
                });
            }
            // Read model (H8): label copies and computed columns are stored, never written by callers.
            for l in &b.read_model.labels {
                columns.push(Column {
                    nullable: true,
                    ..kernel_col(intern(&l.name), sql_type(l.column_type()), None)
                });
            }
            for c in &b.read_model.computed {
                // Validated at load; a broken expression cannot reach here.
                let base = |n: &str| manifest::base_type(b, n);
                let (e, ty) = manifest::expr::compile(&c.expr, &base)
                    .unwrap_or_else(|e| panic!("computed {}: {e}", c.name));
                columns.push(Column {
                    nullable: true,
                    generated: Some(intern(&e.sql())),
                    ..kernel_col(
                        intern(&c.name),
                        match ty {
                            FieldType::Int => SqlType::Int8,
                            FieldType::Bool => SqlType::Bool,
                            FieldType::Date => SqlType::Date,
                            // A map literal (G-PCA-5).
                            FieldType::Json => SqlType::Jsonb,
                            _ => SqlType::Text,
                        },
                        None,
                    )
                });
            }
            // Optimistic concurrency (GT13): 1 at create, one more on every update and command.
            columns.push(kernel_col(manifest::VERSION, SqlType::Int8, Some("1")));
            columns.push(kernel_col(
                "updated_at",
                SqlType::Timestamptz,
                Some("now()"),
            ));
            let access = b.access.as_ref().map(|a| {
                let mut attrs = BTreeMap::new();
                let mut closures = vec![];
                let mut ref_types = BTreeMap::new();
                for (name, d) in &a.attrs {
                    let column = intern(&d.field);
                    let through = d.through.as_ref();
                    let ref_type = through.map(|_| PEOPLE).or(d.ref_type.as_deref());
                    let ent_type = ref_type.map(intern);
                    // A copied label holds nothing until its reference does.
                    let nullable = b.fields.iter().any(|f| f.name == d.field && f.nullable)
                        || b.read_model.labels.iter().any(|l| l.name == d.field);
                    let kind = match (ref_type, d.kind) {
                        (Some(r), _) => {
                            ref_types.insert(intern(name), intern(r));
                            AttrKind::EntityUuid
                        }
                        (None, Some(BpAttr::String)) => AttrKind::String,
                        (None, Some(BpAttr::Long)) => AttrKind::Long,
                        (None, Some(BpAttr::Epoch)) => AttrKind::EpochSeconds,
                        (None, Some(BpAttr::List)) => AttrKind::StringSet,
                        // Validation guarantees one of the two.
                        (None, None) => AttrKind::String,
                    };
                    if let Some(c) = &d.closure {
                        closures.push(Closure {
                            column,
                            table: intern(c),
                            below: "descendant",
                            above: "ancestor",
                            above_type: ent_type,
                            ignored: None,
                        });
                    }
                    // Validation guarantees the entity (`Manifest` cross-checks).
                    let other = through.and_then(|t| Some((t, m.blueprint(&t.entity)?)));
                    let people = other.map(|(t, other)| {
                        Box::new(Closure {
                            column,
                            table: intern(&other.table),
                            below: intern(&t.on),
                            above: intern(&t.to),
                            above_type: Some("User"),
                            ignored: other
                                .lifecycle
                                .as_ref()
                                .filter(|_| !t.ignore_states.is_empty())
                                .map(|l| (intern(&l.field), t.ignore_states.clone())),
                        })
                    });
                    attrs.insert(
                        intern(name),
                        Attr {
                            column,
                            kind,
                            ent_type,
                            nullable,
                            people,
                        },
                    );
                }
                // Validation guarantees User attributes and a lifecycle naming the states.
                let pairs = a.pairs.as_ref().and_then(|p| {
                    Some(Pairs {
                        role: intern(&p.role),
                        by: intern(&a.attrs.get(&p.by)?.field),
                        to: intern(&a.attrs.get(&p.to)?.field),
                        state: intern(&b.lifecycle.as_ref()?.field),
                        states: p.states.iter().map(|x| intern(x)).collect(),
                    })
                });
                AccessMap {
                    entity_type: intern(&a.entity_type),
                    attrs,
                    closures,
                    ref_types,
                    pairs,
                }
            });
            tables.push(Table {
                name: intern(&b.table),
                tenant_column: "tenant_id",
                id_column: "id",
                columns,
                exposed: true,
                access,
                primary_key: vec!["tenant_id", "id"],
                partitioned: b.partitioned,
                indexes: b
                    .indexes
                    .iter()
                    .map(|i| Index {
                        name: intern(&i.name),
                        columns: i.columns.iter().map(|c| intern(c)).collect(),
                        unique: i.unique,
                        partial: partial_of(b, i),
                    })
                    .collect(),
                lifecycle: b.lifecycle.clone(),
                variants: Variants::compile(b),
                commands: b.commands.clone(),
                relations: b
                    .relations
                    .iter()
                    .filter_map(|(name, r)| {
                        let target = m.blueprint(&r.entity)?;
                        Some((
                            name.clone(),
                            Relation {
                                table: intern(&target.table),
                                on: intern(&r.on),
                                to: intern(&r.to),
                                many: r.many,
                                kernel_read: r.read == manifest::RelationRead::Kernel,
                                visible: r.read == manifest::RelationRead::Visible,
                                facts: r.shows.iter().map(|f| intern(f)).collect(),
                                where_eq: r
                                    .where_eq
                                    .iter()
                                    .map(|(k, v)| (intern(k), v.clone()))
                                    .collect(),
                                also: r.also.iter().map(|(k, v)| (intern(k), intern(v))).collect(),
                                through: match &r.through {
                                    None => None,
                                    Some(th) => Some(RelThrough {
                                        table: intern(&m.blueprint(&th.entity)?.table),
                                        by: intern(&th.by),
                                        list: intern(&th.list),
                                        reverse: th.reverse,
                                        where_eq: th
                                            .where_eq
                                            .iter()
                                            .map(|(k, v)| (intern(k), v.clone()))
                                            .collect(),
                                    }),
                                },
                            },
                        ))
                    })
                    .collect(),
                instants: b.instants.clone(),
                cascades: b.cascades.clone(),
                locks: b.locks.clone(),
                coded: b.coded.clone(),
                goes_last: crate::placed::GoesLast::of(b),
                at_most: b.at_most.clone(),
                clears: b.clears.clone(),
                lands: b.lands.clone(),
                shorten: b
                    .shorten
                    .iter()
                    .map(|x| Shorten {
                        field: intern(&x.field),
                        with: x.with.iter().map(|f| intern(f)).collect(),
                        when: x.when.iter().map(|(f, v)| (intern(f), v.clone())).collect(),
                        by: intern(&x.by),
                        options: std::iter::once(&x.by)
                            .chain(x.when.keys())
                            .filter_map(|f| Some((intern(f), b.field(f)?.rules.options.clone())))
                            .collect(),
                        by_default: b
                            .field(&x.by)
                            .and_then(|f| f.default.as_ref()?.as_str())
                            .map(str::to_string),
                        values: x.values.clone(),
                        letters: x.letters.clone(),
                        mixed: x.mixed.clone(),
                        refused: x.refused.clone(),
                    })
                    .collect(),
                // Links of no table name an empty one: the kernel then finds no such table and refuses.
                import: b.import.clone(),
                history: b.history.clone(),
                open: (b.open.iter())
                    .map(|o| (o.clone(), table_of(&o.entity).unwrap_or_default()))
                    .next(),
                honours: (b.commands.iter())
                    .filter_map(|(n, c)| Some((n.clone(), choice(m, &c.honours.as_ref()?.choice)?)))
                    .collect(),
                unique_contacts: b.unique_contacts.as_ref().map(|u| UniqueContacts {
                    fields: u.fields.iter().map(|(f, k)| (intern(f), *k)).collect(),
                    proven: u
                        .proven
                        .iter()
                        .map(|(f, p)| (intern(f), intern(p)))
                        .collect(),
                    setting: u.setting.clone(),
                    free: (u.free.as_ref()).map(|x| (intern(&x.field), x.setting.clone())),
                    on: intern(&u.shared_by.on),
                    links: table_of(&u.shared_by.entity).unwrap_or_default(),
                    by: intern(&u.shared_by.by),
                    list: intern(&u.shared_by.list),
                    r#where: u
                        .shared_by
                        .r#where
                        .iter()
                        .map(|(f, v)| (intern(f), v.clone()))
                        .collect(),
                    refused: u.refused.clone(),
                }),
                form: crate::form_rules::Form::of(b),
                follows: (b.follows.iter())
                    .map(|e| crate::follows::Follow {
                        from: e.from.as_ref().and_then(|r| {
                            let r = b.relations.get(r)?;
                            Some((intern(&r.on), table_of(&r.entity)?))
                        }),
                        decl: e.clone(),
                    })
                    .collect(),
                followed: vec![],
                record_rules: b.rules.iter().map(|r| record_rule(m, r)).collect(),
                conflicts: b.conflicts.as_ref().map(|c| Conflicts {
                    starts: intern(&c.starts),
                    ends: intern(&c.ends),
                    over: c.over.iter().map(|o| intern(o)).collect(),
                    ignore_states: c.ignore_states.clone(),
                    group: c.group.as_deref().map(intern),
                    group_shares: c.group_shares.iter().map(|s| intern(s)).collect(),
                    roster: c.roster.as_ref().and_then(|r| {
                        Some(ConflictRoster {
                            entity: intern(&r.entity),
                            table: table_of(&r.entity)?,
                            by: intern(&r.by),
                            party: intern(&r.party),
                            field: intern(&r.field),
                            values: r.values.clone(),
                            with: r.with.iter().map(|s| intern(s)).collect(),
                            ignored: m
                                .blueprint(&r.entity)
                                .and_then(|e| e.lifecycle.as_ref())
                                .map(|l| (intern(&l.field), r.ignore_states.clone())),
                        })
                    }),
                    refused: c.refused.clone(),
                }),
                rules: b
                    .fields
                    .iter()
                    .filter(|f| f.rules != manifest::FieldRules::default())
                    .map(|f| (intern(&f.name), f.rules.clone()))
                    .collect(),
                list: b.list.clone(),
                refs: b
                    .fields
                    .iter()
                    .filter_map(|f| Some((intern(&f.name), table_of(f.single_ref()?)?.to_string())))
                    .collect(),
                ref_edit: b
                    .fields
                    .iter()
                    .filter(|f| f.ref_edit)
                    .map(|f| intern(&f.name))
                    .collect(),
                ref_member: b
                    .fields
                    .iter()
                    .filter(|f| f.ref_member)
                    .map(|f| intern(&f.name))
                    .collect(),
                ref_covers: b
                    .fields
                    .iter()
                    .filter_map(|f| {
                        let c = f.ref_covers.as_ref()?;
                        Some(RefCover {
                            field: intern(&f.name),
                            target: table_of(f.single_ref()?)?,
                            target_unit: intern(&c.target),
                            unit: intern(&c.unit),
                        })
                    })
                    .collect(),
                ref_lists: b
                    .fields
                    .iter()
                    .filter_map(|f| {
                        Some((
                            intern(&f.name),
                            RefList {
                                target: table_of(f.ref_list()?)?.to_string(),
                                // validated identifiers (fields of the target) and values (their options)
                                r#where: f
                                    .ref_where
                                    .iter()
                                    .map(|(k, v)| (intern(k), v.clone()))
                                    .collect(),
                            },
                        ))
                    })
                    .collect(),
                ref_where: b
                    .fields
                    .iter()
                    .filter(|f| f.single_ref().is_some() && !f.ref_where.is_empty())
                    .map(|f| {
                        (
                            intern(&f.name),
                            f.ref_where
                                .iter()
                                .map(|(k, v)| (intern(k), v.clone()))
                                .collect(),
                        )
                    })
                    .collect(),
                sources: b
                    .fields
                    .iter()
                    .filter_map(|f| {
                        let entity = f.single_ref().or(f.ref_list())?;
                        let tb = m.blueprints.iter().find(|x| x.entity == entity)?;
                        let s = crate::sources::Source::of(b, f, tb, table_of(entity)?)?;
                        Some((intern(&f.name), s))
                    })
                    .collect(),
                update_fields: b.update.as_ref().and_then(|u| u.fields.clone()),
                edge_fields: b.update.as_ref().and_then(|u| u.edge_list().cloned()),
                internal: b
                    .access
                    .as_ref()
                    .map(|a| a.internal.iter().map(|f| intern(f)).collect())
                    .unwrap_or_default(),
                summary: b
                    .access
                    .as_ref()
                    .map(|a| a.summary.iter().map(|f| intern(f)).collect())
                    .unwrap_or_default(),
                summary_beside: b.access.as_ref().is_some_and(|a| a.summary_beside),
                tenant_fields: b.tenant_fields.map(|k| (k, intern(&b.entity))),
                agency_rules: b.agency_rules.map(|_| intern(&b.entity)),
                self_view: b
                    .access
                    .as_ref()
                    .and_then(|a| a.self_view.as_ref())
                    .map(|sv| {
                        (
                            intern(&sv.by),
                            sv.fields.iter().map(|f| intern(f)).collect(),
                        )
                    }),
                guardian_view: b
                    .access
                    .as_ref()
                    .and_then(|a| a.guardian_view.as_ref())
                    .map(|sv| {
                        (
                            intern(&sv.by),
                            sv.fields.iter().map(|f| intern(f)).collect(),
                        )
                    }),
                contact_view: b
                    .access
                    .as_ref()
                    .map(|a| a.contact_view.iter().map(|f| intern(f)).collect())
                    .unwrap_or_default(),
                person_status: b.access.as_ref().and_then(|a| {
                    let ps = a.person_status.as_ref()?;
                    let col = a.attrs.get(&ps.by)?;
                    Some(PersonStatusDecl {
                        erase_to: ps.erase.to.clone(),
                        to_come: (ps.erase.to_come.as_ref()).and_then(|c| to_come(c, &table_of)),
                        open: (ps.open.iter())
                            .filter_map(|c| to_come(c, &table_of))
                            .collect(),
                        by: intern(&col.field),
                        field: intern(&ps.field),
                        closed: ps.closed.clone(),
                        kind: intern(&ps.kind),
                        roles: ps.roles.clone().into_iter().collect(),
                        rights: a
                            .person_rights
                            .iter()
                            .map(|(f, r)| PersonRightDecl {
                                field: intern(f),
                                kinds: r.kinds.clone(),
                                roles: r.roles.clone(),
                            })
                            .collect(),
                        same: a.same_person.iter().map(|f| intern(f)).collect(),
                    })
                }),
                self_update: b
                    .access
                    .as_ref()
                    .and_then(|a| a.self_update.as_ref())
                    .map(|su| {
                        (
                            intern(&su.by),
                            su.fields.iter().map(|f| intern(f)).collect(),
                        )
                    }),
                self_update_module: b
                    .access
                    .as_ref()
                    .and_then(|a| a.self_update.as_ref())
                    .map(|su| su.module_fields.iter().map(|f| intern(f)).collect())
                    .unwrap_or_default(),
                guardian_update: b
                    .access
                    .as_ref()
                    .and_then(|a| a.guardian_update.as_ref())
                    .map(|gu| {
                        (
                            intern(&gu.by),
                            gu.fields.iter().map(|f| intern(f)).collect(),
                        )
                    }),
                self_update_until: b
                    .access
                    .as_ref()
                    .and_then(|a| a.self_update.as_ref()?.until.as_ref())
                    .map(|u| UntilGrant {
                        set: intern(&u.set),
                        fields: u.fields.iter().map(|f| intern(f)).collect(),
                        open: u.open.clone(),
                    }),
                create_fields: b.create.as_ref().and_then(|u| u.fields.clone()),
                create_with: b
                    .create
                    .iter()
                    .flat_map(|c| &c.with)
                    .filter_map(|w| Some((intern(&w.entity), table_of(&w.entity)?, intern(&w.by))))
                    .collect(),
                create_module_only: b.create.as_ref().is_some_and(|c| c.module_only),
                update_module_only: b.update.as_ref().is_some_and(|u| u.module_only),
                set_by: b.access.iter().flat_map(|a| a.set_by.clone()).collect(),
                own_only: (b.access.iter())
                    .flat_map(|a| a.own_only.iter().map(|f| intern(f)))
                    .collect(),
                create_by_role: b.create.as_ref().and_then(|c| c.by_role.clone()),
                create_beside: b.create.as_ref().and_then(|c| c.beside.clone()),
                doers: (b.access.as_ref())
                    .and_then(|a| a.doers.as_ref())
                    .map(|d| crate::doers::Doers::of(d, b)),
                // A reference to no table names an empty one: the kernel then finds no such record and refuses.
                readers: b
                    .access
                    .as_ref()
                    .and_then(|a| a.readers.as_ref())
                    .map(|r| Readers {
                        of: intern(&r.of),
                        table: b
                            .field(&r.of)
                            .and_then(|f| f.single_ref())
                            .and_then(table_of)
                            .unwrap_or_default(),
                        by: intern(&r.by),
                        options: b
                            .field(&r.of)
                            .and_then(|f| f.single_ref())
                            .and_then(|e| m.blueprints.iter().find(|x| x.entity == e))
                            .and_then(|x| x.field(&r.by))
                            .map(|f| f.rules.options.clone())
                            .unwrap_or_default(),
                        unset: r.unset.clone(),
                        roles: r.roles.clone(),
                        lists: r.lists.clone(),
                    }),
                values_from: b
                    .access
                    .iter()
                    .flat_map(|a| a.values_from.clone())
                    .collect(),
                create_as_caller: b
                    .create
                    .iter()
                    .flat_map(|c| &c.as_caller)
                    .map(|f| intern(f))
                    .collect(),
                create_not_caller: b
                    .create
                    .iter()
                    .flat_map(|c| &c.not_caller)
                    .map(|f| intern(f))
                    .collect(),
                create_from_settings: b
                    .create
                    .iter()
                    .flat_map(|c| &c.from_settings)
                    .map(|(f, k)| (intern(f), k.clone()))
                    .collect(),
                // Validation guarantees `relation.field` of a declared relation.
                create_copy: b
                    .create
                    .iter()
                    .flat_map(|c| &c.copy)
                    .filter_map(|(to, from)| {
                        let (rel, field) = from.split_once('.')?;
                        Some(CreateCopy {
                            field: intern(to),
                            relation: rel.to_string(),
                            from: intern(field),
                        })
                    })
                    .collect(),
                display: b.display.clone(),
                labels: b
                    .read_model
                    .labels
                    .iter()
                    .filter_map(|l| {
                        let of = b.field(&l.of)?;
                        Some(LabelCol {
                            column: intern(&l.name),
                            of: intern(&of.name),
                            target: table_of(of.single_ref()?)?,
                            field: l.field.as_deref().map(intern),
                            kernel: l.read == manifest::LookupRead::Kernel,
                        })
                    })
                    .collect(),
                erase: crate::erase::ways(b, &|e| table_of(e)),
                names_people: crate::erase::names_people(b),
                label_dependents: vec![],
                rule_dependents: vec![],
                counts: b
                    .read_model
                    .counts
                    .iter()
                    .filter_map(|c| {
                        Some(CountCol {
                            name: intern(&c.name),
                            table: table_of(&c.entity)?,
                            by: intern(&c.by),
                            on: c.on.as_deref().map(intern),
                            where_in: c
                                .where_in
                                .iter()
                                .map(|(k, v)| (intern(k), v.clone()))
                                .collect(),
                            from_today: c.from_today.as_deref().map(intern),
                            in_span: match &c.in_span {
                                None => None,
                                Some(s) => {
                                    let all = manifest::CALENDAR_SPANS;
                                    let at = all.iter().position(|x| *x == s.span)?;
                                    Some((intern(&s.field), at))
                                }
                            },
                            within: c.within.as_deref().map(intern),
                            at_least: c.at_least.iter().map(|(f, n)| (intern(f), *n)).collect(),
                            meets: match &c.meets {
                                None => None,
                                Some(w) => Some(MeetsCol {
                                    table: table_of(&w.entity)?,
                                    by: intern(&w.by),
                                    where_in: (w.where_in.iter())
                                        .map(|(f, v)| (intern(f), v.clone()))
                                        .collect(),
                                    same: w.same.iter().map(|f| intern(f)).collect(),
                                    holds: w.holds.each_ref().map(|f| intern(f)),
                                    days: w.days.each_ref().map(|f| intern(f)),
                                    person: match &w.person {
                                        None => None,
                                        Some(p) => Some(PersonCol {
                                            table: table_of(&p.entity)?,
                                            by: intern(&p.by),
                                            where_in: (p.where_in.iter())
                                                .map(|(f, v)| (intern(f), v.clone()))
                                                .collect(),
                                        }),
                                    },
                                }),
                            },
                            belongs_to: match &c.belongs_to {
                                None => None,
                                Some(w) => Some(BelongsToCol {
                                    table: table_of(
                                        m.blueprint(&c.entity)?.field(&w.on)?.single_ref()?,
                                    )?,
                                    on: intern(&w.on),
                                    where_in: (w.where_in.iter())
                                        .map(|(k, v)| (intern(k), v.clone()))
                                        .collect(),
                                }),
                            },
                            through: match &c.through {
                                None => None,
                                Some(th) => Some(ThroughCol {
                                    table: table_of(&th.entity)?,
                                    by: intern(&th.by),
                                    list: intern(&th.list),
                                }),
                            },
                            measure: match (&c.sum, &c.distinct) {
                                _ if c.days_to_first.is_some() => {
                                    let d = c.days_to_first.as_ref()?;
                                    Measure::DaysToFirst {
                                        from: intern(&d.from),
                                        to: intern(&d.to),
                                    }
                                }
                                (Some(manifest::CountSum { of: Some(of), .. }), _) => {
                                    Measure::SumOf { of: intern(of) }
                                }
                                (
                                    Some(manifest::CountSum {
                                        minutes_between: Some(m),
                                        ..
                                    }),
                                    _,
                                ) => Measure::SumMinutes {
                                    from: intern(&m[0]),
                                    to: intern(&m[1]),
                                },
                                // Neither (refused at load).
                                (Some(_), _) => return None,
                                (None, Some(d)) => Measure::Distinct {
                                    of: intern(&d.of),
                                    with: d.with.iter().map(|n| intern(n)).collect(),
                                },
                                (None, None) => Measure::Rows,
                            },
                        })
                    })
                    .chain(b.read_model.ratios.iter().filter_map(|c| {
                        Some(CountCol {
                            name: intern(&c.name),
                            table: table_of(&b.entity)?,
                            by: "id",
                            on: None,
                            where_in: vec![],
                            from_today: None,
                            in_span: None,
                            within: None,
                            at_least: vec![],
                            meets: None,
                            belongs_to: None,
                            through: None,
                            measure: Measure::Ratio {
                                of: intern(&c.of),
                                over: intern(&c.over),
                            },
                        })
                    }))
                    .chain(b.read_model.fills.iter().filter_map(|c| {
                        Some(CountCol {
                            name: intern(&c.name),
                            table: table_of(&b.entity)?,
                            by: "id",
                            on: None,
                            where_in: vec![],
                            from_today: None,
                            at_least: vec![],
                            meets: None,
                            in_span: None,
                            within: None,
                            belongs_to: None,
                            through: None,
                            measure: Measure::Fill {
                                of: intern(&c.of),
                                over: intern(&c.over),
                                room: c.room.as_deref().map(intern),
                                over_default: c.over_default,
                            },
                        })
                    }))
                    .chain(b.read_model.ages.iter().filter_map(|c| {
                        Some(CountCol {
                            name: intern(&c.name),
                            table: table_of(&b.entity)?,
                            by: "id",
                            on: None,
                            where_in: vec![],
                            from_today: None,
                            in_span: None,
                            within: None,
                            at_least: vec![],
                            meets: None,
                            belongs_to: None,
                            through: None,
                            measure: Measure::MonthsSince { of: intern(&c.of) },
                        })
                    }))
                    .collect(),
                lookups: b
                    .read_model
                    .lookups
                    .iter()
                    .filter_map(|c| {
                        Some(LookupCol {
                            name: intern(&c.name),
                            table: table_of(&c.entity)?,
                            by: intern(&c.by),
                            on: c.on.as_deref().map(intern),
                            field: c.field.as_deref().map(intern),
                            ty: c
                                .field
                                .as_deref()
                                .and_then(|f| m.blueprint(&c.entity)?.field(f))
                                .map(field_sql_type)
                                .filter(|t| *t != SqlType::Timestamptz)
                                .unwrap_or(SqlType::Text),
                            instant: (c.field.as_deref())
                                .and_then(|f| m.blueprint(&c.entity)?.field(f))
                                .is_some_and(|f| field_sql_type(f) == SqlType::Timestamptz),
                            list: false,
                            kernel: c.read == manifest::LookupRead::Kernel,
                            internal: c.shared_by.is_none()
                                && c.field.as_ref().is_some_and(|f| {
                                    m.blueprint(&c.entity)
                                        .and_then(|t| t.access.as_ref())
                                        .is_some_and(|a| a.internal.contains(f))
                                }),
                            shown_to: (c.shown_to.iter())
                                .filter_map(|s| {
                                    let guardian = s.guardians_of.is_some();
                                    let edge =
                                        |e: &manifest::TimeEdge| (intern(&e.field), e.key.clone());
                                    Some(ShownCol {
                                        column: intern(
                                            s.field.as_ref().or(s.guardians_of.as_ref())?,
                                        ),
                                        role: s.role.clone(),
                                        guardian,
                                        setting: (s.setting.as_ref())
                                            .map(|l| (l.key.clone(), l.value.clone())),
                                        from: s.from.as_ref().map(edge),
                                        until: s.until.as_ref().map(edge),
                                        over: s.over.as_ref().and_then(|o| {
                                            Some(OverCols {
                                                last_day: intern(&o.last_day),
                                                zone: intern(&o.zone),
                                                status: intern(&b.lifecycle.as_ref()?.field),
                                                state: o.state.clone(),
                                            })
                                        }),
                                    })
                                })
                                .collect(),
                            shared: match &c.shared_by {
                                None => None,
                                Some(by) => Some(SharedCol {
                                    by: intern(by),
                                    state: intern(&b.lifecycle.as_ref()?.field),
                                    states: c.states.clone(),
                                    where_in: (c.where_in.iter())
                                        .map(|(f, v)| (intern(f), v.clone()))
                                        .collect(),
                                }),
                            },
                        })
                    })
                    .chain(b.read_model.list_labels.iter().filter_map(|c| {
                        Some(LookupCol {
                            name: intern(&c.name),
                            table: table_of(b.field(&c.of)?.ref_list()?)?,
                            by: intern(&c.of),
                            on: None,
                            field: None,
                            ty: SqlType::Jsonb,
                            instant: false,
                            list: true,
                            kernel: false,
                            internal: false,
                            shown_to: vec![],
                            shared: None,
                        })
                    }))
                    .collect(),
                files: b
                    .fields
                    .iter()
                    .filter(|f| f.ty == FieldType::File)
                    .filter_map(|f| Some((intern(&f.name), f.file.clone()?)))
                    .collect(),
                related: (b.list.related.iter())
                    .filter_map(|r| {
                        Some(RelatedCol {
                            name: intern(&r.name),
                            table: table_of(&r.entity)?,
                            by: intern(&r.by),
                            on: r.on.as_deref().map(intern),
                            where_in: (r.where_in.iter())
                                .map(|(k, v)| (intern(k), v.clone()))
                                .collect(),
                            fields: r.fields.iter().map(|f| intern(f)).collect(),
                            child: None,
                        })
                    })
                    .collect(),
                tree: b.tree.as_ref().map(|x| Tree {
                    closure: intern(&x.closure),
                    parent: intern(&x.parent),
                }),
            });
        }
        // Reverse index of the label copies: who must be rewritten when a target changes.
        let deps: Vec<(&'static str, LabelDependent)> = tables
            .iter()
            .flat_map(|t| {
                t.labels.iter().map(|l| {
                    (
                        l.target,
                        LabelDependent {
                            table: t.name,
                            column: l.column,
                            of: l.of,
                            field: l.field,
                        },
                    )
                })
            })
            .collect();
        for (target, d) in deps {
            if let Some(t) = tables.iter_mut().find(|t| t.name == target) {
                t.label_dependents.push(d);
            }
        }
        // Reverse index of the cross-record rules: whose rules must be checked again when a target row changes.
        let rule_deps: Vec<(&'static str, RuleDependent)> = tables
            .iter()
            .flat_map(|t| {
                // Rules about the moment a field is set (`on_set`) are not invariants of the related rows, unless they
                // name the related fields that ask them again (`also_on`).
                let mut read = crate::command::relations_read(
                    t.record_rules
                        .iter()
                        .filter(|r| r.invariant())
                        .map(|r| r.require.as_str()),
                );
                read.extend(
                    t.record_rules
                        .iter()
                        .flat_map(|r| r.also_on.keys().cloned()),
                );
                t.relations
                    .iter()
                    .filter(move |(name, _)| read.contains(*name))
                    .map(|(name, r)| {
                        (
                            r.table,
                            RuleDependent {
                                table: t.name,
                                relation: name.clone(),
                                on: r.on,
                                to: r.to,
                            },
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        for (target, d) in rule_deps {
            if let Some(t) = tables.iter_mut().find(|t| t.name == target) {
                t.rule_dependents.push(d);
            }
        }
        // Who moves with a row of each table (ADR 046); a start value never moves.
        let followed: Vec<(&'static str, crate::follows::Followed)> = tables
            .iter()
            .flat_map(|t| t.follows.iter().map(move |e| (t.name, e)))
            .filter(|(_, e)| e.decl.holds.is_some())
            .filter_map(|(by, e)| {
                let (on, target) = e.from?;
                let decl = e.decl.clone();
                Some((target, crate::follows::Followed { by, on, decl }))
            })
            .collect();
        for (target, d) in followed {
            if let Some(t) = tables.iter_mut().find(|t| t.name == target) {
                t.followed.push(d);
            }
        }
        // A related set carries its child table, so a filter checks and renders its conditions with the table alone
        // (copied as it stands before this pass: an `exists` never nests, so the copy's own sets are never read).
        let children: BTreeMap<&str, Table> = tables.iter().map(|t| (t.name, t.clone())).collect();
        for t in &mut tables {
            for r in &mut t.related {
                r.child = children.get(r.table).cloned().map(Box::new);
            }
        }
        Self {
            order: tables.iter().map(|t| t.name).collect(),
            tables: tables.into_iter().map(|t| (t.name, t)).collect(),
            schemas: m.schemas.clone(),
            offers: m.offers.clone(),
        }
    }

    /// Checks a json value written to `col` against its declared schema (H9).
    pub fn check_json(&self, col: &Column, v: &serde_json::Value) -> Result<(), String> {
        match col.schema {
            Some(sc) => manifest::check_json(&self.schemas, sc, v),
            None => Ok(()),
        }
    }

    /// The tutoring pack's catalog (must match the generated `generated/tenant_tables.sql`, which the migrations build).
    pub fn builtin() -> Self {
        static C: OnceLock<Catalog> = OnceLock::new();
        C.get_or_init(|| Catalog::from_manifest(manifest::tutoring()))
            .clone()
    }
}

/// The column type of a blueprint field: a decimal's carries its scale (x-decimal-field).
fn field_sql_type(f: &manifest::Field) -> SqlType {
    match f.ty {
        FieldType::Decimal => SqlType::Numeric(f.rules.scale.unwrap_or(0)),
        t => sql_type(t),
    }
}

/// The column type of a blueprint field type.
fn sql_type(t: FieldType) -> SqlType {
    match t {
        FieldType::Uuid => SqlType::Uuid,
        FieldType::Text => SqlType::Text,
        FieldType::Int => SqlType::Int8,
        // A label copying a decimal is refused at load (x-decimal-field, part A); a field goes through
        // `field_sql_type`.
        FieldType::Decimal => SqlType::Numeric(6),
        FieldType::Bool => SqlType::Bool,
        FieldType::Timestamp => SqlType::Timestamptz,
        FieldType::Date => SqlType::Date,
        // A file field holds its file's metadata (ADR 031); the bytes live behind the files port.
        FieldType::Json | FieldType::File => SqlType::Jsonb,
    }
}
