//! A room's head count: the people a session seats against the seats of its room, checked by every route that gives a
//! session its room, its places or a participant. Whether a room too small only warns (the preview says `fits`) or
//! refuses is the site's `occurrence.room_seats_policy`. The provider and the organisers take no seat: a room for one
//! holds one learner with their tutor.
//! It judges the choice of a room, places or a participant. A series already accepted keeps its room when more of its
//! dates are planned (a longer pair, a new last day), even where the policy changed since.
use std::collections::BTreeSet;

use kernel_api::{
    ConfigKey, ListQuery, Op, PortError, PortResult, Reason, Record, RecordId, Records, RequestCtx,
    Settings, Uuid, Value, read, settings,
};
use manifest::Blueprint;

use crate::ENTITY;
use crate::derived::PARTICIPATIONS;
use crate::participants::ACTIVE;

const POLICY: ConfigKey = ConfigKey("occurrence.room_seats_policy");
const READ_MAX: ConfigKey = ConfigKey("occurrence.participations_read_max");
const REFUSE: &str = "refuse";
const CLASSROOMS: &str = "classrooms";

/// The participation roles that take a seat: those the blueprint gives the session's beneficiary.
pub(crate) fn seated_roles(b: &Blueprint) -> BTreeSet<String> {
    b.participants
        .iter()
        .filter(|(_, fields)| fields.iter().any(|f| f == "beneficiary_id"))
        .map(|(role, _)| role.clone())
        .collect()
}

/// A session's own number of places, when it (or the change to it) gives one.
pub(crate) fn places(r: &Record) -> Option<i64> {
    match r.get("max_participants") {
        Some(Value::Int(n)) => Some(*n),
        _ => None,
    }
}

/// The seats of `room`, when its site refuses a room too small; `None` when it only warns.
async fn limit<R: Records, S: Settings>(
    records: &R,
    settings: &S,
    ctx: &RequestCtx,
    (site, room): (Uuid, Uuid),
) -> PortResult<Option<i64>> {
    if settings::text_at(settings, ctx, POLICY, site).await? != REFUSE {
        return Ok(None);
    }
    let room = records.get(ctx, CLASSROOMS, RecordId(room)).await?;
    read::int(&room, "capacity").map(Some)
}

fn fits(seats: i64, people: i64) -> PortResult<()> {
    if people <= seats {
        return Ok(());
    }
    Err(PortError::Refused(
        Reason::new("occurrence.room_too_small")
            .with("seats", seats)
            .with("expected", people),
    ))
}

/// Refuses `people` in `room` when it has fewer seats and its site refuses that (`occurrence.room_too_small`).
pub(crate) async fn check<R: Records, S: Settings>(
    records: &R,
    settings: &S,
    ctx: &RequestCtx,
    (site, room): (Uuid, Option<Uuid>),
    people: i64,
) -> PortResult<()> {
    let Some(room) = room else {
        return Ok(());
    };
    match limit(records, settings, ctx, (site, room)).await? {
        Some(seats) => fits(seats, people),
        None => Ok(()),
    }
}

/// The same refusal for one session as it would be stored (without an `id` when it is new), `more` added to it. A part
/// of a joint session is counted with the other live parts in its room.
pub(crate) async fn check_session<R: Records, S: Settings>(
    records: &R,
    settings: &S,
    ctx: &RequestCtx,
    b: &Blueprint,
    session: &Record,
    more: Option<Uuid>,
) -> PortResult<()> {
    let Some(room) = read::opt_uuid(session, "classroom_id")? else {
        return Ok(());
    };
    let at = (read::uuid(session, "site_id")?, room);
    let Some(seats) = limit(records, settings, ctx, at).await? else {
        return Ok(());
    };
    let own = read::opt_uuid(session, "id")?;
    let mut parts = vec![session.clone()];
    if let Some(parent) = read::opt_uuid(session, "parent_id")? {
        parts.extend(others(records, settings, ctx, b, (parent, room), own).await?);
    }
    let mut who = BTreeSet::new();
    let mut free = 0;
    for (n, part) in parts.iter().enumerate() {
        let mut here = learners(records, settings, ctx, b, part).await?;
        here.extend(more.filter(|_| n == 0));
        // the places a part keeps for people not named yet
        let named = i64::try_from(here.len()).unwrap_or(i64::MAX);
        free += (places(part).unwrap_or(0) - named).max(0);
        who.extend(here);
    }
    fits(seats, free + i64::try_from(who.len()).unwrap_or(i64::MAX))
}

/// The live parts of joint session `parent` in `room`, but for the part `own`.
async fn others<R: Records, S: Settings>(
    records: &R,
    settings: &S,
    ctx: &RequestCtx,
    b: &Blueprint,
    (parent, room): (Uuid, Uuid),
    own: Option<Uuid>,
) -> PortResult<Vec<Record>> {
    let cap = settings::int(settings, ctx, READ_MAX).await?;
    let q = ListQuery::default()
        .filter("parent_id", Op::Eq, Value::Uuid(parent))
        .filter("classroom_id", Op::Eq, Value::Uuid(room))
        .limit(u32::try_from(cap).unwrap_or(u32::MAX));
    let ended = b.conflicts.as_ref().map(|c| c.ignore_states.as_slice());
    let mut out = vec![];
    for part in records.list(ctx, ENTITY, q).await? {
        let live = !ended.unwrap_or(&[]).contains(&read::text(&part, "status")?);
        if live && read::opt_uuid(&part, "id")? != own {
            out.push(part);
        }
    }
    Ok(out)
}

/// The people one session seats: its beneficiary, if it has one, and every participant with a seated role, each
/// once.
async fn learners<R: Records, S: Settings>(
    records: &R,
    settings: &S,
    ctx: &RequestCtx,
    b: &Blueprint,
    session: &Record,
) -> PortResult<BTreeSet<Uuid>> {
    let mut who = BTreeSet::from_iter(read::opt_uuid(session, "beneficiary_id")?);
    if let Some(id) = read::opt_uuid(session, "id")? {
        let roles = seated_roles(b);
        let cap = settings::int(settings, ctx, READ_MAX).await?;
        let q = ListQuery::default()
            .filter("occurrence_id", Op::Eq, Value::Uuid(id))
            .filter("status", Op::Eq, Value::Text(ACTIVE.into()))
            .limit(u32::try_from(cap).unwrap_or(u32::MAX));
        for p in records.list(ctx, PARTICIPATIONS, q).await? {
            if roles.contains(&read::text(&p, "role")?) {
                who.insert(read::uuid(&p, "party_id")?);
            }
        }
    }
    Ok(who)
}
