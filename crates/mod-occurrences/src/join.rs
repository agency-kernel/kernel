//! Joining a session's video room (G11, row k-video-join-who): the join link of one occurrence, answered only to a
//! person who may join it, only inside its join window (the blueprint's `opens_at` .. `closes_at` instants, from the
//! configured offsets), and only while it is live (not cancelled or archived). Everything else gets the answer an
//! unknown occurrence gets (`NotFound`): whether a session exists, has a room or is outside the window is not told to
//! someone who may not join it. Before the window opens, a person who may join gets its opening time (the page counts
//! down), nothing else.
//!
//! Who may join, always as the signed-in person themself (`ctx.actor`: someone acting for another joins under their
//! own name, never as the person acted for):
//! - a participant: a field the blueprint's `participants` lists holds their id;
//! - an organiser: a participation of theirs with the organiser role (read under their own view, which lets a person
//!   read their own participations); the session is then read as the flow principal, the participation being the
//!   proof of their link to it;
//! - a guardian of a holder of a `video.guardians` role (the kernel's legal authority: a membership's `children`);
//! - staff on a record `video.staff` selects: a holder of one of its roles who sees the session under their own view
//!   (their scope). Their pass is short (the edge's `video.staff_pass_minutes`).
//!
//! The link is the one the video adapter gave when the room was opened, kept in a record of its own
//! (`occurrence_room`) that only the flow principal may see, so no read of the occurrence (one, list, export, search,
//! history) carries it: this route is the only door. Without a room, the edge may pass a link of its own (the demo machine's fake join
//! page, for a test tenant only). The link is read as the flow principal only once every check held.
use std::collections::BTreeSet;

use kernel_api::{
    Cause, ListQuery, Op, PortError, PortResult, RecordId, Records, RequestCtx, Settings, Uuid,
    Value, read,
};

use crate::derived::{Derivation, PARTICIPATIONS, instant_at};
use crate::{ENTITY, ORGANISER, flow};

/// The opening and closing instants of the join window (the blueprint's declared instants).
pub const OPENS_AT: &str = "opens_at";
pub const CLOSES_AT: &str = "closes_at";

/// Who the signed-in person is, as the edge reads it from the kernel (their own memberships): the roles they hold and
/// the people they have legal authority for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Joiner {
    pub roles: BTreeSet<String>,
    pub children: BTreeSet<Uuid>,
}

/// What a person who may join gets inside the window: the room's link, until when it is offered, whether they may
/// share their screen in it (they hold a role the blueprint's `video.screen_share` lists), and whether they join as
/// staff only (no participant, organiser or guardian: a short pass).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinLink {
    pub join_url: String,
    pub closes_at: chrono::DateTime<chrono::Utc>,
    pub screen_share: bool,
    pub staff_pass: bool,
}

/// The answer to a person who may join: the link inside the window, or the window's opening before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinAnswer {
    Link(JoinLink),
    Opens(chrono::DateTime<chrono::Utc>),
}

impl<R: Records, S: Settings> Derivation<R, S> {
    /// The join answer of `occurrence` for the person signed in behind `ctx` (`ctx.actor`, `who` as the kernel knows
    /// them): see the module doc. Anything else is `NotFound`.
    pub async fn join_link(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        no_room: Option<String>,
        who: &Joiner,
    ) -> PortResult<JoinAnswer> {
        // only a person joins: a timer, a webhook or an import never asks for a link
        if ctx.cause != Cause::User {
            return Err(PortError::NotFound);
        }
        // always as themself: someone acting for another person joins under their own name and view
        let own = RequestCtx::user(ctx.tenant, ctx.actor);
        let me = Value::Uuid(ctx.actor.0);
        let q = ListQuery::default()
            .filter("occurrence_id", Op::Eq, Value::Uuid(occurrence.0))
            .filter("party_id", Op::Eq, me.clone())
            .filter("role", Op::Eq, Value::Text(ORGANISER.into()))
            .limit(1);
        let organiser = !self.records.list(&own, PARTICIPATIONS, q).await?.is_empty();
        let (o, seen) = match self.records.get(&own, ENTITY, occurrence).await {
            Ok(o) => (o, true),
            Err(PortError::NotFound) if organiser => (
                self.records.get(&flow(ctx), ENTITY, occurrence).await?,
                false,
            ),
            Err(e) => return Err(e),
        };
        let holds = |fields: &[String]| fields.iter().any(|f| o.get(f) == Some(&me));
        let roles: Vec<&String> = self
            .blueprint
            .participants
            .iter()
            .filter(|(_, fields)| holds(fields))
            .map(|(role, _)| role)
            .collect();
        let video = self.blueprint.video.as_ref();
        let guardian = video.is_some_and(|v| {
            v.guardians.iter().any(|role| {
                self.blueprint.participants.get(role).is_some_and(|fields| {
                    fields.iter().any(
                        |f| matches!(o.get(f), Some(Value::Uuid(p)) if who.children.contains(p)),
                    )
                })
            })
        });
        let staff = seen
            && video.and_then(|v| v.staff.as_ref()).is_some_and(|st| {
                matches!(o.get(&st.field), Some(Value::Text(x)) if st.values.contains(x))
                    && st.roles.iter().any(|r| who.roles.contains(r))
            });
        if roles.is_empty() && !organiser && !guardian && !staff {
            return Err(PortError::NotFound);
        }
        let screen_share = video.is_some_and(|v| roles.iter().any(|r| v.screen_share.contains(r)));
        let staff_pass = roles.is_empty() && !organiser && !guardian;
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
        if now > closes {
            return Err(PortError::NotFound);
        }
        // before the window: only when it opens, so the page counts down (no room is read yet)
        if now < opens {
            return Ok(JoinAnswer::Opens(opens));
        }
        // Every check above ran on the caller's own view (or, for an organiser, on their own participation); the link
        // is internal (no person may see it): read as the flow principal, only now.
        let join_url = crate::room_link(&self.records, ctx, occurrence)
            .await?
            .or(no_room)
            .ok_or(PortError::NotFound)?;
        Ok(JoinAnswer::Link(JoinLink {
            join_url,
            closes_at: closes,
            screen_share,
            staff_pass,
        }))
    }
}
