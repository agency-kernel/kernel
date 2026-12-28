//! Reports: what happened in one occurrence. Created as a draft when the occurrence reaches a state the blueprint
//! names (`on_enter`), written by its author, frozen once signed. Signing is `subject_only`: nobody signs on
//! someone's behalf (ADR 004); the kernel refuses it when the actor is not the subject.
use std::collections::BTreeMap;

use manifest::Manifest;

use crate::{Bound, SEAL, bound};
use kernel_api::{
    DateTime, ListQuery, Op, PortError, PortResult, Record, RecordId, Records, RequestCtx, Utc,
    Uuid, Value, read,
};

pub const ENTITY: &str = "reports";
/// The occurrence's field that says it is over and has a report: whoever writes it is asked for it then.
const OPENED: &str = "has_report";
/// When its report was last asked for: the reminders of a report not written count from it.
const ASKED_AT: &str = "report_asked_at";
/// The occurrence's field that says its report is out of sight ([`WITHHELD`]), copied by the report's own records.
const REPORT_STATE: &str = "report_state";
const WITHHELD: &str = "withheld";

#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub id: RecordId,
    pub occurrence_id: Uuid,
    pub author_id: Uuid,
    pub beneficiary_id: Uuid,
    pub status: String,
    /// Answers by template field id (declared schema `report_body`, H9).
    pub body: BTreeMap<String, String>,
    pub signed_at: Option<kernel_api::DateTime<kernel_api::Utc>>,
    /// The kernel's version of the row (GT13).
    pub version: i64,
}

impl Report {
    pub fn from_record(r: &Record) -> PortResult<Self> {
        Ok(Self {
            id: RecordId(read::uuid(r, "id")?),
            occurrence_id: read::uuid(r, "occurrence_id")?,
            author_id: read::uuid(r, "author_id")?,
            beneficiary_id: read::uuid(r, "beneficiary_id")?,
            status: read::text(r, "status")?,
            body: serde_json::from_value(read::json(r, "body")?)
                .map_err(|e| PortError::Internal(format!("report body: {e}")))?,
            signed_at: read::opt_time(r, "signed_at")?,
            version: read::int(r, manifest::VERSION)?,
        })
    }
}

/// The draft report of an occurrence, authored by its provider. One per occurrence (unique): a second draft is
/// a no-op, and one with no pupil named has none (a report is about a pupil). An occurrence may be settled again (a late attendance), so the report is looked for first: the unique
/// index's refusal would undo the whole unit of work, the new state with it. The caller has just written the
/// occurrence, which orders two settlements of one.
pub async fn draft<R: Records>(
    records: &R,
    ctx: &RequestCtx,
    occurrence: &Record,
) -> PortResult<()> {
    let Some(pupil) = read::opt_uuid(occurrence, "beneficiary_id")? else {
        return Ok(());
    };
    let session = RecordId(read::uuid(occurrence, "id")?);
    let id = Value::Uuid(session.0);
    let q = ListQuery::default()
        .filter("occurrence_id", Op::Eq, id.clone())
        .limit(1);
    if !records.list(ctx, ENTITY, q).await?.is_empty() {
        return Ok(());
    }
    let r = Record::from([
        ("occurrence_id".to_string(), id),
        (
            "site_id".to_string(),
            Value::Uuid(read::uuid(occurrence, "site_id")?),
        ),
        (
            "author_id".to_string(),
            Value::Uuid(read::uuid(occurrence, "provider_id")?),
        ),
        ("beneficiary_id".to_string(), Value::Uuid(pupil)),
        // Its session's pair, so the pair counts its reports (D14).
        (
            crate::PAIR_FIELD.to_string(),
            read::opt_uuid(occurrence, crate::PAIR_FIELD)?.map_or(Value::Null, Value::Uuid),
        ),
    ]);
    match records.create(ctx, ENTITY, r).await {
        Ok(_) => Ok(()),
        Err(PortError::Refused(r)) if r.code == "record.duplicate" => Ok(()),
        Err(e) => Err(e),
    }
}

/// Marks an occurrence that has a report, in the unit of work that settled it: once it is over, that its report is asked
/// for ([`OPENED`], once: a report that opened when the session started is asked for only then, one still to open is not
/// asked for at all, and one out of sight is asked for when it comes back), since when ([`ASKED_AT`], anew when it comes back), and whether the report is out of sight in the state it is in ([`REPORT_STATE`]).
pub async fn mark<R: Records>(
    records: &R,
    ctx: &RequestCtx,
    occurrence: &Record,
    now: DateTime<Utc>,
    withheld: bool,
) -> PortResult<()> {
    let mut set = Record::new();
    let hidden = occurrence.get(REPORT_STATE) == Some(&Value::Text(WITHHELD.to_string()));
    let asked = occurrence.get(OPENED) == Some(&Value::Bool(true));
    if !withheld && read::time(occurrence, "ends_at")? <= now && (!asked || hidden) {
        // Written once: a write of the same value sends the first message again.
        if !asked {
            set.insert(OPENED.to_string(), Value::Bool(true));
        }
        set.insert(ASKED_AT.to_string(), Value::Time(now));
    }
    let state = match withheld {
        true => Value::Text(WITHHELD.to_string()),
        false => Value::Null,
    };
    if occurrence.get(REPORT_STATE).unwrap_or(&Value::Null) != &state {
        set.insert(REPORT_STATE.to_string(), state);
    }
    if set.is_empty() {
        return Ok(());
    }
    let session = RecordId(read::uuid(occurrence, "id")?);
    let q = ListQuery::default()
        .filter("occurrence_id", Op::Eq, Value::Uuid(session.0))
        .limit(1);
    if records.list(ctx, ENTITY, q).await?.is_empty() {
        return Ok(());
    }
    let version = Value::Int(read::int(occurrence, manifest::VERSION)?);
    set.insert(manifest::VERSION.to_string(), version);
    records.update(ctx, crate::ENTITY, session, set).await?;
    Ok(())
}

pub struct Reports<R> {
    records: R,
    /// The command bound to the module's `seal` slot (the report blueprint's subject-only command).
    seal: Bound,
}

impl<R: Records> Reports<R> {
    /// `manifest` binds the command that signs a report (module manifest `bindings`).
    pub fn new(records: R, manifest: &Manifest) -> PortResult<Self> {
        Ok(Self {
            records,
            seal: bound(manifest, SEAL)?,
        })
    }

    pub async fn get(&self, ctx: &RequestCtx, id: RecordId) -> PortResult<Report> {
        Report::from_record(&self.records.get(ctx, ENTITY, id).await?)
    }

    pub async fn of_occurrence(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
    ) -> PortResult<Option<Report>> {
        let q = ListQuery::default()
            .filter("occurrence_id", Op::Eq, Value::Uuid(occurrence.0))
            .limit(1);
        self.records
            .list(ctx, ENTITY, q)
            .await?
            .first()
            .map(Report::from_record)
            .transpose()
    }

    pub async fn write(
        &self,
        ctx: &RequestCtx,
        id: RecordId,
        version: i64,
        body: BTreeMap<String, String>,
    ) -> PortResult<Report> {
        let r = Record::from([
            ("body".to_string(), Value::Json(serde_json::json!(body))),
            (manifest::VERSION.to_string(), Value::Int(version)),
        ]);
        Report::from_record(&self.records.update(ctx, ENTITY, id, r).await?)
    }

    /// Signs the report: only its author, acting for themself. The blueprint's `set` stamps `signed_at`.
    pub async fn sign(&self, ctx: &RequestCtx, id: RecordId) -> PortResult<Report> {
        let b = &self.seal;
        let r = self
            .records
            .command(ctx, &b.table, id, &b.command, Record::new(), Record::new())
            .await?;
        Report::from_record(&r)
    }
}
