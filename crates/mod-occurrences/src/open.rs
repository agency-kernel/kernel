//! A school the agency suspended or closed takes no new session (k-session-planning-rights): a create, a series, an
//! extension, a move and a longer session are refused (`occurrence.site_closed`) while its profile is in another state
//! than its open one. What is planned there already stays, and is held, cancelled, shortened or edited where it stands;
//! time added to a session under way (`add_time`) is part of holding it. A site without a profile is
//! open. Read as the declared principal `calendar`, like the holidays: whoever plans may see no profile.
//!
//! Where the agency asks for it, the same sessions also need the school to be at a step of its partnership
//! (`occurrence.needs_site_step`). And a new session, like someone put on one there is, only takes people who work in its
//! mode (`occurrence.needs_person_mode`): whoever writes a session or a participation asks it here.
use kernel_api::{
    ConfigKey, ListQuery, Op, PortError, PortResult, Reason, Record, Records, RequestCtx, Settings,
    Uuid, Value, read, settings,
};

use crate::checks::WINDOWS_READ_MAX;
use crate::commitment::People;
use crate::holidays::{PROFILES, Reader};

const OPEN: &str = "active";
/// `kind:step` pairs: a listed kind of session is planned at a school at one of its steps; any other kind anywhere.
const STEPS: ConfigKey = ConfigKey("occurrence.needs_site_step");
/// The kinds of session whose people must take part in its delivery mode.
const MODES: ConfigKey = ConfigKey("occurrence.needs_person_mode");

/// Refuses a session of `kind` at `site` when the agency does not work there now, or not yet.
pub(crate) async fn check(
    records: &impl Records,
    settings: &impl Settings,
    reader: Reader,
    ctx: &RequestCtx,
    (site, kind): (Uuid, &str),
) -> PortResult<()> {
    let q = ListQuery::default()
        .filter("org_unit_id", Op::Eq, Value::Uuid(site))
        .limit(1);
    let rows = records.list(&reader(ctx.tenant), PROFILES, q).await?;
    let Some(p) = rows.first() else {
        return Ok(());
    };
    if read::text(p, "status")? != OPEN {
        return Err(PortError::refused("occurrence.site_closed"));
    }
    let steps = crate::texts(settings, ctx, STEPS).await?;
    let mut wanted = (steps.iter().filter_map(|s| s.split_once(':')))
        .filter(|(of, _)| *of == kind)
        .map(|(_, step)| step)
        .peekable();
    let at = read::opt_text(p, "prospection_status")?.unwrap_or_default();
    if wanted.peek().is_some() && !wanted.any(|step| step == at) {
        return Err(PortError::refused("occurrence.site_step"));
    }
    Ok(())
}

/// Refuses a session of `kind` in `mode` to someone of `people` (a field and who it names) whose record says they take
/// part in other modes only: when it is planned, and when they are added to it. Read as whoever plans: what they do not see refuses nothing.
pub(crate) async fn in_mode(
    of: &People,
    (records, settings): (&impl Records, &impl Settings),
    ctx: &RequestCtx,
    (kind, mode): (&str, &str),
    people: &[(&str, Uuid)],
) -> PortResult<()> {
    if !asked(settings, ctx, kind).await? {
        return Ok(());
    }
    let max = settings::int(settings, ctx, WINDOWS_READ_MAX).await?;
    for (field, who) in people {
        let q = ListQuery::default()
            .filter(&of.user, Op::Eq, Value::Uuid(*who))
            .limit(u32::try_from(max).unwrap_or(u32::MAX));
        let rows = records.list(ctx, &of.table, q).await?;
        fits(&rows, field, mode)?;
    }
    Ok(())
}

/// The same for someone whose record is written with their place on the session: `person` is what it will say.
pub(crate) async fn new_in_mode(
    settings: &impl Settings,
    ctx: &RequestCtx,
    (kind, mode): (&str, &str),
    person: &Record,
) -> PortResult<()> {
    if asked(settings, ctx, kind).await? {
        fits(std::slice::from_ref(person), "modes", mode)?;
    }
    Ok(())
}

/// Whether the agency asks the mode of the people of a session of `kind`.
async fn asked(settings: &impl Settings, ctx: &RequestCtx, kind: &str) -> PortResult<bool> {
    let kinds = crate::texts(settings, ctx, MODES).await?;
    Ok(kinds.iter().any(|k| k == kind))
}

/// Refuses, naming `field`, someone whose `records` name modes, and never `mode`.
fn fits(records: &[Record], field: &str, mode: &str) -> PortResult<()> {
    let mut said = (records.iter().map(modes).filter(|m| !m.is_empty())).peekable();
    if said.peek().is_some() && !said.any(|m| m.contains(&mode)) {
        let why = Reason::new("occurrence.person_mode").with("field", field);
        return Err(PortError::Refused(why.with("mode", mode)));
    }
    Ok(())
}

/// The modes a person's record names; none: any.
fn modes(person: &Record) -> Vec<&str> {
    match person.get("modes") {
        Some(Value::Json(serde_json::Value::Array(l))) => {
            l.iter().filter_map(|m| m.as_str()).collect()
        }
        _ => vec![],
    }
}
