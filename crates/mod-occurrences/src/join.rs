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
//!   (their scope; a session the agency's list lets their role read beyond it, `people.read_scopes`, is a record to
//!   read, not a call to join). Their pass is short (the edge's `video.staff_pass_minutes`).
//!
//! The link is the one the video adapter gave when the room was opened, kept in a record of its own
//! (`occurrence_room`) that only the flow principal may see, so no read of the occurrence (one, list, export, search,
//! history) carries it: this route is the only door. Without a room, the edge may pass a link of its own (the demo machine's fake join
//! page, for a test tenant only). The link is read as the flow principal only once every check held.
use std::collections::BTreeSet;

use kernel_api::{
    Cause, ConfigKey, ListQuery, Op, PortError, PortResult, RecordId, Records, RequestCtx,
    Settings, Uuid, Value, read,
};

use crate::derived::{Derivation, PARTICIPATIONS, instant_at};
use crate::participants::ACTIVE;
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
    /// Whether they read the session by their own scope, not only because the agency's list lets their role read it
    /// further (`people.read_scopes`): that opens the record, never its call.
    pub in_scope: bool,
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
    /// The call controls this person gets (row k-call-controls): the names of [`CONTROLS`] whose `video.controls.*`
    /// setting lists one of the ways they join (a participant role, `organiser`, `guardian`, `staff`).
    pub controls: Vec<String>,
    /// The agency's background pictures (`video.backgrounds`), when this person gets the background control.
    pub backgrounds: Vec<String>,
    /// The people whose hand is raised in the call now, with the version they were read at.
    pub hands: crate::board::Hands,
    /// Whether the page asks this person, after hanging up, how the call went (row k-call-rating): `video.rating.ways`
    /// names one of their ways in, and they were not asked for this session yet.
    pub rating: bool,
    /// Whether `video.assistant.ways` names one of this person's ways in (f-ai-assistant): the page offers the session
    /// assistant (crate::assistant), if the agency also switched the feature on.
    pub assistant: bool,
}

/// The call controls, each with the setting that lists who gets it.
pub const CONTROLS: [(&str, ConfigKey); 6] = [
    ("raise_hand", ConfigKey("video.controls.raise_hand")),
    ("people", ConfigKey("video.controls.people")),
    (
        "noise_reduction",
        ConfigKey("video.controls.noise_reduction"),
    ),
    ("devices", ConfigKey("video.controls.devices")),
    ("background", ConfigKey("video.controls.background")),
    ("mic_boost", ConfigKey("video.controls.mic_boost")),
];
const BACKGROUNDS: ConfigKey = ConfigKey("video.backgrounds");
/// How a guardian and staff on a meeting are named in the `video.controls.*` lists (participants by their role).
pub const AS_GUARDIAN: &str = "guardian";
pub const AS_STAFF: &str = "staff";

/// The answer to a person who may join: the link inside the window, or the window's opening before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinAnswer {
    Link(JoinLink),
    Opens(chrono::DateTime<chrono::Utc>),
}

/// How the person signed in is in one session's call, as the module doc's join rules find them: the session as read,
/// their participation roles in it, and whether they are one of its organisers, a guardian of its pupil, or staff
/// on it. Someone who is none of these gets `NotFound` from [`Derivation::seated`].
pub(crate) struct Seated {
    pub o: kernel_api::Record,
    pub roles: Vec<String>,
    pub organiser: bool,
    pub guardian: bool,
    pub staff: bool,
}

impl Seated {
    /// The ways this person is in the call, as the `video.controls.*` and `video.rating.ways` lists name them.
    pub fn ways(&self) -> Vec<&str> {
        let mut ways: Vec<&str> = self.roles.iter().map(|r| r.as_str()).collect();
        if self.organiser {
            ways.push(ORGANISER);
        }
        if self.guardian {
            ways.push(AS_GUARDIAN);
        }
        if self.staff {
            ways.push(AS_STAFF);
        }
        ways
    }

    /// Whether `listed` (a list of ways) names one of this person's.
    pub fn granted(&self, listed: &serde_json::Value) -> bool {
        granted(listed, &self.ways())
    }
}

impl<R: Records, S: Settings> Derivation<R, S> {
    /// Who the person signed in behind `ctx` is in the call of `occurrence`, always as themself (`ctx.actor`, `who` as
    /// the kernel knows them), whatever the time: see the module doc. Nobody in it, a timer or a webhook: `NotFound`.
    pub(crate) async fn seated(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        who: &Joiner,
    ) -> PortResult<Seated> {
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
            // staff read the row of someone taken off, their own included
            .filter("status", Op::Eq, Value::Text(ACTIVE.into()))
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
        let roles: Vec<String> = self
            .blueprint
            .participants
            .iter()
            .filter(|(_, fields)| holds(fields))
            .map(|(role, _)| role.clone())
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
            && who.in_scope
            && video.and_then(|v| v.staff.as_ref()).is_some_and(|st| {
                matches!(o.get(&st.field), Some(Value::Text(x)) if st.values.contains(x))
                    && st.roles.iter().any(|r| who.roles.contains(r))
            });
        if roles.is_empty() && !organiser && !guardian && !staff {
            return Err(PortError::NotFound);
        }
        Ok(Seated {
            o,
            roles,
            organiser,
            guardian,
            staff,
        })
    }

    /// Whether `occurrence` is live (not in a state the blueprint's conflicts ignore: cancelled, archived).
    pub(crate) fn live(&self, o: &kernel_api::Record) -> PortResult<bool> {
        if let (Some(l), Some(c)) = (&self.blueprint.lifecycle, &self.blueprint.conflicts) {
            let state = read::opt_text(o, &l.field)?;
            if state.is_some_and(|st| c.ignore_states.contains(&st)) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The join answer of `occurrence` for the person signed in behind `ctx` (`ctx.actor`, `who` as the kernel knows
    /// them): see the module doc. Anything else is `NotFound`.
    pub async fn join_link(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        no_room: Option<String>,
        who: &Joiner,
    ) -> PortResult<JoinAnswer> {
        let seat = self.seated(ctx, occurrence, who).await?;
        let (o, roles, organiser, guardian) = (&seat.o, &seat.roles, seat.organiser, seat.guardian);
        let video = self.blueprint.video.as_ref();
        let screen_share = video.is_some_and(|v| roles.iter().any(|r| v.screen_share.contains(r)));
        let staff_pass = roles.is_empty() && !organiser && !guardian;
        // a session that is not live (cancelled, archived) has no room
        if !self.live(o)? {
            return Err(PortError::NotFound);
        }
        let now = self.clock.now(ctx.tenant);
        let opens = instant_at(
            self.manifest,
            &self.settings,
            ctx,
            &self.blueprint,
            OPENS_AT,
            o,
        )
        .await?;
        let closes = instant_at(
            self.manifest,
            &self.settings,
            ctx,
            &self.blueprint,
            CLOSES_AT,
            o,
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
        // who this person is in the call, as the control settings name them
        let mut controls = Vec::new();
        for (name, key) in CONTROLS {
            if seat.granted(&self.settings.setting(ctx, key).await?) {
                controls.push(name.to_string());
            }
        }
        let backgrounds = if controls.iter().any(|c| c == "background") {
            let listed = self.settings.setting(ctx, BACKGROUNDS).await?;
            listed
                .as_array()
                .map(|l| {
                    l.iter()
                        .filter_map(|n| n.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let hands = self.hands(ctx, occurrence).await?;
        let rating = self.to_ask(ctx, occurrence, &seat).await?;
        let assistant = seat.granted(&self.settings.setting(ctx, crate::assistant::WAYS).await?);
        Ok(JoinAnswer::Link(JoinLink {
            join_url,
            closes_at: closes,
            screen_share,
            staff_pass,
            controls,
            backgrounds,
            hands,
            rating,
            assistant,
        }))
    }
}

/// Whether a control's setting (a list of the ways a person joins) lists one of `ways`.
fn granted(listed: &serde_json::Value, ways: &[&str]) -> bool {
    listed.as_array().is_some_and(|l| {
        l.iter()
            .any(|r| r.as_str().is_some_and(|r| ways.contains(&r)))
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn a_control_goes_to_the_ways_its_setting_lists() {
        assert!(super::granted(
            &json!(["provider", "guardian"]),
            &["guardian"]
        ));
        assert!(
            !super::granted(&json!(["provider"]), &["beneficiary", "organiser"]),
            "A CONTROL IS GIVEN TO A ROLE ITS SETTING DOES NOT LIST"
        );
        assert!(
            !super::granted(&json!([]), &["provider"]),
            "A CONTROL NOBODY IS GIVEN IS GIVEN"
        );
    }
}
