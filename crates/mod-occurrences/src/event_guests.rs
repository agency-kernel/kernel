//! Guests of an event (k-event-guests): a pupil without an account who came, saved by name and contact where the site
//! allows it. Which contacts are asked, how long a guest is kept after the event and how many one event may have are the
//! agency's settings; who may add or read one is Cedar's, and erasing them is the pack's nightly automation.
//!
//! A guest is written by a create, whose values the history does not keep, never by a command, whose inputs it does.
use kernel_api::{
    ConfigKey, ListQuery, Op, PortError, PortResult, Reason, Record, RecordId, Records, RequestCtx,
    Settings, Uuid, Value, VideoRooms, read, settings,
};

use crate::booking::ROUNDS;
use crate::{ENTITY, Occurrences, Run, texts};

const GUESTS: &str = "event_guests";
const ENABLED: ConfigKey = ConfigKey("event_guest.enabled");
const CONTACTS: ConfigKey = ConfigKey("event_guest.contacts");
const KEEP_DAYS: ConfigKey = ConfigKey("event_guest.keep_days");
const PER_EVENT: ConfigKey = ConfigKey("event_guest.per_event_max");

/// A guest as staff enter them. `contacts` are (field, value) pairs.
#[derive(Clone)]
pub struct Guest {
    pub first_name: String,
    pub last_name: String,
    pub contacts: Vec<(&'static str, String)>,
}

fn invalid(code: &str, field: &str) -> PortError {
    PortError::Invalid(Reason::new(code).with("field", field))
}

impl<R: Records, V: VideoRooms, S: Settings> Occurrences<R, V, S> {
    /// Saves `guest` at `occurrence`. When the event is moved meanwhile, or somebody else takes the same number, both are
    /// read again; still beaten to every number after `ROUNDS`, the caller is told to try again.
    pub async fn add_guest(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        guest: Guest,
    ) -> PortResult<Record> {
        let mut round = 1;
        loop {
            match self.add_guest_once(ctx, occurrence, guest.clone()).await {
                Err(PortError::Refused(r))
                    if round < ROUNDS
                        && ["event_guest.event_moved", "record.duplicate"]
                            .contains(&r.code.as_str()) =>
                {
                    round += 1;
                }
                Err(PortError::Refused(r)) if r.code == "record.duplicate" => {
                    return Err(PortError::refused(kernel_api::CONTENDED));
                }
                done => return done,
            }
        }
    }

    /// The event is read under the caller's own view first. Blank contacts count as not given.
    async fn add_guest_once(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        guest: Guest,
    ) -> PortResult<Record> {
        let o = self.records.get(ctx, ENTITY, occurrence).await?;
        let site = read::uuid(&o, "site_id")?;
        if !settings::bool_at(&self.settings, ctx, ENABLED, site).await? {
            return Err(PortError::refused("event_guest.off"));
        }
        let mut r = Record::from([
            ("occurrence_id".into(), Value::Uuid(occurrence.0)),
            ("site_id".into(), Value::Uuid(site)),
            ("ends_at".into(), Value::Time(read::time(&o, "ends_at")?)),
        ]);
        for (field, name) in [
            ("first_name", guest.first_name),
            ("last_name", guest.last_name),
        ] {
            r.insert(field.into(), Value::Text(name.trim().into()));
        }
        let asked = texts(&self.settings, ctx, CONTACTS).await?;
        let mut given = false;
        for (field, value) in guest.contacts {
            let value = value.trim();
            if value.is_empty() {
                continue;
            }
            if !asked.iter().any(|a| a == field) {
                return Err(invalid("event_guest.contact_not_asked", field));
            }
            r.insert(field.into(), Value::Text(value.into()));
            given = true;
        }
        if let (false, Some(first)) = (given, asked.first()) {
            return Err(invalid("event_guest.contact_required", first));
        }
        let days = settings::int(&self.settings, ctx, KEEP_DAYS).await?;
        r.insert("keep_days".into(), Value::Int(days));
        let place = self.next_place(ctx, occurrence.0).await?;
        r.insert("place_no".into(), Value::Int(place));
        match self.run {
            Run::Commit => self.records.create(ctx, GUESTS, r).await,
            Run::Preview => {
                let w = kernel_api::Write::Create {
                    entity: GUESTS.into(),
                    fields: r,
                };
                let done = self.records.dry_run(ctx, vec![w]).await?;
                done.into_iter().next().ok_or(PortError::NotFound)
            }
        }
    }

    /// The number of the event's next guest. One event holds so many, the erased ones counted: they came too, and a guest
    /// is never deleted.
    async fn next_place(&self, ctx: &RequestCtx, occurrence: Uuid) -> PortResult<i64> {
        let max = settings::int(&self.settings, ctx, PER_EVENT).await?;
        let limit = u32::try_from(max).unwrap_or(u32::MAX);
        let q = ListQuery::default()
            .filter("occurrence_id", Op::Eq, Value::Uuid(occurrence))
            .limit(limit);
        let taken = self.records.list(ctx, GUESTS, q).await?.len();
        if taken < limit as usize {
            return Ok(i64::try_from(taken).unwrap_or(i64::MAX).saturating_add(1));
        }
        Err(PortError::Refused(
            Reason::new("event_guest.full").with("max", max),
        ))
    }
}
