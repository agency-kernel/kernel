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
//! - whoever has a place on a record `video.seats` selects: an active participation of theirs, or of someone they have
//!   legal authority for (k-collective-join); nobody else its slot is offered to;
//! - staff on a record `video.staff` selects: a holder of one of its roles who sees the session under their own view
//!   (their scope; a session the agency's list lets their role read beyond it, `people.read_scopes`, is a record to
//!   read, not a call to join). Their pass is short (the edge's `video.staff_pass_minutes`).
//!
//! The link is the one the video adapter gave when the room was opened, kept in a record of its own
//! (`occurrence_room`) that only the flow principal may see, so no read of the occurrence (one, list, export, search,
//! history) carries it: this route is the only door. Without a room, the edge may pass a link of its own (the demo machine's fake join
//! page, for a test tenant only). The link is read as the flow principal only once every check held.
use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use kernel_api::{
    Cause, ConfigKey, ListQuery, Op, PortError, PortResult, Record, RecordId, Records, RequestCtx,
    Settings, Uuid, Value, read,
};

use crate::derived::{Derivation, PARTICIPATIONS, instant_at};
use crate::participants::ACTIVE;
use crate::{ENTITY, ORGANISER, flow};

/// The opening and closing instants of the join window (the blueprint's declared instants).
pub const OPENS_AT: &str = "opens_at";
pub const CLOSES_AT: &str = "closes_at";
/// When it opens for the organisers of a record `video.seats` selects, where the blueprint declares it and it is earlier.
pub const ORGANISER_OPENS_AT: &str = "organiser_opens_at";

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
/// their participation roles in it, the role of the place they or someone they have legal authority for hold on it,
/// and whether they are one of its organisers, a guardian of its pupil, or staff on it. Someone who is none of these gets `NotFound` from [`Derivation::seated`].
pub(crate) struct Seated {
    pub o: kernel_api::Record,
    pub roles: Vec<String>,
    pub organiser: bool,
    pub guardian: bool,
    pub place: Option<String>,
    /// The record is one `video.seats` selects.
    pub by_place: bool,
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
        if let Some(role) = self.place.as_deref().filter(|r| !ways.contains(r)) {
            ways.push(role);
        }
        if self.staff {
            ways.push(AS_STAFF);
        }
        ways
    }

    /// Whether they are in it as staff only: a short pass.
    pub fn staff_only(&self) -> bool {
        self.roles.is_empty() && !self.organiser && !self.guardian && self.place.is_none()
    }

    /// Whether `listed` (a list of ways) names one of this person's.
    pub fn granted(&self, listed: &serde_json::Value) -> bool {
        granted(listed, &self.ways())
    }
}

impl<R: Records, S: Settings> Derivation<R, S> {
    /// The link of `occurrence`'s call: its stored room, else, for a session held by video (`video.room_modes`) that
    /// was planned without one (a series, a pair's own session), the room its join opens (k-video-rooms-open).
    /// `None` for a session that has no call. The one place a session's link is read: the join, the chat, a watch, a
    /// guest's join and the rating all ask here, so a session that has a call has all of it. Read as the flow
    /// principal: every caller checked who asks before.
    pub(crate) async fn call_link(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
    ) -> PortResult<Option<String>> {
        let stored = self.stored_room(ctx, occurrence).await?;
        let Some(room_of) = self.room_of.filter(|_| stored.is_none()) else {
            return Ok(stored);
        };
        let o = self.records.get(&flow(ctx), ENTITY, occurrence).await?;
        let mode = read::opt_text(&o, "delivery_mode")?;
        let held_by_video = crate::by_video(&self.settings, ctx, mode.as_deref()).await?;
        Ok(held_by_video.then(|| room_of(ctx, occurrence)))
    }

    /// The link of the room stored for `occurrence` when it was planned, read as the flow principal (`None` without
    /// one). Only [`Self::call_link`] reads it (`only_call_link_reads_the_stored_room`): a session planned without a
    /// room has its call all the same.
    pub(crate) async fn stored_room(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
    ) -> PortResult<Option<String>> {
        let q = ListQuery::default()
            .filter("occurrence_id", Op::Eq, Value::Uuid(occurrence.0))
            .limit(1);
        Ok(self
            .records
            .list(&flow(ctx), crate::ROOMS, q)
            .await?
            .first()
            .and_then(|r| read::text(r, "join_url").ok())
            .filter(|u| !u.is_empty()))
    }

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
        let people = std::iter::once(&ctx.actor.0).chain(&who.children);
        let people: Vec<Uuid> = people.copied().collect();
        let place = match self.place(&flow(ctx), occurrence, &people).await? {
            Some(p) => Some(read::text(&p, "role")?),
            None => None,
        };
        let (o, seen) = match self.records.get(&own, ENTITY, occurrence).await {
            Ok(o) => (o, true),
            Err(PortError::NotFound) if organiser || place.is_some() => (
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
        let by_place = self.by_place(&o);
        let place = place.filter(|_| by_place);
        let staff = seen
            && who.in_scope
            && video.and_then(|v| v.staff.as_ref()).is_some_and(|st| {
                matches!(o.get(&st.field), Some(Value::Text(x)) if st.values.contains(x))
                    && st.roles.iter().any(|r| who.roles.contains(r))
            });
        if roles.is_empty() && !organiser && !guardian && place.is_none() && !staff {
            return Err(PortError::NotFound);
        }
        Ok(Seated {
            o,
            roles,
            organiser,
            guardian,
            place,
            by_place,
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
        let (o, roles) = (&seat.o, &seat.roles);
        let video = self.blueprint.video.as_ref();
        let screen_share = video.is_some_and(|v| roles.iter().any(|r| v.screen_share.contains(r)));
        let staff_pass = seat.staff_only();
        // a session that is not live (cancelled, archived) has no room
        if !self.live(o)? {
            return Err(PortError::NotFound);
        }
        let now = self.clock.now(ctx.tenant);
        let opens = self.opens_for(ctx, &seat).await?;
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
        // A session held by video has its room even when it was planned without one (a series, a pair's own
        // session): its join opens it (k-video-rooms-open).
        let join_url = self
            .call_link(ctx, occurrence)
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

    /// Whether whoever has a place on `o` is in its call (`video.seats`).
    pub(crate) fn by_place(&self, o: &Record) -> bool {
        self.blueprint
            .video
            .as_ref()
            .and_then(|v| v.seats.as_ref())
            .is_some_and(
                |on| matches!(o.get(&on.field), Some(Value::Text(x)) if on.values.contains(x)),
            )
    }

    /// The place one of `people` has on `occurrence`, the first of them who has one: the one rule of who a place lets
    /// into the call and whose presence is kept. Read as `ctx`: the flow principal's for a person (a guardian does not
    /// read the participations of a meeting), the webhook's own inside its message, whose unit serves nobody else.
    pub(crate) async fn place(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        people: &[Uuid],
    ) -> PortResult<Option<Record>> {
        let roles = crate::seats::seated_roles(&self.blueprint);
        for party in people {
            let q = ListQuery::default()
                .filter("occurrence_id", Op::Eq, Value::Uuid(occurrence.0))
                .filter("party_id", Op::Eq, Value::Uuid(*party))
                .filter("status", Op::Eq, Value::Text(ACTIVE.into()));
            for p in self.records.list(ctx, PARTICIPATIONS, q).await? {
                if roles.contains(&read::text(&p, "role")?) {
                    return Ok(Some(p));
                }
            }
        }
        Ok(None)
    }

    /// When the call of `seat`'s session opens for them: its organisers go in before the others where the blueprint
    /// says so, never after.
    pub(crate) async fn opens_for(
        &self,
        ctx: &RequestCtx,
        seat: &Seated,
    ) -> PortResult<DateTime<Utc>> {
        let (m, s, bp) = (self.manifest, &self.settings, &self.blueprint);
        let opens = instant_at(m, s, ctx, bp, OPENS_AT, &seat.o).await?;
        let early = bp.instants.iter().any(|i| i.name == ORGANISER_OPENS_AT);
        if seat.organiser && seat.by_place && early {
            return Ok(opens.min(instant_at(m, s, ctx, bp, ORGANISER_OPENS_AT, &seat.o).await?));
        }
        Ok(opens)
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
    /// The controls and the rating go by the ways a person is in the call: whoever has a place is in it as its role
    /// says, named once where they hold the role already.
    #[test]
    fn a_place_is_a_way_into_the_call() {
        let seat = |roles: &[&str], place: Option<&str>| super::Seated {
            o: kernel_api::Record::new(),
            roles: roles.iter().map(|r| r.to_string()).collect(),
            organiser: false,
            guardian: false,
            place: place.map(str::to_string),
            by_place: true,
            staff: false,
        };
        let listed = json!(["beneficiary"]);
        assert!(
            seat(&[], Some("beneficiary")).granted(&listed),
            "a place gives no call control"
        );
        assert!(!seat(&[], None).granted(&listed), "nobody is let in");
        assert_eq!(
            seat(&["beneficiary"], Some("beneficiary")).ways(),
            ["beneficiary"]
        );
        // Staff who have one are in the call as anybody else, for as long.
        let staff = |place| super::Seated {
            staff: true,
            ..seat(&[], place)
        };
        assert!(staff(None).staff_only());
        assert!(
            !staff(Some("beneficiary")).staff_only(),
            "staff with a place get a short pass"
        );
    }
}

#[cfg(test)]
mod one_read_of_the_link {
    /// Every source file of the crate, by its path under `src`.
    fn sources() -> Vec<(String, String)> {
        let mut todo = vec![std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src"
        ))];
        let mut all = vec![];
        while let Some(dir) = todo.pop() {
            for e in std::fs::read_dir(&dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    todo.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    let name = p.file_name().unwrap().to_string_lossy().into_owned();
                    all.push((name, std::fs::read_to_string(&p).unwrap()));
                }
            }
        }
        all
    }

    /// (The needles are cut in two so that this test does not find itself.)
    /// A read of a session's call link anywhere but [`super::Derivation::call_link`] would miss the room of a session
    /// planned without one (review rev6 #486): the stored room is read in one place, and only that place asks for it.
    #[test]
    fn only_call_link_reads_the_stored_room() {
        let all = sources();
        let calls: Vec<&str> = all
            .iter()
            .flat_map(|(f, s)| {
                s.matches(concat!(".stored_", "room(ctx"))
                    .map(move |_| f.as_str())
            })
            .collect();
        assert_eq!(
            calls,
            ["join.rs"],
            "THE STORED ROOM IS READ OUTSIDE call_link"
        );
        let reads: Vec<&str> = all
            .iter()
            .flat_map(|(f, s)| {
                s.matches(concat!(", crate::", "ROOMS, q)"))
                    .map(move |_| f.as_str())
            })
            .collect();
        assert_eq!(reads, ["join.rs"], "ROOMS ARE READ OUTSIDE stored_room");
    }
}
