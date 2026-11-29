//! Occurrences module: one dated delivery of a service (a lesson, a visit, a shift), the periods and series that
//! produce them, their derived status, presence and reports.
//!
//! Uses only `kernel-api` ports: the record store (`Records`, whose `Write::Deliver` puts messages in the outbox),
//! settings, timers and, for online
//! occurrences, the `VideoRooms` capability. It never sees other tenants' data, SQL, or a connection; the kernel
//! adds the tenant predicate and the caller's access filter to every call and checks every state change against
//! the blueprint's lifecycle. State names, rules and offsets come from the blueprint and declared config.
pub mod derived;
pub mod groups;
pub mod periods;
pub mod recurrence;
pub mod reports;
pub mod series;

use std::sync::Arc;

use kernel_api::{
    ConfigKey, DateTime, Dir, ListQuery, Op, PortError, PortResult, Reason, Record, RecordId,
    Records, RequestCtx, RoomRequest, Settings, Utc, Uuid, Value, VideoRooms, Write, read,
    settings,
};
use manifest::{Blueprint, Manifest};

/// The blueprint and table this module implements (its binding to the pack; debt H4: to come from its module
/// manifest like the commands it runs).
pub const BLUEPRINT: &str = "occurrence";
pub const ENTITY: &str = "occurrences";
/// This module's id in the pack's module manifests (`packs/<pack>/modules/<id>.yaml`): which tenants have it on is
/// config (`modules.enabled`), and the blueprint commands it runs are bound there (`bindings`), never named here.
pub const MODULE: &str = "scheduling";

/// A blueprint command this module runs, by the slot name its manifest binds to one (`bindings`). The fitness test
/// `h4_module_slots_are_bound_and_bindings_used` checks every slot is bound and every binding is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot(pub &'static str);

/// The command that freezes a report (subject only).
pub(crate) const SEAL: Slot = Slot("seal");
/// The command that calls off one occurrence of a series.
pub(crate) const VOID_ONE: Slot = Slot("void_one");
/// The command that moves one occurrence to a new slot: a series edit runs it on an occurrence that has children
/// (a joint session), so its blueprint's command cascade moves each child with its own guards, trail and messages.
pub(crate) const MOVE_ONE: Slot = Slot("move_one");

/// What a slot is bound to: the table of the bound entity and the command name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bound {
    pub table: String,
    pub command: String,
}

/// The table and command the pack binds to `slot` for this module. A pack without the module or the binding is a
/// wiring error of the host, reported as internal.
pub fn bound(m: &Manifest, slot: Slot) -> PortResult<Bound> {
    let b = m
        .module(MODULE)
        .and_then(|md| md.binding(slot.0))
        .ok_or_else(|| PortError::Internal(format!("{MODULE}: slot {} is not bound", slot.0)))?;
    let table = m
        .blueprint(&b.entity)
        .map(|bp| bp.table.clone())
        .ok_or_else(|| {
            PortError::Internal(format!("{MODULE}: slot {} has no blueprint", slot.0))
        })?;
    Ok(Bound {
        table,
        command: b.command.clone(),
    })
}

/// H11: limits are declared keys.
const SERIES_READ_MAX: ConfigKey = ConfigKey("series.read_max_occurrences");
const TITLE_MAX_LENGTH: ConfigKey = ConfigKey("record.title_max_length");
const TENANT_ZONE: ConfigKey = ConfigKey("tenant.time_zone");

/// The module's view of one occurrence.
#[derive(Debug, Clone, PartialEq)]
pub struct Occurrence {
    pub id: RecordId,
    pub site_id: Uuid,
    pub provider_id: Uuid,
    pub beneficiary_id: Uuid,
    pub substitute_id: Option<Uuid>,
    pub status: String,
    pub title: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub video_join_url: Option<String>,
    pub series_id: Option<Uuid>,
    pub original_start: Option<DateTime<Utc>>,
    pub time_zone: Option<String>,
    /// Edited on its own ("this"): series-wide edits leave it alone.
    pub overridden: bool,
    /// May take place on a closed day of its site's calendar.
    pub closed_day_allowed: bool,
    /// The blueprint's kind, as stored (fixed at creation; with the delivery mode it chooses the lifecycle variant).
    pub kind: Option<String>,
    /// The joint session this occurrence is one provider's part of (planning step 8).
    pub parent_id: Option<Uuid>,
    pub classroom_id: Option<Uuid>,
    /// The kernel's version of the row: an update says which version it was computed from (GT13).
    pub version: i64,
}

impl Occurrence {
    pub fn from_record(r: &Record) -> PortResult<Self> {
        let data = read::json(r, "data")?;
        Ok(Self {
            id: RecordId(read::uuid(r, "id")?),
            site_id: read::uuid(r, "site_id")?,
            provider_id: read::uuid(r, "provider_id")?,
            beneficiary_id: read::uuid(r, "beneficiary_id")?,
            substitute_id: read::opt_uuid(r, "substitute_id")?,
            status: read::text(r, "status")?,
            title: read::text(r, "title")?,
            starts_at: read::time(r, "starts_at")?,
            ends_at: read::time(r, "ends_at")?,
            video_join_url: data
                .get("video")
                .and_then(|v| v.get("join_url"))
                .and_then(|v| v.as_str())
                .map(String::from),
            series_id: read::opt_uuid(r, "series_id")?,
            original_start: read::opt_time(r, "original_start")?,
            time_zone: read::opt_text(r, "time_zone")?,
            overridden: matches!(r.get("overridden"), Some(Value::Bool(true))),
            closed_day_allowed: matches!(r.get("closed_day_allowed"), Some(Value::Bool(true))),
            kind: read::opt_text(r, "kind")?,
            parent_id: read::opt_uuid(r, "parent_id")?,
            classroom_id: read::opt_uuid(r, "classroom_id")?,
            version: read::int(r, manifest::VERSION)?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewOccurrence {
    pub site_id: Uuid,
    pub provider_id: Uuid,
    pub beneficiary_id: Uuid,
    pub substitute_id: Option<Uuid>,
    /// The room it takes (a classroom): double booking of the room is refused (step 4).
    pub classroom_id: Option<Uuid>,
    pub title: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    /// Open a video room through the capability port.
    pub online: bool,
    /// Take place even on a closed day of the site's calendar (otherwise refused with `occurrence.closed_day`).
    pub allow_closed_day: bool,
    /// The blueprint's kind (its default when `None`).
    pub kind: Option<String>,
    /// The joint session this occurrence is one provider's part of: the caller must see it (`ref`).
    pub parent_id: Option<Uuid>,
}

/// Fields that may change. `None` leaves a field as it is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OccurrencePatch {
    pub status: Option<String>,
    pub title: Option<String>,
    pub starts_at: Option<DateTime<Utc>>,
    pub ends_at: Option<DateTime<Utc>>,
    pub substitute_id: Option<Option<Uuid>>,
    /// The version the patch was computed from (required by the kernel: `record.version_required`, then
    /// `record.stale` when another write came in between).
    pub version: Option<i64>,
}

pub struct Occurrences<R, V, S> {
    records: R,
    video: V,
    settings: S,
    blueprint: Arc<Blueprint>,
    /// A preview (`?dry_run=true`): the same unit of work with every check, rolled back (`Records::dry_run`).
    run: Run,
}

/// How a module write ends: committed, or run with every check and rolled back (a preview). A preview gives the
/// answer the write would give, refusals included (a conflict lists the clashes the caller may see and counts the
/// others, exactly as the write does), and writes, plans and sends nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Run {
    #[default]
    Commit,
    Preview,
}

impl Run {
    pub fn preview(dry_run: bool) -> Self {
        if dry_run { Run::Preview } else { Run::Commit }
    }

    /// Runs `writes` as one unit of work, or previews them.
    pub(crate) async fn writes<R: Records>(
        self,
        records: &R,
        ctx: &RequestCtx,
        writes: Vec<Write>,
    ) -> PortResult<Vec<Record>> {
        match self {
            Run::Commit => records.batch(ctx, writes).await,
            Run::Preview => records.dry_run(ctx, writes).await,
        }
    }
}

impl<R: Records, V: VideoRooms, S: Settings> Occurrences<R, V, S> {
    /// `blueprint` is the pack's occurrence blueprint (states come from its lifecycle).
    pub fn new(records: R, video: V, settings: S, blueprint: Arc<Blueprint>) -> Self {
        Self {
            records,
            video,
            settings,
            blueprint,
            run: Run::Commit,
        }
    }

    /// The same module with its writes previewed (or committed).
    pub fn with_run(self, run: Run) -> Self {
        Self { run, ..self }
    }

    /// Occurrences starting before `before`, latest first. Only what the caller may see is returned.
    pub async fn list(
        &self,
        ctx: &RequestCtx,
        before: DateTime<Utc>,
        limit: u32,
    ) -> PortResult<Vec<Occurrence>> {
        Ok(self
            .list_rows(ctx, before, limit)
            .await?
            .into_iter()
            .map(|(o, _)| o)
            .collect())
    }

    /// [`Occurrences::list`] with each stored row (for the kernel's row flags).
    pub async fn list_rows(
        &self,
        ctx: &RequestCtx,
        before: DateTime<Utc>,
        limit: u32,
    ) -> PortResult<Vec<(Occurrence, Record)>> {
        let q = ListQuery::default()
            .filter("starts_at", Op::Lt, Value::Time(before))
            .order("starts_at", Dir::Desc)
            .limit(limit.max(1));
        self.records
            .list(ctx, ENTITY, q)
            .await?
            .into_iter()
            .map(|r| Ok((Occurrence::from_record(&r)?, r)))
            .collect()
    }

    pub async fn detail(&self, ctx: &RequestCtx, id: RecordId) -> PortResult<Occurrence> {
        Occurrence::from_record(&self.records.get(ctx, ENTITY, id).await?)
    }

    pub async fn create(&self, ctx: &RequestCtx, new: NewOccurrence) -> PortResult<Occurrence> {
        check_title(&self.settings, ctx, &new.title).await?;
        // Checked before a video room is opened; the kernel checks the same blueprint rule on the stored row.
        check_window(new.starts_at, new.ends_at)?;
        // One holiday rule for one-offs and series: the site's calendar (inherited down the org tree), in the
        // site's zone.
        if !new.allow_closed_day {
            let zone = settings::text_at(&self.settings, ctx, TENANT_ZONE, new.site_id).await?;
            let day = recurrence::local(new.starts_at, recurrence::zone(&zone)?).date();
            let closed =
                settings::dates_at(&self.settings, ctx, series::CLOSED_DAYS, new.site_id).await?;
            if closed.contains(&day) {
                return Err(PortError::Refused(
                    Reason::new("occurrence.closed_day").with("day", day.to_string()),
                ));
            }
        }
        let id = Uuid::now_v7();
        let mut data = serde_json::json!({});
        // A preview opens no room: the capability is an outside effect a rollback cannot undo.
        if new.online && self.run == Run::Commit {
            let room = self
                .video
                .open_room(
                    ctx,
                    RoomRequest {
                        occurrence: RecordId(id),
                        starts_at: new.starts_at,
                        ends_at: new.ends_at,
                    },
                )
                .await?;
            data =
                serde_json::json!({"video": {"room_id": room.room_id, "join_url": room.join_url}});
        }
        let mut r = Record::new();
        r.insert("id".into(), Value::Uuid(id));
        r.insert("site_id".into(), Value::Uuid(new.site_id));
        r.insert("provider_id".into(), Value::Uuid(new.provider_id));
        r.insert("beneficiary_id".into(), Value::Uuid(new.beneficiary_id));
        r.insert(
            "substitute_id".into(),
            new.substitute_id.map_or(Value::Null, Value::Uuid),
        );
        if let Some(room) = new.classroom_id {
            r.insert("classroom_id".into(), Value::Uuid(room));
        }
        r.insert("title".into(), Value::Text(new.title));
        r.insert("starts_at".into(), Value::Time(new.starts_at));
        r.insert("ends_at".into(), Value::Time(new.ends_at));
        r.insert("data".into(), Value::Json(data.clone()));
        r.insert(
            "closed_day_allowed".into(),
            Value::Bool(new.allow_closed_day),
        );
        if let Some(k) = new.kind {
            r.insert("kind".into(), Value::Text(k));
        }
        if let Some(p) = new.parent_id {
            r.insert("parent_id".into(), Value::Uuid(p));
        }
        let created = match self.run {
            Run::Commit => self.records.create(ctx, ENTITY, r).await,
            Run::Preview => self
                .run
                .writes(
                    &self.records,
                    ctx,
                    vec![Write::Create {
                        entity: ENTITY.into(),
                        fields: r,
                    }],
                )
                .await
                .and_then(|v| v.into_iter().next().ok_or(PortError::NotFound)),
        };
        match created {
            Ok(rec) => Occurrence::from_record(&rec),
            Err(e) => {
                // Do not leave a room behind for an occurrence that was refused.
                if let Some(room) = data.pointer("/video/room_id").and_then(|v| v.as_str()) {
                    let _ = self.video.close_room(ctx, room).await;
                }
                Err(e)
            }
        }
    }

    pub async fn update(
        &self,
        ctx: &RequestCtx,
        id: RecordId,
        patch: OccurrencePatch,
    ) -> PortResult<Occurrence> {
        let mut r = Record::new();
        if let Some(s) = patch.status {
            let known = self
                .blueprint
                .lifecycle
                .as_ref()
                .is_some_and(|l| l.has_state(&s));
            if !known {
                return Err(PortError::Invalid(
                    Reason::new("occurrence.unknown_status").with("status", s),
                ));
            }
            r.insert("status".into(), Value::Text(s));
        }
        if let Some(t) = patch.title {
            check_title(&self.settings, ctx, &t).await?;
            r.insert("title".into(), Value::Text(t));
        }
        // The window rule (end after start) is the blueprint's record rule, checked by the kernel on the row as
        // written for every writer; the module no longer reads the record to check it.
        if let Some(s) = patch.starts_at {
            r.insert("starts_at".into(), Value::Time(s));
        }
        if let Some(e) = patch.ends_at {
            r.insert("ends_at".into(), Value::Time(e));
        }
        if let Some(sub) = patch.substitute_id {
            r.insert("substitute_id".into(), sub.map_or(Value::Null, Value::Uuid));
        }
        if r.is_empty() {
            return Err(PortError::invalid("record.nothing_to_change"));
        }
        if let Some(v) = patch.version {
            r.insert(manifest::VERSION.into(), Value::Int(v));
        }
        if self.run == Run::Preview {
            let w = Write::Update {
                entity: ENTITY.into(),
                id,
                fields: r,
            };
            let out = self.run.writes(&self.records, ctx, vec![w]).await?;
            return Occurrence::from_record(out.first().ok_or(PortError::NotFound)?);
        }
        Occurrence::from_record(&self.records.update(ctx, ENTITY, id, r).await?)
    }
}

pub(crate) async fn check_title<S: Settings>(s: &S, ctx: &RequestCtx, t: &str) -> PortResult<()> {
    let max = settings::int(s, ctx, TITLE_MAX_LENGTH).await?;
    if t.trim().is_empty() || i64::try_from(t.len()).map_or(true, |n| n > max) {
        return Err(PortError::Invalid(
            Reason::new("record.title_length")
                .with("min", 1)
                .with("max", max),
        ));
    }
    Ok(())
}

pub(crate) fn check_window(s: DateTime<Utc>, e: DateTime<Utc>) -> PortResult<()> {
    if e <= s {
        return Err(PortError::invalid("occurrence.ends_before_start"));
    }
    Ok(())
}

/// Occurrences of one series, any status (regeneration and edits need the cancelled ones too).
pub(crate) async fn of_series<R: Records, S: Settings>(
    records: &R,
    settings: &S,
    ctx: &RequestCtx,
    series: Uuid,
) -> PortResult<Vec<Occurrence>> {
    let max = settings::int(settings, ctx, SERIES_READ_MAX).await?;
    let q = ListQuery::default()
        .filter("series_id", Op::Eq, Value::Uuid(series))
        .order("starts_at", Dir::Asc)
        .limit(u32::try_from(max).unwrap_or(u32::MAX));
    records
        .list(ctx, ENTITY, q)
        .await?
        .iter()
        .map(Occurrence::from_record)
        .collect()
}

#[cfg(test)]
mod tests;
