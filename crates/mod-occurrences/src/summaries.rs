//! Event summaries (G46, RULE-SYN-001..003): one free text per field event, opened empty when the event starts
//! (blueprint `on_enter`, effect `summary.open`) and written by staff or its provider through the summary's own
//! commands, which keep the first writer and time.
use kernel_api::{PortError, PortResult, Record, Records, RequestCtx, Value, read};

pub const ENTITY: &str = "event_summaries";

/// Opens the event's summary, empty, with the event's site, provider and activity. One per event (unique): a second open,
/// such as a derivation run again, is a no-op.
pub async fn open<R: Records>(
    records: &R,
    ctx: &RequestCtx,
    occurrence: &Record,
) -> PortResult<()> {
    let copy = |f: &str| read::uuid(occurrence, f).map(Value::Uuid);
    let r = Record::from([
        ("occurrence_id".to_string(), copy("id")?),
        ("site_id".to_string(), copy("site_id")?),
        ("provider_id".to_string(), copy("provider_id")?),
        (
            "activity_id".to_string(),
            read::opt_uuid(occurrence, "activity_id")?.map_or(Value::Null, Value::Uuid),
        ),
    ]);
    match records.create(ctx, ENTITY, r).await {
        Ok(_) => Ok(()),
        Err(PortError::Refused(r)) if r.code == "record.duplicate" => Ok(()),
        Err(e) => Err(e),
    }
}
