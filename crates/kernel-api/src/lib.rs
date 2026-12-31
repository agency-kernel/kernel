//! Ports: the only surface modules and adapters see.
//!
//! Modules describe *what* they read or write (an entity name, field values, simple filters). The kernel decides
//! *how*: tenant transaction, bound `tenant_id` predicate, placement, access filter. Nothing here names a database
//! type, so a module cannot open a connection or write SQL (ADR 003, "one door").
pub mod inbound;
use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;

pub mod checks;
mod lookup;
pub use checks::{CheckCall, CommandCheck};
pub use lookup::{Lookup, LookupKind, LookupQuery, Suggestion};

pub use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeDelta, Utc};
pub use serde_json::Value as Json;
pub use uuid::Uuid;

/// Tenant (agency) id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TenantId(pub Uuid);

/// The signed-in user acting in a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ActorId(pub Uuid);

/// Id of one record of an entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RecordId(pub Uuid);

impl fmt::Display for TenantId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl fmt::Display for RecordId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// The principal every non-human cause acts as. A user token can never carry it (the edge refuses it), and the
/// kernel only treats it as a system principal when the cause is not `User`.
pub const SYSTEM_ACTOR: ActorId = ActorId(Uuid::nil());

/// What triggered a command (ADR 018: transitions declare their cause; the trail stores it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Cause {
    User,
    Timer,
    Webhook,
    Flow,
}

impl Cause {
    pub fn as_str(self) -> &'static str {
        match self {
            Cause::User => "user",
            Cause::Timer => "timer",
            Cause::Webhook => "webhook",
            Cause::Flow => "flow",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "user" => Cause::User,
            "timer" => Cause::Timer,
            "webhook" => Cause::Webhook,
            "flow" => Cause::Flow,
            _ => return None,
        })
    }
}

/// Who is asking, for which tenant, on whose behalf and why. Built by the edge from a verified token (or by a timer,
/// webhook or flow); modules pass it through untouched. `actor` acted; `subject` is the person the command is for
/// (the same as the actor unless someone acts on behalf of another, ADR 004).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestCtx {
    pub tenant: TenantId,
    pub actor: ActorId,
    pub subject: ActorId,
    pub cause: Cause,
}

impl RequestCtx {
    /// A signed-in user acting for themself.
    pub fn user(tenant: TenantId, actor: ActorId) -> Self {
        Self {
            tenant,
            actor,
            subject: actor,
            cause: Cause::User,
        }
    }
    /// A signed-in user acting on behalf of `subject`.
    pub fn on_behalf(tenant: TenantId, actor: ActorId, subject: ActorId) -> Self {
        Self {
            tenant,
            actor,
            subject,
            cause: Cause::User,
        }
    }
    /// A declared principal of one tenant (`automations.yaml` `principals`): a flow cause, acting for itself. Build
    /// it through the manifest (`Manifest::principal_ctx`), which refuses an id the pack does not declare.
    pub fn principal(tenant: TenantId, actor: ActorId) -> Self {
        Self {
            tenant,
            actor,
            subject: actor,
            cause: Cause::Flow,
        }
    }
    /// A system principal (timer, webhook, flow) of one tenant.
    pub fn system(tenant: TenantId, cause: Cause) -> Self {
        Self {
            tenant,
            actor: SYSTEM_ACTOR,
            subject: SYSTEM_ACTOR,
            cause,
        }
    }
}

/// A field value. Deliberately small: the kernel maps it to the column type from table metadata.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Uuid(Uuid),
    Text(String),
    Int(i64),
    /// A decimal field's value (x-decimal-field): its canonical text, exactly the field's scale of decimals, no
    /// exponent (`"12.50"`). Exact: never a float.
    Decimal(String),
    Bool(bool),
    Time(DateTime<Utc>),
    Date(NaiveDate),
    Json(serde_json::Value),
}

/// One record as field name to value.
pub type Record = BTreeMap<String, Value>;

/// Comparison in a list filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Eq,
    Lt,
    Le,
    Gt,
    Ge,
    /// A list field (`uuid_list`, a multiple reference) that contains the value.
    Has,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldFilter {
    pub field: String,
    pub op: Op,
    pub value: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Asc,
    Desc,
}

/// A list request. Filters are AND-ed. The kernel adds the tenant predicate and the caller's access filter.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ListQuery {
    pub filters: Vec<FieldFilter>,
    pub order_by: Option<(String, Dir)>,
    pub limit: Option<u32>,
    /// Rows to skip (offset paging, for back-office lists with a total).
    pub offset: Option<u32>,
    /// Free text matched case-insensitively as a substring of any of the fields (all text fields).
    pub search: Option<(Vec<String>, String)>,
    /// A typed filter (the vocabulary of docs/filters.md), ANDed with the rest. The kernel checks it against the
    /// entity's `list` contract and the filter limits and runs it as SQL inside the caller's view residual, exactly
    /// as a back-office filter: a module never filters what it was given in memory (records 1.1).
    pub filter: Option<ListFilter>,
}

/// A typed list filter: AND and OR groups of terms on the entity's filterable fields (docs/filters.md). Ranges are
/// `from` inclusive and `to` exclusive, with at least one bound.
#[derive(Debug, Clone, PartialEq)]
pub enum ListFilter {
    All(Vec<ListFilter>),
    Any(Vec<ListFilter>),
    Eq(String, Value),
    In(String, Vec<Value>),
    NotIn(String, Vec<Value>),
    Range(String, Option<Value>, Option<Value>),
    IsEmpty(String),
    IsNotEmpty(String),
}

impl ListQuery {
    pub fn filter(mut self, field: &str, op: Op, value: Value) -> Self {
        self.filters.push(FieldFilter {
            field: field.into(),
            op,
            value,
        });
        self
    }
    pub fn order(mut self, field: &str, dir: Dir) -> Self {
        self.order_by = Some((field.into(), dir));
        self
    }
    pub fn limit(mut self, n: u32) -> Self {
        self.limit = Some(n);
        self
    }
    /// ANDs a typed filter with the one already set.
    pub fn typed(mut self, f: ListFilter) -> Self {
        self.filter = Some(match self.filter.take() {
            None => f,
            Some(prev) => ListFilter::All(vec![prev, f]),
        });
        self
    }
}

/// A stable reason code with typed parameters (ADR 024). Codes are declared in `packs/core/reasons.yaml`, each with
/// a translation key `reason.<code>`; clients render by code, never by message text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason {
    pub code: String,
    pub params: BTreeMap<String, serde_json::Value>,
    /// The other refusals of the same check, in check order: a write answers every field, input, rule, guard and
    /// lock refusal of the stage that refused it at once, not the first only (planning step 5, lesson C132).
    /// Empty for a single refusal; never nested (see [`Reason::gather`]).
    pub also: Vec<Reason>,
}

impl Reason {
    pub fn new(code: &str) -> Self {
        Self {
            code: code.to_string(),
            params: BTreeMap::new(),
            also: Vec::new(),
        }
    }
    pub fn with(mut self, name: &str, value: impl Into<serde_json::Value>) -> Self {
        self.params.insert(name.to_string(), value.into());
        self
    }
    /// Several refusals as one: the first, carrying the others in `also` (flattened, exact repeats dropped).
    /// `None` when there is none.
    pub fn gather(all: impl IntoIterator<Item = Reason>) -> Option<Reason> {
        let mut flat: Vec<Reason> = vec![];
        for r in all {
            for one in r.each() {
                if !flat.contains(&one) {
                    flat.push(one);
                }
            }
        }
        let mut it = flat.into_iter();
        let mut first = it.next()?;
        first.also = it.collect();
        Some(first)
    }
    /// Every refusal this reason stands for, itself first, each without `also`.
    pub fn each(self) -> Vec<Reason> {
        let mut also = self.also;
        let first = Reason {
            also: vec![],
            ..self
        };
        let mut out = vec![first];
        for a in also.drain(..) {
            out.extend(a.each());
        }
        out
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.code)?;
        if !self.params.is_empty() {
            write!(f, " {}", serde_json::json!(self.params))?;
        }
        for a in &self.also {
            write!(f, "; {a}")?;
        }
        Ok(())
    }
}

/// Capabilities the kernel offers modules, with the version of their contract (semver). A module manifest names
/// what it needs with a version range (`needs.capabilities`); the kernel refuses a tenant's module set when a needed
/// capability is missing or its version is outside the range (gap 4). Bump the minor version when a port gains a
/// method, the major version when one changes or goes.
pub const CAPABILITIES: [(&str, &str); 6] = [
    ("records", "1.1.0"),
    ("settings", "1.0.0"),
    ("clock", "1.0.0"),
    ("timers", "1.0.0"),
    ("video_rooms", "1.0.0"),
    ("channels", "1.0.0"),
];

/// Reason codes the error kinds without their own reason map to.
pub const NOT_FOUND: &str = "record.not_found";
pub const FORBIDDEN: &str = "access.forbidden";
pub const INTERNAL: &str = "internal.error";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PortError {
    /// Missing, or not visible to this actor (the two are not told apart on purpose).
    #[error("not found")]
    NotFound,
    #[error("forbidden")]
    Forbidden,
    /// The request is malformed (unknown field, wrong type).
    #[error("invalid: {0}")]
    Invalid(Reason),
    /// A business rule refused the command (lifecycle, period end, subject-only).
    #[error("refused: {0}")]
    Refused(Reason),
    /// Temporarily refused, for example writes while the tenant is moving between placements.
    #[error("unavailable: {0}")]
    Unavailable(Reason),
    #[error("internal error")]
    Internal(String),
}

/// A write computed from another version than the stored one (optimistic concurrency, GT13).
pub const STALE: &str = "record.stale";
/// A unit of work Postgres aborted twice for a concurrent one.
pub const CONTENDED: &str = "write.contended";

impl PortError {
    pub fn invalid(code: &str) -> Self {
        PortError::Invalid(Reason::new(code))
    }
    pub fn refused(code: &str) -> Self {
        PortError::Refused(Reason::new(code))
    }
    /// A write computed from a read that another write overtook (`record.stale`), or one Postgres aborted for a
    /// concurrent unit of work (`write.contended`): a runner that read the record itself reads it again and
    /// recomputes, instead of dropping its work.
    pub fn is_recomputable(&self) -> bool {
        matches!(self, PortError::Refused(r) if r.code == STALE || r.code == CONTENDED)
    }
    /// Every error carries a code and parameters (ADR 024). Internal details never leave the server.
    pub fn reason(&self) -> Reason {
        match self {
            PortError::NotFound => Reason::new(NOT_FOUND),
            PortError::Forbidden => Reason::new(FORBIDDEN),
            PortError::Invalid(r) | PortError::Refused(r) | PortError::Unavailable(r) => r.clone(),
            PortError::Internal(_) => Reason::new(INTERNAL),
        }
    }
}

pub type PortResult<T> = Result<T, PortError>;

/// Record storage port. Implemented by the kernel only.
/// One write of a unit of work ([`Records::batch`]).
#[derive(Debug, Clone, PartialEq)]
pub enum Write {
    Create {
        entity: String,
        fields: Record,
    },
    Update {
        entity: String,
        id: RecordId,
        fields: Record,
    },
    Command {
        entity: String,
        id: RecordId,
        command: String,
        /// The caller's inputs, checked against the command's declared inputs and kept in the trail.
        inputs: Record,
        /// Fields the module sets with the command (never one the command declares in `set`).
        fields: Record,
    },
    /// A message a declared flow step sends, written to the outbox in the same transaction (transactional
    /// outbox, ADR 007). A duplicate key is not an error: the write returns `{duplicate: true}` and adds nothing.
    /// Boxed: an intent is much larger than the other writes.
    Deliver(Box<messaging::DeliveryIntent>),
    /// A durable timer job of a declared kind (`provides.jobs`, the blueprint's `derive_job` or `timer_job`) on a
    /// record the caller can see, planned in the same transaction: inside a timer job's unit of work it commits
    /// with the job. Keyed by (kind, record, instant): planning it again adds nothing and returns `{duplicate: true}`.
    Timer(TimerJob),
    /// A file on a record's `file` field, in the unit of work: every check of [`Files::put_file`] (its size, its type
    /// told by the content, the tenant's total, a field written once) and the record update path, so the file commits
    /// with the batch's other writes or not at all. A record the batch creates first is named by the id its create
    /// gives it. Answers the file's metadata: `name`, `type`, `size` and `sha256`.
    File {
        at: FileAt,
        name: String,
        bytes: Vec<u8>,
    },
    /// A person the caller brings in (k-tutor-creates-pupil): their record of `entity`, a blueprint with
    /// `person_status`, created as the caller with no account, at `unit`. Then the kernel's own writes mint the
    /// person's id, give it the one role the record's kind carries at that unit, and make it the record's person.
    /// Acting as themself only, at a unit where they hold a role, with the access rules and rules of a plain create.
    /// Refused as `identity.same_person` when a record of that kind the caller sees bears the same `same_person`
    /// values, and as `identity.same_name_here`, which says no more, when one they do not see at that unit does.
    /// `actor` is only a name: later writes of the batch that hold it get the minted id in its place.
    Person {
        entity: String,
        fields: Record,
        actor: Uuid,
        unit: Uuid,
    },
}

pub trait Records: Send + Sync {
    fn list(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        query: ListQuery,
    ) -> impl Future<Output = PortResult<Vec<Record>>> + Send;
    fn get(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
    ) -> impl Future<Output = PortResult<Record>> + Send;
    /// Inserts a record. `tenant_id` must not be given; `id` is generated when absent.
    fn create(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        fields: Record,
    ) -> impl Future<Output = PortResult<Record>> + Send;
    /// Changes the given fields of one record and returns the new state. A change of the lifecycle field must be a
    /// declared transition for the context's cause. `fields` must carry `version`, the record's version the change
    /// was computed from (`record.version_required`); another one than the stored version is `record.stale`. The
    /// blueprint's record rules hold on the row as written.
    fn update(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        fields: Record,
    ) -> impl Future<Output = PortResult<Record>> + Send;
    /// Runs a command declared in the entity's blueprint (a named transition, for example `sign`): checks its
    /// cause, its `subject_only` rule, its declared inputs, its guards, the field locks and the edit access, moves
    /// the lifecycle and sets `fields` and the command's declared `set` fields. `inputs` are kept in the trail.
    /// `fields` with any field of its own must carry `version` like an update; a bare transition may. A command
    /// without `to` (a module's, on a record without a lifecycle) moves no state and sets only its fields and `set`.
    fn command(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        command: &str,
        inputs: Record,
        fields: Record,
    ) -> impl Future<Output = PortResult<Record>> + Send;
    /// A unit of work: the writes run in order in one transaction, with the same checks as one by one; the first
    /// refusal or error undoes all of them. Returns each write's new state.
    fn batch(
        &self,
        ctx: &RequestCtx,
        writes: Vec<Write>,
    ) -> impl Future<Output = PortResult<Vec<Record>>> + Send;
    /// The same unit of work with every check (inputs, guards, locks, lifecycle, access), rolled back at the end:
    /// returns what [`Records::batch`] would return, or its first refusal, and writes nothing.
    fn dry_run(
        &self,
        ctx: &RequestCtx,
        writes: Vec<Write>,
    ) -> impl Future<Output = PortResult<Vec<Record>>> + Send;
}

/// Files on records (ADR 031): one file per record and `file` field. A put is an update of that field: the record's
/// `edit`, the field among its update fields, not in a read-only state. A hidden or unknown record is `NotFound`.
pub trait Files: Send + Sync {
    /// Stores `bytes` as the field's file, replacing the one before in the same unit of work. The type is told by
    /// the content, never by `name`, which is kept as display text only. Returns the file's metadata, which the
    /// record's field now holds.
    fn put_file(
        &self,
        ctx: &RequestCtx,
        at: &FileAt,
        name: &str,
        bytes: Vec<u8>,
    ) -> impl Future<Output = PortResult<FileMeta>> + Send;

    /// The field's file, read as the field is: `view` on the record, and `view_internal` when the field is internal.
    /// A hidden, unknown or forbidden record, or a field without a file, is `NotFound` alike.
    fn get_file(
        &self,
        ctx: &RequestCtx,
        at: &FileAt,
    ) -> impl Future<Output = PortResult<StoredFile>> + Send;

    /// Removes the field's file: an update of the field to null (the record's `edit`, the field among its update
    /// fields, not in a read-only state), its bytes removed in the same unit of work. No file is `NotFound`.
    fn delete_file(
        &self,
        ctx: &RequestCtx,
        at: &FileAt,
    ) -> impl Future<Output = PortResult<()>> + Send;
}

/// Where a file belongs: a `file` field of one record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileAt {
    pub entity: String,
    pub id: RecordId,
    pub field: String,
}

/// What a record's `file` field holds (never the bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMeta {
    /// Display name: the client's name with path parts and control characters removed, length capped.
    pub name: String,
    /// The type sniffed from the content (`pdf`, `png`, `jpeg`, `webp`, or the field's text type).
    pub kind: String,
    pub size: i64,
    /// Hex SHA-256 of the bytes.
    pub sha256: String,
}

/// A file as read: the field's metadata and the bytes it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFile {
    pub meta: FileMeta,
    pub bytes: Vec<u8>,
}

/// Capability port for video rooms (ADR 010). Adapters implement it; modules depend on the trait only.
pub trait VideoRooms: Send + Sync {
    fn open_room(
        &self,
        ctx: &RequestCtx,
        request: RoomRequest,
    ) -> impl Future<Output = PortResult<Room>> + Send;
    fn close_room(
        &self,
        ctx: &RequestCtx,
        room_id: &str,
    ) -> impl Future<Output = PortResult<()>> + Send;
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoomRequest {
    /// The occurrence (session) the room belongs to.
    pub occurrence: RecordId,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Room {
    pub room_id: String,
    pub join_url: String,
}

// Shared references and `Arc`s of a port are ports too, so one kernel or adapter can serve many modules.
impl<T: Records> Records for &T {
    fn list(
        &self,
        c: &RequestCtx,
        e: &str,
        q: ListQuery,
    ) -> impl Future<Output = PortResult<Vec<Record>>> + Send {
        (**self).list(c, e, q)
    }
    fn get(
        &self,
        c: &RequestCtx,
        e: &str,
        id: RecordId,
    ) -> impl Future<Output = PortResult<Record>> + Send {
        (**self).get(c, e, id)
    }
    fn create(
        &self,
        c: &RequestCtx,
        e: &str,
        f: Record,
    ) -> impl Future<Output = PortResult<Record>> + Send {
        (**self).create(c, e, f)
    }
    fn update(
        &self,
        c: &RequestCtx,
        e: &str,
        id: RecordId,
        f: Record,
    ) -> impl Future<Output = PortResult<Record>> + Send {
        (**self).update(c, e, id, f)
    }
    fn command(
        &self,
        c: &RequestCtx,
        e: &str,
        id: RecordId,
        n: &str,
        i: Record,
        f: Record,
    ) -> impl Future<Output = PortResult<Record>> + Send {
        (**self).command(c, e, id, n, i, f)
    }
    fn batch(
        &self,
        c: &RequestCtx,
        w: Vec<Write>,
    ) -> impl Future<Output = PortResult<Vec<Record>>> + Send {
        (**self).batch(c, w)
    }
    fn dry_run(
        &self,
        c: &RequestCtx,
        w: Vec<Write>,
    ) -> impl Future<Output = PortResult<Vec<Record>>> + Send {
        (**self).dry_run(c, w)
    }
}
impl<T: Records> Records for std::sync::Arc<T> {
    fn list(
        &self,
        c: &RequestCtx,
        e: &str,
        q: ListQuery,
    ) -> impl Future<Output = PortResult<Vec<Record>>> + Send {
        (**self).list(c, e, q)
    }
    fn get(
        &self,
        c: &RequestCtx,
        e: &str,
        id: RecordId,
    ) -> impl Future<Output = PortResult<Record>> + Send {
        (**self).get(c, e, id)
    }
    fn create(
        &self,
        c: &RequestCtx,
        e: &str,
        f: Record,
    ) -> impl Future<Output = PortResult<Record>> + Send {
        (**self).create(c, e, f)
    }
    fn update(
        &self,
        c: &RequestCtx,
        e: &str,
        id: RecordId,
        f: Record,
    ) -> impl Future<Output = PortResult<Record>> + Send {
        (**self).update(c, e, id, f)
    }
    fn command(
        &self,
        c: &RequestCtx,
        e: &str,
        id: RecordId,
        n: &str,
        i: Record,
        f: Record,
    ) -> impl Future<Output = PortResult<Record>> + Send {
        (**self).command(c, e, id, n, i, f)
    }
    fn batch(
        &self,
        c: &RequestCtx,
        w: Vec<Write>,
    ) -> impl Future<Output = PortResult<Vec<Record>>> + Send {
        (**self).batch(c, w)
    }
    fn dry_run(
        &self,
        c: &RequestCtx,
        w: Vec<Write>,
    ) -> impl Future<Output = PortResult<Vec<Record>>> + Send {
        (**self).dry_run(c, w)
    }
}
impl<T: VideoRooms> VideoRooms for &T {
    fn open_room(
        &self,
        c: &RequestCtx,
        r: RoomRequest,
    ) -> impl Future<Output = PortResult<Room>> + Send {
        (**self).open_room(c, r)
    }
    fn close_room(&self, c: &RequestCtx, id: &str) -> impl Future<Output = PortResult<()>> + Send {
        (**self).close_room(c, id)
    }
}
impl<T: VideoRooms> VideoRooms for std::sync::Arc<T> {
    fn open_room(
        &self,
        c: &RequestCtx,
        r: RoomRequest,
    ) -> impl Future<Output = PortResult<Room>> + Send {
        (**self).open_room(c, r)
    }
    fn close_room(&self, c: &RequestCtx, id: &str) -> impl Future<Output = PortResult<()>> + Send {
        (**self).close_room(c, id)
    }
}

/// Time source. Per tenant, so non-production tenants can run on a controlled clock (ADR 023).
pub trait Clock: Send + Sync {
    fn now(&self, tenant: TenantId) -> DateTime<Utc>;
}

impl<T: Clock + ?Sized> Clock for std::sync::Arc<T> {
    fn now(&self, tenant: TenantId) -> DateTime<Utc> {
        (**self).now(tenant)
    }
}

/// A declared configuration key (ADR 024). Every key used in code is written as `ConfigKey("...")` and must be
/// declared in `packs/core/config-registry.yaml`, which also names its consumer crate (fitness test).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ConfigKey(pub &'static str);

/// Resolved configuration: registry default, then pack overlay, then tenant overlay (ADR 011).
pub trait Settings: Send + Sync {
    /// The value of a declared key for what the caller is doing (`targets`, the closed `applies_when` vocabulary,
    /// ADR 011, H10): the highest level that sets the key answers, and within it the most specific matching value.
    /// The audience is never the caller's word: the implementation takes it from the resolved principal.
    fn setting_for(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        targets: &targets::Targets,
    ) -> impl Future<Output = PortResult<serde_json::Value>> + Send;

    /// The value with no caller targets. Values targeted by programme, mode or platform do not apply; a key that
    /// varies by audience still answers for the principal's roles.
    fn setting(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
    ) -> impl Future<Output = PortResult<serde_json::Value>> + Send {
        async move {
            self.setting_for(ctx, key, &targets::Targets::default())
                .await
        }
    }

    /// The value of a declared key for one record the caller reads (ADR 011, groups, 26 Dec): the targets come from
    /// the record and the principal, never from the caller. The record's `mode`, `programme` and `kind` fields (as
    /// the vocabulary or its variants name them) and its org unit, the principal's roles; a dimension the record
    /// does not give is absent. A record the caller may not read is not found. The default reads with no targets,
    /// so a key that takes groups is refused (`config.target_missing`), never answered without its record.
    fn setting_for_record(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        entity: &str,
        id: RecordId,
    ) -> impl Future<Output = PortResult<serde_json::Value>> + Send {
        let _ = (entity, id);
        self.setting(ctx, key)
    }

    /// The value of a declared key at an org unit of the caller's tenant (ADR 011, org-unit level): for a key
    /// with the `org_unit` scope, the value set at the unit or its nearest ancestor answers (`inherit: nearest`),
    /// or every level's list combined (`inherit: union`); otherwise, and when no unit of the branch sets it, the
    /// tenant level and below answer as for [`Settings::setting`]. Only the unit's own branch of the caller's
    /// tenant is read: never a sibling's, a descendant's or another tenant's value. A unit the tenant does not
    /// have reads as one with no value set.
    fn setting_at(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        org_unit: Uuid,
    ) -> impl Future<Output = PortResult<serde_json::Value>> + Send;
}

impl<T: Settings> Settings for &T {
    fn setting_for(
        &self,
        c: &RequestCtx,
        k: ConfigKey,
        t: &targets::Targets,
    ) -> impl Future<Output = PortResult<serde_json::Value>> + Send {
        (**self).setting_for(c, k, t)
    }
    fn setting_for_record(
        &self,
        c: &RequestCtx,
        k: ConfigKey,
        e: &str,
        id: RecordId,
    ) -> impl Future<Output = PortResult<serde_json::Value>> + Send {
        (**self).setting_for_record(c, k, e, id)
    }
    fn setting_at(
        &self,
        c: &RequestCtx,
        k: ConfigKey,
        u: Uuid,
    ) -> impl Future<Output = PortResult<serde_json::Value>> + Send {
        (**self).setting_at(c, k, u)
    }
}

impl<T: Settings> Settings for std::sync::Arc<T> {
    fn setting_for(
        &self,
        c: &RequestCtx,
        k: ConfigKey,
        t: &targets::Targets,
    ) -> impl Future<Output = PortResult<serde_json::Value>> + Send {
        (**self).setting_for(c, k, t)
    }
    fn setting_for_record(
        &self,
        c: &RequestCtx,
        k: ConfigKey,
        e: &str,
        id: RecordId,
    ) -> impl Future<Output = PortResult<serde_json::Value>> + Send {
        (**self).setting_for_record(c, k, e, id)
    }
    fn setting_at(
        &self,
        c: &RequestCtx,
        k: ConfigKey,
        u: Uuid,
    ) -> impl Future<Output = PortResult<serde_json::Value>> + Send {
        (**self).setting_at(c, k, u)
    }
}

pub mod assistant;
pub mod calendar;
pub mod connections;
pub mod content;
pub mod crm;
pub mod secrets;
pub mod training;
pub mod write_check;

/// The closed vocabulary of target dimensions (ADR 011, H10): what a config value, a screen, an overlay, a message
/// template variant (and, later, an automation) may be restricted to. The dimensions are fixed here; their values
/// come from the pack's `targets.yaml` (never free text), checked at load and on every resolution.
pub mod targets {
    use std::collections::BTreeSet;

    /// One dimension. Adding one is a kernel change: the vocabulary is closed on purpose.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub enum Dimension {
        /// Line of business (a programme the agency runs).
        Programme,
        /// Delivery mode (for example in person or remote).
        Mode,
        /// Client platform the request comes from.
        Platform,
        /// Role set of the principal (any of its roles), or how a message reached its Party.
        Audience,
        /// Site or org unit.
        OrgUnit,
        /// Period or campaign.
        Period,
        /// Kind of a record, fixed at its creation (the type a pack gives it): chooses a blueprint's
        /// lifecycle variant (ADR 018) and may target screens and labels like any other dimension.
        Kind,
    }

    impl Dimension {
        pub const ALL: [Dimension; 7] = [
            Dimension::Programme,
            Dimension::Mode,
            Dimension::Platform,
            Dimension::Audience,
            Dimension::OrgUnit,
            Dimension::Period,
            Dimension::Kind,
        ];
        pub fn as_str(self) -> &'static str {
            match self {
                Dimension::Programme => "programme",
                Dimension::Mode => "mode",
                Dimension::Platform => "platform",
                Dimension::Audience => "audience",
                Dimension::OrgUnit => "org_unit",
                Dimension::Period => "period",
                Dimension::Kind => "kind",
            }
        }
        pub fn parse(s: &str) -> Option<Self> {
            Self::ALL.into_iter().find(|d| d.as_str() == s)
        }
    }

    /// What a request, a message or a screen is for. An absent value is unknown: a condition on it does not hold.
    #[derive(Debug, Clone, PartialEq, Eq, Default)]
    pub struct Targets {
        pub programme: Option<String>,
        pub mode: Option<String>,
        pub platform: Option<String>,
        /// Every value held at once (a principal's roles); a condition holds if it names one of them.
        pub audience: BTreeSet<String>,
        pub org_unit: Option<String>,
        pub period: Option<String>,
        pub kind: Option<String>,
        /// The dimensions the context has no value for (a record without a mode). A key that takes groups is read
        /// only once each dimension it lists is set or named here (`config.target_missing`), so leaving a target
        /// out cannot skip a group (ADR 011, 26 Dec).
        pub absent: BTreeSet<Dimension>,
    }

    impl Targets {
        /// The single value of a dimension (`None` for the audience, which is a set).
        pub fn one(&self, d: Dimension) -> Option<&str> {
            match d {
                Dimension::Programme => self.programme.as_deref(),
                Dimension::Mode => self.mode.as_deref(),
                Dimension::Platform => self.platform.as_deref(),
                Dimension::OrgUnit => self.org_unit.as_deref(),
                Dimension::Period => self.period.as_deref(),
                Dimension::Kind => self.kind.as_deref(),
                Dimension::Audience => None,
            }
        }
        /// Does the dimension hold `value`?
        pub fn holds(&self, d: Dimension, value: &str) -> bool {
            match d {
                Dimension::Audience => self.audience.contains(value),
                _ => self.one(d) == Some(value),
            }
        }
        /// Every (dimension, value) pair set here.
        pub fn pairs(&self) -> Vec<(Dimension, &str)> {
            let mut out: Vec<(Dimension, &str)> = Dimension::ALL
                .into_iter()
                .filter_map(|d| self.one(d).map(|v| (d, v)))
                .collect();
            out.extend(
                self.audience
                    .iter()
                    .map(|a| (Dimension::Audience, a.as_str())),
            );
            out
        }
        /// Sets one value (the audience: adds it).
        pub fn set(&mut self, d: Dimension, value: &str) {
            let v = Some(value.to_string());
            match d {
                Dimension::Programme => self.programme = v,
                Dimension::Mode => self.mode = v,
                Dimension::Platform => self.platform = v,
                Dimension::OrgUnit => self.org_unit = v,
                Dimension::Period => self.period = v,
                Dimension::Kind => self.kind = v,
                Dimension::Audience => {
                    self.audience.insert(value.to_string());
                }
            }
        }
    }

    /// A dimension or value outside the declared vocabulary (load, publish or resolution).
    pub const UNKNOWN_TARGET: &str = "config.unknown_target";
    /// Two equally specific values could both apply to one target (publish), or did (resolution, fail closed).
    pub const AMBIGUOUS_TARGET: &str = "config.ambiguous_target";
    /// A key or id names a target value instead of using `applies_when` (H10).
    pub const TARGET_IN_NAME: &str = "config.target_in_name";
    /// A value targets a dimension its key does not declare (`targets:` in the registry).
    pub const TARGET_NOT_ALLOWED: &str = "config.target_not_allowed";
}

/// Typed reads of settings.
pub mod settings {
    use super::*;

    pub async fn int<S: Settings>(s: &S, ctx: &RequestCtx, key: ConfigKey) -> PortResult<i64> {
        s.setting(ctx, key)
            .await?
            .as_i64()
            .ok_or_else(|| PortError::Internal(format!("config {}: not an integer", key.0)))
    }
    pub async fn text<S: Settings>(s: &S, ctx: &RequestCtx, key: ConfigKey) -> PortResult<String> {
        s.setting(ctx, key)
            .await?
            .as_str()
            .map(String::from)
            .ok_or_else(|| PortError::Internal(format!("config {}: not text", key.0)))
    }

    /// An int key at an org unit ([`Settings::setting_at`]).
    pub async fn int_at<S: Settings>(
        s: &S,
        ctx: &RequestCtx,
        key: ConfigKey,
        unit: Uuid,
    ) -> PortResult<i64> {
        s.setting_at(ctx, key, unit)
            .await?
            .as_i64()
            .ok_or_else(|| PortError::Internal(format!("config {}: not an integer", key.0)))
    }

    /// A bool key at an org unit ([`Settings::setting_at`]).
    pub async fn bool_at<S: Settings>(
        s: &S,
        ctx: &RequestCtx,
        key: ConfigKey,
        unit: Uuid,
    ) -> PortResult<bool> {
        s.setting_at(ctx, key, unit)
            .await?
            .as_bool()
            .ok_or_else(|| PortError::Internal(format!("config {}: not a bool", key.0)))
    }

    /// A text key at an org unit ([`Settings::setting_at`]).
    pub async fn text_at<S: Settings>(
        s: &S,
        ctx: &RequestCtx,
        key: ConfigKey,
        unit: Uuid,
    ) -> PortResult<String> {
        s.setting_at(ctx, key, unit)
            .await?
            .as_str()
            .map(String::from)
            .ok_or_else(|| PortError::Internal(format!("config {}: not text", key.0)))
    }

    /// A date list key at an org unit ([`Settings::setting_at`]): local dates, sorted, each once.
    pub async fn dates_at<S: Settings>(
        s: &S,
        ctx: &RequestCtx,
        key: ConfigKey,
        unit: Uuid,
    ) -> PortResult<std::collections::BTreeSet<chrono::NaiveDate>> {
        let v = s.setting_at(ctx, key, unit).await?;
        let bad = || PortError::Internal(format!("config {}: not a date list", key.0));
        v.as_array()
            .ok_or_else(bad)?
            .iter()
            .map(|d| d.as_str().and_then(|x| x.parse().ok()).ok_or_else(bad))
            .collect()
    }
}

/// One item of a bulk command (planning step 6): the record, and the command's inputs and fields for it.
#[derive(Debug, Clone, PartialEq)]
pub struct BulkItem {
    pub id: RecordId,
    pub inputs: Record,
    pub fields: Record,
}

/// What a bulk command did with one item (its position in the request): done (`refused` is `None`), or refused
/// with exactly the reason the single command would have answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkResult {
    pub item: usize,
    pub id: RecordId,
    pub refused: Option<Reason>,
}

/// A bulk command's job, as the caller who sent it sees it: the job table's state, the number of items, and one
/// result per item run so far, in item order (progress is `results.len()` of `total`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkJob {
    pub id: Uuid,
    pub entity: String,
    pub command: String,
    pub state: String,
    pub total: usize,
    /// Every item is tried and undone: the results say what a real run would answer.
    pub preview: bool,
    pub results: Vec<BulkResult>,
}

/// A due timer job of the kernel's durable job table (ADR 008, docs/automations.md). The kernel plans one per
/// declared blueprint instant (`derived.at`, `timers`) in the transaction of the write that sets it, keyed by
/// (kind, record, instant), so planning the same instant again adds nothing.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TimerJob {
    pub tenant: TenantId,
    pub at: DateTime<Utc>,
    /// What to run, for example `occurrence.derive` (the blueprint's job kinds, `Blueprint::derive_job`).
    pub kind: String,
    pub record: RecordId,
}

/// Module code that runs the timer jobs it declares (`provides.jobs`). The kernel claims a due job under its
/// lease, opens the job's transaction as the timer principal and calls [`TimerHandler::run`] with a unit of work
/// bound to it: the module's reads and writes through `unit` commit together with the job's completion, or not
/// at all, so a crash or a lost lease leaves nothing and the job runs again; a completed job never runs twice.
pub trait TimerHandler: Send + Sync {
    /// Does this handler run jobs of `kind`?
    fn handles(&self, kind: &str) -> bool;
    /// Runs one job. `unit` accepts only `ctx` (the timer principal of the job's tenant); its `dry_run` is
    /// refused (the job's transaction is the unit). Settings are read through `unit` too, never through a kernel the
    /// handler keeps: that opens a second connection while the job holds its records.
    fn run<U: Records + Settings>(
        &self,
        unit: &U,
        ctx: &RequestCtx,
        job: &TimerJob,
    ) -> impl Future<Output = PortResult<()>> + Send;
}

/// No module timers: every timer job is deferred until a runner with a handler takes it.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoTimers;

impl TimerHandler for NoTimers {
    fn handles(&self, _: &str) -> bool {
        false
    }
    async fn run<U: Records + Settings>(
        &self,
        _: &U,
        _: &RequestCtx,
        _: &TimerJob,
    ) -> PortResult<()> {
        Err(PortError::Internal("no timer handler".into()))
    }
}

impl<T: TimerHandler> TimerHandler for std::sync::Arc<T> {
    fn handles(&self, kind: &str) -> bool {
        (**self).handles(kind)
    }
    fn run<U: Records + Settings>(
        &self,
        unit: &U,
        ctx: &RequestCtx,
        job: &TimerJob,
    ) -> impl Future<Output = PortResult<()>> + Send {
        (**self).run(unit, ctx, job)
    }
}

/// Messaging types and the `Channels` port (ADR 007, 010, 023). See `docs/messaging.md`.
pub mod messaging {
    use super::*;
    use std::pin::Pin;

    /// What an adapter does with a message. Every adapter declares exactly one (conformance test).
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub enum ChannelMode {
        /// Nothing leaves the platform: the message is kept for the test API.
        Capture,
        /// A provider's test mode: reaches only the provider's test numbers or inboxes.
        Sandbox,
        /// Real delivery to real people.
        Live,
    }

    impl ChannelMode {
        pub fn as_str(self) -> &'static str {
            match self {
                ChannelMode::Capture => "capture",
                ChannelMode::Sandbox => "sandbox",
                ChannelMode::Live => "live",
            }
        }
    }

    /// A tenant's environment (control plane, `tenants.environment`). It decides which adapter modes are allowed.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub enum Environment {
        Test,
        Staging,
        Production,
    }

    impl Environment {
        pub fn as_str(self) -> &'static str {
            match self {
                Environment::Test => "test",
                Environment::Staging => "staging",
                Environment::Production => "production",
            }
        }
        pub fn parse(s: &str) -> Option<Self> {
            Some(match s {
                "test" => Environment::Test,
                "staging" => Environment::Staging,
                "production" => Environment::Production,
                _ => return None,
            })
        }
    }

    /// How the recipient was reached: themself, or a guardian because they have no usable contact point.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub enum Audience {
        Recipient,
        Guardian,
    }

    impl Audience {
        /// The value templates match in `applies_when.audience`.
        pub fn as_str(self) -> &'static str {
            match self {
                Audience::Recipient => "recipient",
                Audience::Guardian => "guardian",
            }
        }
        /// Every audience the kernel produces: they exclude each other (a message reaches one of them).
        pub const ALL: [Audience; 2] = [Audience::Recipient, Audience::Guardian];
    }

    /// Targets of a message (the closed `applies_when` vocabulary, ADR 011). The enqueuer gives mode, programme,
    /// platform, org unit and period; the dispatcher sets the audience (how the Party was reached).
    pub use crate::targets::Targets;

    /// A message a flow step wants sent: one row of the kernel outbox, written in the transaction of the command
    /// that causes it ([`Write::Deliver`]). The kernel takes channel, template, purpose and fallback from the
    /// declared step, checks `params` against the step's typed payload and refuses a second intent with the same
    /// key `(flow, step, recipient, channel, record, occurrence)` through a unique index.
    #[derive(Debug, Clone, PartialEq)]
    pub struct DeliveryIntent {
        /// The blueprint (entity) declaring the step.
        pub flow: String,
        /// `<timer id>.<notify id>`.
        pub step: String,
        /// The Party the message is for (never an address: the kernel resolves contact points).
        pub recipient: Uuid,
        pub record: RecordId,
        /// What makes this occurrence of the step distinct, for example the timer's instant.
        pub occurrence: String,
        /// Template variables, typed by the step's payload.
        pub params: serde_json::Value,
        pub targets: Targets,
    }

    /// What an adapter is asked to deliver. Built by the dispatcher only.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Message {
        /// The outbox row.
        pub delivery: Uuid,
        /// The Party reached (the recipient or their guardian).
        pub to: Uuid,
        /// Contact point value; `None` for inbox channels (addressed to the Party itself).
        pub address: Option<String>,
        /// Where replies go, on the same channel (a session's tutor); `None`: the channel's own sender.
        pub reply_to: Option<String>,
        /// The name the agency's messages come from, one line; `None`: the channel's own.
        pub sender_name: Option<String>,
        pub channel: String,
        /// Template key (i18n), never text.
        pub template: String,
        /// The variant chosen by `applies_when`.
        pub variant: String,
        pub audience: Audience,
        /// The reached Party's language (BCP-47, canonical: `fr`, `fr-CA`), from the pack's `recipient_locale`;
        /// `None` reads the pack's default language. Texts are looked up in it; values are never translated.
        pub locale: Option<String>,
        pub record: RecordId,
        pub params: serde_json::Value,
        /// The agency's own wording, filled in and escaped for the channel: send it as it is. `None`: the pack's text of
        /// `template` and `variant` in `locale`.
        pub text: Option<String>,
        /// Same for every attempt of one outbox row; providers deduplicate on it.
        pub idempotency_key: String,
        /// The tenant's environment: a live adapter refuses anything but production (second wall).
        pub environment: Environment,
    }

    /// The provider's acceptance of a message.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Receipt {
        pub provider_ref: String,
    }

    pub type SendFuture<'a> = Pin<Box<dyn Future<Output = PortResult<Receipt>> + Send + 'a>>;
    /// `Ok(Some)`: the provider has the message; `Ok(None)`: it never arrived; `Err`: still unknown.
    pub type LookupFuture<'a> =
        Pin<Box<dyn Future<Output = PortResult<Option<Receipt>>> + Send + 'a>>;

    /// Reason code of a send whose outcome is not known (for example a timeout after the request was written).
    /// Returned as `PortError::Unavailable`; the dispatcher does not retry it but asks the adapter later
    /// ([`Channels::lookup`]).
    pub const RESULT_UNKNOWN: &str = "messaging.result_unknown";

    /// How an adapter's channel shows text, and so how user values in placeholders are escaped.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum TextFormat {
        /// SMS, push, plain-text email: control characters (line breaks included) and direction or zero-width
        /// marks become spaces.
        Plain,
        /// HTML email, web inbox: control characters become spaces and `& < > " '` are entities.
        Html,
    }

    fn escape(v: &str, f: TextFormat, out: &mut String) {
        for ch in v.chars() {
            match (ch, f) {
                // Control characters, and the invisible direction and zero-width marks that can disguise text.
                (c, _)
                    if c.is_control()
                        || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}') =>
                {
                    out.push(' ')
                }
                ('&', TextFormat::Html) => out.push_str("&amp;"),
                ('<', TextFormat::Html) => out.push_str("&lt;"),
                ('>', TextFormat::Html) => out.push_str("&gt;"),
                ('"', TextFormat::Html) => out.push_str("&quot;"),
                ('\'', TextFormat::Html) => out.push_str("&#39;"),
                (c, _) => out.push(c),
            }
        }
    }

    /// Text an agency wrote, escaped for `format` before its placeholders are filled (braces are kept). Its own line
    /// breaks stay, so an email keeps its paragraphs; one inside a value never does ([`render`]).
    pub fn escape_text(text: &str, format: TextFormat) -> String {
        let mut out = String::with_capacity(text.len());
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                out.push_str(match format {
                    TextFormat::Plain => "\n",
                    TextFormat::Html => "<br>",
                });
            }
            escape(line.strip_suffix('\r').unwrap_or(line), format, &mut out);
        }
        out
    }

    /// Fills the `{variable}` placeholders of a template text with `params`, each value escaped for `format`.
    /// The template text itself is the pack's (trusted); only the values are escaped. A placeholder without a
    /// value is left as written (publish-time validation makes that impossible for declared steps).
    pub fn render(text: &str, params: &Json, format: TextFormat) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(open) = rest.find('{') {
            out.push_str(&rest[..open]);
            let after = &rest[open + 1..];
            match after.find('}') {
                Some(close) if !after[..close].is_empty() && !after[..close].contains('{') => {
                    let name = &after[..close];
                    match params.get(name) {
                        Some(Json::String(s)) => escape(s, format, &mut out),
                        Some(v) if !v.is_null() => escape(&v.to_string(), format, &mut out),
                        _ => {
                            out.push('{');
                            out.push_str(name);
                            out.push('}');
                        }
                    }
                    rest = &after[close + 1..];
                }
                _ => {
                    out.push('{');
                    rest = after;
                }
            }
        }
        out.push_str(rest);
        out
    }

    /// Messaging port (ADR 010). Object safe, so a dispatcher holds one adapter per channel.
    ///
    /// Contract (checked for every adapter by `adapter_channels::conformance`):
    /// - `mode` and `format` are fixed for the adapter's life;
    /// - the same `idempotency_key` twice is one delivery and the same receipt;
    /// - an empty idempotency key is refused (`messaging.idempotency_key_missing`);
    /// - a live adapter refuses a message whose environment is not production (`messaging.live_outside_production`);
    /// - `Unavailable` means "retry later", `Refused` or `Invalid` mean "never", `Unavailable` with
    ///   [`RESULT_UNKNOWN`] means "the request may have arrived": the dispatcher asks [`Channels::lookup`] later;
    /// - `lookup` answers for a key the adapter accepted (`Some`, same receipt) and one it never got (`None`);
    /// - text is filled with [`Channels::render`]: user values are escaped for the channel's `format`.
    pub trait Channels: Send + Sync {
        fn mode(&self) -> ChannelMode;
        fn format(&self) -> TextFormat;
        fn send<'a>(&'a self, ctx: &'a RequestCtx, msg: &'a Message) -> SendFuture<'a>;
        /// Did the provider get the message with this idempotency key? `None` sends it again: an adapter answers it
        /// only when its provider never got the message, or drops a repeat of the key by itself. Adapters without a
        /// status API keep the default: still unknown. Also asked after a crash between the send and its mark.
        fn lookup<'a>(
            &'a self,
            _ctx: &'a RequestCtx,
            _idempotency_key: &'a str,
        ) -> LookupFuture<'a> {
            Box::pin(async { Err(PortError::Unavailable(Reason::new(RESULT_UNKNOWN))) })
        }
        /// The text sent for a template text and the message's params.
        fn render(&self, text: &str, params: &Json) -> String {
            render(text, params, self.format())
        }
    }

    impl<T: Channels + ?Sized> Channels for std::sync::Arc<T> {
        fn mode(&self) -> ChannelMode {
            (**self).mode()
        }
        fn format(&self) -> TextFormat {
            (**self).format()
        }
        fn send<'a>(&'a self, c: &'a RequestCtx, m: &'a Message) -> SendFuture<'a> {
            (**self).send(c, m)
        }
        fn lookup<'a>(&'a self, c: &'a RequestCtx, k: &'a str) -> LookupFuture<'a> {
            (**self).lookup(c, k)
        }
        fn render(&self, text: &str, params: &Json) -> String {
            (**self).render(text, params)
        }
    }

    /// Where the dispatcher sends a message: to the channel's adapter or to capture.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Route {
        Adapter,
        Capture,
    }

    /// The environment rule (GM4, ADR 023). Capture is the default; non-production tenants never reach a live
    /// adapter; in staging a sandbox adapter is reached only for allow-listed test recipients; test tenants
    /// always capture; production uses the adapter it has.
    pub fn route(env: Environment, adapter: Option<ChannelMode>, allow_listed: bool) -> Route {
        match (env, adapter) {
            (_, None) => Route::Capture,
            (_, Some(ChannelMode::Capture)) => Route::Adapter,
            (Environment::Production, Some(_)) => Route::Adapter,
            (Environment::Staging, Some(ChannelMode::Sandbox)) if allow_listed => Route::Adapter,
            (Environment::Staging, Some(_)) | (Environment::Test, Some(_)) => Route::Capture,
        }
    }
}

pub use messaging::{Channels, DeliveryIntent, Message};

/// Helpers for modules reading records.
pub mod read {
    use super::*;

    pub fn uuid(r: &Record, f: &str) -> PortResult<Uuid> {
        match r.get(f) {
            Some(Value::Uuid(u)) => Ok(*u),
            other => Err(PortError::Internal(format!(
                "field {f}: expected uuid, got {other:?}"
            ))),
        }
    }
    pub fn opt_uuid(r: &Record, f: &str) -> PortResult<Option<Uuid>> {
        match r.get(f) {
            Some(Value::Uuid(u)) => Ok(Some(*u)),
            None | Some(Value::Null) => Ok(None),
            other => Err(PortError::Internal(format!(
                "field {f}: expected uuid, got {other:?}"
            ))),
        }
    }
    pub fn text(r: &Record, f: &str) -> PortResult<String> {
        match r.get(f) {
            Some(Value::Text(s)) => Ok(s.clone()),
            other => Err(PortError::Internal(format!(
                "field {f}: expected text, got {other:?}"
            ))),
        }
    }
    pub fn time(r: &Record, f: &str) -> PortResult<DateTime<Utc>> {
        match r.get(f) {
            Some(Value::Time(t)) => Ok(*t),
            other => Err(PortError::Internal(format!(
                "field {f}: expected time, got {other:?}"
            ))),
        }
    }
    pub fn opt_time(r: &Record, f: &str) -> PortResult<Option<DateTime<Utc>>> {
        match r.get(f) {
            Some(Value::Time(t)) => Ok(Some(*t)),
            None | Some(Value::Null) => Ok(None),
            other => Err(PortError::Internal(format!(
                "field {f}: expected time, got {other:?}"
            ))),
        }
    }
    pub fn opt_text(r: &Record, f: &str) -> PortResult<Option<String>> {
        match r.get(f) {
            Some(Value::Text(s)) => Ok(Some(s.clone())),
            None | Some(Value::Null) => Ok(None),
            other => Err(PortError::Internal(format!(
                "field {f}: expected text, got {other:?}"
            ))),
        }
    }
    pub fn int(r: &Record, f: &str) -> PortResult<i64> {
        match r.get(f) {
            Some(Value::Int(i)) => Ok(*i),
            other => Err(PortError::Internal(format!(
                "field {f}: expected int, got {other:?}"
            ))),
        }
    }
    pub fn date(r: &Record, f: &str) -> PortResult<NaiveDate> {
        match r.get(f) {
            Some(Value::Date(d)) => Ok(*d),
            other => Err(PortError::Internal(format!(
                "field {f}: expected date, got {other:?}"
            ))),
        }
    }
    pub fn json(r: &Record, f: &str) -> PortResult<serde_json::Value> {
        match r.get(f) {
            Some(Value::Json(j)) => Ok(j.clone()),
            None | Some(Value::Null) => Ok(serde_json::Value::Null),
            other => Err(PortError::Internal(format!(
                "field {f}: expected json, got {other:?}"
            ))),
        }
    }
}

#[cfg(test)]
mod reason_tests {
    use super::Reason;

    /// Several refusals become one answer: the first with the others in `also`, flattened, repeats dropped.
    #[test]
    fn refusals_are_gathered_flat_and_once() {
        assert_eq!(Reason::gather([]), None);
        let a = Reason::new("field.too_long").with("field", "title");
        let b = Reason::new("field.missing").with("field", "site_id");
        let c = Reason::new("field.bad_format").with("field", "email");
        let nested = Reason::gather([b.clone(), c.clone()]).unwrap();
        let all = Reason::gather([a.clone(), nested, b.clone()]).unwrap();
        assert_eq!(all.code, "field.too_long");
        assert_eq!(all.also, vec![b.clone(), c.clone()]);
        assert_eq!(all.clone().each(), vec![a, b, c]);
        assert_eq!(
            all.to_string(),
            "field.too_long {\"field\":\"title\"}; field.missing {\"field\":\"site_id\"}; \
             field.bad_format {\"field\":\"email\"}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::messaging::*;

    const ENVS: [Environment; 3] = [
        Environment::Test,
        Environment::Staging,
        Environment::Production,
    ];
    const MODES: [Option<ChannelMode>; 4] = [
        None,
        Some(ChannelMode::Capture),
        Some(ChannelMode::Sandbox),
        Some(ChannelMode::Live),
    ];

    /// Independent statement of GM4 over every input; returns the broken cases of a routing rule.
    fn violations(f: impl Fn(Environment, Option<ChannelMode>, bool) -> Route) -> Vec<String> {
        let mut out = vec![];
        for env in ENVS {
            for mode in MODES {
                for allow in [false, true] {
                    let r = f(env, mode, allow);
                    let reaches = |m: ChannelMode| mode == Some(m) && r == Route::Adapter;
                    let bad = (env != Environment::Production && reaches(ChannelMode::Live))
                        || (env == Environment::Staging && !allow && reaches(ChannelMode::Sandbox))
                        || (env == Environment::Test && reaches(ChannelMode::Sandbox))
                        || (mode.is_none() && r != Route::Capture)
                        // Nothing more restrictive than needed: production reaches its adapter.
                        || (env == Environment::Production && mode.is_some() && r != Route::Adapter);
                    if bad {
                        out.push(format!("{env:?} {mode:?} allow={allow} -> {r:?}"));
                    }
                }
            }
        }
        out
    }

    #[test]
    fn environment_rule_never_reaches_live_outside_production() {
        assert_eq!(violations(route), Vec::<String>::new());
        assert_eq!(
            route(Environment::Staging, Some(ChannelMode::Sandbox), true),
            Route::Adapter,
            "the allow-list is the way through in staging"
        );
    }

    /// The check can fail: broken rules (no environment check, allow-list opening live, test using sandbox)
    /// are all reported.
    #[test]
    fn environment_rule_check_fails_on_broken_rules() {
        assert!(!violations(|_, _, _| Route::Adapter).is_empty());
        assert!(
            !violations(|e, m, a| match (e, m) {
                (Environment::Staging, Some(_)) if a => Route::Adapter,
                _ => route(e, m, a),
            })
            .is_empty(),
            "allow-list opening live in staging"
        );
        assert!(
            !violations(|e, m, a| match (e, m) {
                (Environment::Test, Some(ChannelMode::Sandbox)) => Route::Adapter,
                _ => route(e, m, a),
            })
            .is_empty()
        );
    }

    #[test]
    fn environment_names_round_trip() {
        for e in ENVS {
            assert_eq!(Environment::parse(e.as_str()), Some(e));
        }
        assert_eq!(Environment::parse("prod"), None);
    }

    #[test]
    fn render_escapes_user_values_for_the_channel() {
        let p = serde_json::json!({ "name": "<b>Ann & \"Bo\"</b>\nSTOP", "n": 3 });
        let t = "Hi {name}, {n} left {missing}";
        assert_eq!(
            render(t, &p, TextFormat::Html),
            "Hi &lt;b&gt;Ann &amp; &quot;Bo&quot;&lt;/b&gt; STOP, 3 left {missing}"
        );
        assert_eq!(
            render(t, &p, TextFormat::Plain),
            "Hi <b>Ann & \"Bo\"</b> STOP, 3 left {missing}",
            "no line break injected into an SMS"
        );
        let spoof = serde_json::json!({ "name": "Ann\u{202E}gnp.exe" });
        assert_eq!(render("{name}", &spoof, TextFormat::Plain), "Ann gnp.exe");
        assert_eq!(render("a {b", &p, TextFormat::Plain), "a {b");
        assert_eq!(render("{}x", &p, TextFormat::Plain), "{}x");
    }
}
