//! Joining a session's video room (G11): the join link of one occurrence, answered only to a participant of it,
//! only inside its join window (the blueprint's `opens_at` .. `closes_at` instants, from the configured offsets), and
//! only while it is live (not cancelled or archived). Everything else gets the answer an unknown occurrence gets (`NotFound`): whether
//! a session exists, has a room or is outside the window is not told to someone who may not join it.
//!
//! The link is the one the video adapter gave when the room was opened, kept in a record of its own
//! (`occurrence_room`) that only the flow principal may see, so no read of the occurrence (one, list, export, search,
//! history) carries it: this route is the only door. Without a room, the edge may pass a link of its own (the demo machine's fake join
//! page, for a test tenant only). The occurrence is read under the caller's own view first, so a session the caller
//! may not see is unknown before any other check; the link is read as the flow principal only once every check held.
use kernel_api::{
    Cause, PortError, PortResult, RecordId, Records, RequestCtx, Settings, Value, read,
};

use crate::ENTITY;
use crate::derived::{Derivation, instant_at};

/// The opening and closing instants of the join window (the blueprint's declared instants).
pub const OPENS_AT: &str = "opens_at";
pub const CLOSES_AT: &str = "closes_at";

/// What a participant gets: the room's link, until when it is offered, and whether they may share their screen in it
/// (they hold a role the blueprint's `video.screen_share` lists).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinLink {
    pub join_url: String,
    pub closes_at: chrono::DateTime<chrono::Utc>,
    pub screen_share: bool,
}

impl<R: Records, S: Settings> Derivation<R, S> {
    /// The join link of `occurrence` for the person `ctx` acts for (`ctx.subject`): a participant of it (a field the
    /// blueprint's `participants` lists holds their id), within its join window, the session live, its room
    /// open (or, without a room, `no_room` given). Anything else is `NotFound`.
    pub async fn join_link(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        no_room: Option<String>,
    ) -> PortResult<JoinLink> {
        // only a person joins: a timer, a webhook or an import never asks for a link
        if ctx.cause != Cause::User {
            return Err(PortError::NotFound);
        }
        let o = self.records.get(ctx, ENTITY, occurrence).await?;
        let me = Value::Uuid(ctx.subject.0);
        let holds = |fields: &[String]| fields.iter().any(|f| o.get(f) == Some(&me));
        let roles: Vec<&String> = self
            .blueprint
            .participants
            .iter()
            .filter(|(_, fields)| holds(fields))
            .map(|(role, _)| role)
            .collect();
        if roles.is_empty() {
            return Err(PortError::NotFound);
        }
        let screen_share = self
            .blueprint
            .video
            .as_ref()
            .is_some_and(|v| roles.iter().any(|r| v.screen_share.contains(r)));
        // a session that is not live (the states the blueprint's conflicts ignore: cancelled, archived) has no room
        if let (Some(l), Some(c)) = (&self.blueprint.lifecycle, &self.blueprint.conflicts) {
            let state = read::opt_text(&o, &l.field)?;
            if state.is_some_and(|st| c.ignore_states.contains(&st)) {
                return Err(PortError::NotFound);
            }
        }
        let now = self.clock.now(ctx.tenant);
        let opens = instant_at(
            self.manifest,
            &self.settings,
            ctx,
            &self.blueprint,
            OPENS_AT,
            &o,
        )
        .await?;
        let closes = instant_at(
            self.manifest,
            &self.settings,
            ctx,
            &self.blueprint,
            CLOSES_AT,
            &o,
        )
        .await?;
        if now < opens || now > closes {
            return Err(PortError::NotFound);
        }
        // Every check above ran on the caller's own view; the link is internal (no person may see it): read as the
        // flow principal, only now.
        let join_url = crate::room_link(&self.records, ctx, occurrence)
            .await?
            .or(no_room)
            .ok_or(PortError::NotFound)?;
        Ok(JoinLink {
            join_url,
            closes_at: closes,
            screen_share,
        })
    }
}
