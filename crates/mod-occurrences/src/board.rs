//! The shared whiteboard of an online session (row k-call-whiteboard). The board is a record of its own
//! (`occurrence_board`, one per session) that only the flow principal sees, like the room: a person reads and changes
//! it through these calls only, which the edge serves at the session's board route.
//!
//! - **Who reads.** Inside the join window, whoever may join the call ([`Derivation::join_link`]: the same people, the
//!   same answer as an unknown session for anyone else, before the window included). After the window, a board kept
//!   with the session (`video.board.keep`) is read by whoever sees the session under their own view; a board not kept
//!   is emptied at its first read after the window and answers as unknown.
//! - **Who draws.** The animator (a role the blueprint's `video.screen_share` lists) always; besides them, as
//!   `video.board.drawers` says: nobody (`animator`), the one person the animator lets draw (`animator_and_one`), or
//!   everyone who may join (`everyone`). Only the animator clears the board or chooses who draws. Checked here, on the
//!   server: the page only shows it, and the call's tokens cannot send to the room themselves.
//! - **Size.** At most `video.board.max_strokes` strokes on a board and `video.board.max_points` points in a stroke,
//!   both ceilings an agency may only lower; points lie on a 0..=10000 square, colours and widths are indexes into
//!   the page's fixed palette.
use kernel_api::{
    ConfigKey, ListQuery, Op, PortError, PortResult, Reason, Record, RecordId, Records, RequestCtx,
    Settings, Uuid, Value, settings,
};
use serde_json::{Value as J, json};

use crate::derived::{Derivation, RECOMPUTE_ATTEMPTS, instant_at};
use crate::join::{CLOSES_AT, JoinAnswer, Joiner};
use crate::{ENTITY, flow};

/// The table of session boards (the pack's `occurrence_board` blueprint).
pub const BOARDS: &str = "occurrence_boards";
const ENABLED: ConfigKey = ConfigKey("video.board.enabled");
const DRAWERS: ConfigKey = ConfigKey("video.board.drawers");
const KEEP: ConfigKey = ConfigKey("video.board.keep");
const MAX_STROKES: ConfigKey = ConfigKey("video.board.max_strokes");
const MAX_POINTS: ConfigKey = ConfigKey("video.board.max_points");
/// The side of the square a stroke's points lie on (0..=SIDE each way).
pub const SIDE: i64 = 10_000;
/// How many colours and widths the page offers (a stroke names one of each by its index).
pub const COLORS: i64 = 8;
pub const WIDTHS: i64 = 4;

/// Who draws besides the animator (`video.board.drawers`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drawers {
    Animator,
    AnimatorAndOne,
    Everyone,
}

/// A board as one person sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Board {
    /// The strokes in drawing order: `{by, color, width, points}`.
    pub strokes: J,
    /// The person the animator lets draw now (with `animator_and_one`).
    pub drawer: Option<Uuid>,
    pub drawers: Drawers,
    /// Whether this person may draw now, and whether they are the animator (who clears and chooses who draws).
    pub may_draw: bool,
    pub animator: bool,
    /// Read after the call: nothing may change.
    pub closed: bool,
}

/// A change of the board.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// A stroke: colour and width indexes, points as flattened x, y pairs.
    Stroke {
        color: i64,
        width: i64,
        points: Vec<i64>,
    },
    /// Every stroke removed (the animator).
    Clear,
    /// The person who may draw besides the animator, or nobody (the animator, with `animator_and_one`).
    Allow(Option<Uuid>),
}

/// Someone let into the board inside the window: whether they are the animator, and the session's participants.
struct Seat {
    animator: bool,
    participants: Vec<Uuid>,
    link: String,
}

/// A change made: the board as the person now sees it, and the room's link, for the edge to tell the call (internal:
/// never sent to a page).
#[derive(Debug, Clone, PartialEq)]
pub struct Changed {
    pub board: Board,
    pub room_link: String,
}

impl<R: Records, S: Settings> Derivation<R, S> {
    /// Who draws besides the animator; a board switched off (`video.board.enabled`) is unknown to everyone.
    async fn drawers(&self, ctx: &RequestCtx) -> PortResult<Drawers> {
        if self.settings.setting(ctx, ENABLED).await?.as_bool() != Some(true) {
            return Err(PortError::NotFound);
        }
        match settings::text(&self.settings, ctx, DRAWERS).await?.as_str() {
            "animator" => Ok(Drawers::Animator),
            "everyone" => Ok(Drawers::Everyone),
            _ => Ok(Drawers::AnimatorAndOne),
        }
    }

    /// The join rules, inside the window only: before it and for anyone who may not join, `NotFound`.
    async fn seat(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        no_room: Option<String>,
        who: &Joiner,
    ) -> PortResult<Seat> {
        let JoinAnswer::Link(l) = self.join_link(ctx, occurrence, no_room, who).await? else {
            return Err(PortError::NotFound);
        };
        // the session as the flow principal: the caller was let in above, the participants are the call's people
        let o = self.records.get(&flow(ctx), ENTITY, occurrence).await?;
        let participants = self
            .blueprint
            .participants
            .values()
            .flatten()
            .filter_map(|f| match o.get(f) {
                Some(Value::Uuid(p)) => Some(*p),
                _ => None,
            })
            .collect();
        Ok(Seat {
            animator: l.screen_share,
            participants,
            link: l.join_url,
        })
    }

    async fn stored(&self, ctx: &RequestCtx, occurrence: RecordId) -> PortResult<Option<Record>> {
        let q = ListQuery::default()
            .filter("occurrence_id", Op::Eq, Value::Uuid(occurrence.0))
            .limit(1);
        Ok(self
            .records
            .list(&flow(ctx), BOARDS, q)
            .await?
            .into_iter()
            .next())
    }

    fn shown(
        &self,
        r: Option<&Record>,
        drawers: Drawers,
        me: Uuid,
        animator: bool,
        closed: bool,
    ) -> Board {
        let strokes = match r.and_then(|r| r.get("strokes")) {
            Some(Value::Json(j)) => j.clone(),
            _ => json!([]),
        };
        let drawer = match r.and_then(|r| r.get("drawer_id")) {
            Some(Value::Uuid(d)) => Some(*d),
            _ => None,
        };
        let may_draw = !closed
            && (animator
                || match drawers {
                    Drawers::Animator => false,
                    Drawers::AnimatorAndOne => drawer == Some(me),
                    Drawers::Everyone => true,
                });
        Board {
            strokes,
            drawer: if drawers == Drawers::AnimatorAndOne {
                drawer
            } else {
                None
            },
            drawers,
            may_draw,
            animator: animator && !closed,
            closed,
        }
    }

    /// The board of `occurrence` for the signed-in person (`ctx.actor`).
    pub async fn board(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        no_room: Option<String>,
        who: &Joiner,
    ) -> PortResult<Board> {
        let drawers = self.drawers(ctx).await?;
        match self.seat(ctx, occurrence, no_room, who).await {
            Ok(seat) => {
                let r = self.stored(ctx, occurrence).await?;
                Ok(self.shown(r.as_ref(), drawers, ctx.actor.0, seat.animator, false))
            }
            Err(PortError::NotFound) => self.after_call(ctx, occurrence, drawers).await,
            Err(e) => Err(e),
        }
    }

    /// A board read after its window: kept, for whoever sees the session; not kept, emptied and unknown.
    async fn after_call(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        drawers: Drawers,
    ) -> PortResult<Board> {
        let own = RequestCtx::user(ctx.tenant, ctx.actor);
        let o = self.records.get(&own, ENTITY, occurrence).await?;
        let closes = instant_at(
            self.manifest,
            &self.settings,
            ctx,
            &self.blueprint,
            CLOSES_AT,
            &o,
        )
        .await?;
        if self.clock.now(ctx.tenant) <= closes {
            return Err(PortError::NotFound);
        }
        let r = self.stored(ctx, occurrence).await?;
        if self.settings.setting(ctx, KEEP).await?.as_bool() != Some(true) {
            if let Some(r) = r.filter(
                |r| !matches!(r.get("strokes"), Some(Value::Json(J::Array(a))) if a.is_empty()),
            ) {
                self.write(ctx, &r, |f| {
                    f.insert("strokes".into(), Value::Json(json!([])));
                    f.insert("drawer_id".into(), Value::Null);
                    Ok(())
                })
                .await?;
            }
            return Err(PortError::NotFound);
        }
        let Some(r) = r else {
            return Err(PortError::NotFound);
        };
        Ok(self.shown(Some(&r), drawers, ctx.actor.0, false, true))
    }

    async fn write(
        &self,
        ctx: &RequestCtx,
        r: &Record,
        change: impl Fn(&mut Record) -> PortResult<()>,
    ) -> PortResult<Record> {
        let id = match r.get("id") {
            Some(Value::Uuid(i)) => RecordId(*i),
            _ => return Err(PortError::Internal("board without id".into())),
        };
        let mut f = Record::new();
        f.insert(
            "version".into(),
            r.get("version").cloned().unwrap_or(Value::Null),
        );
        change(&mut f)?;
        self.records.update(&flow(ctx), BOARDS, id, f).await
    }

    /// Changes the board of `occurrence` for the signed-in person and returns it as they now see it. Anyone who may
    /// not read it gets `NotFound`; a change they may not make is `board.not_allowed`.
    pub async fn change_board(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        no_room: Option<String>,
        who: &Joiner,
        change: Change,
    ) -> PortResult<Changed> {
        let drawers = self.drawers(ctx).await?;
        let seat = self.seat(ctx, occurrence, no_room, who).await?;
        let me = ctx.actor.0;
        if let Change::Stroke {
            color,
            width,
            points,
        } = &change
        {
            let max = settings::int(&self.settings, ctx, MAX_POINTS).await?;
            let fits = points.len() >= 2
                && points.len() % 2 == 0
                && points.len() as i64 / 2 <= max
                && points.iter().all(|p| (0..=SIDE).contains(p))
                && (0..COLORS).contains(color)
                && (0..WIDTHS).contains(width);
            if !fits {
                return Err(PortError::Invalid(
                    Reason::new("board.stroke_invalid").with("max_points", max),
                ));
            }
        }
        match &change {
            Change::Clear | Change::Allow(_) if !seat.animator => {
                return Err(PortError::refused("board.not_allowed"));
            }
            Change::Allow(_) if drawers != Drawers::AnimatorAndOne => {
                return Err(PortError::refused("board.not_allowed"));
            }
            Change::Allow(Some(p)) if !seat.participants.contains(p) => {
                return Err(PortError::refused("presence.not_a_participant"));
            }
            _ => {}
        }
        let max_strokes = settings::int(&self.settings, ctx, MAX_STROKES).await?;
        // another stroke landed first (`record.stale`): read the board again, as the derivation does
        for _ in 0..=RECOMPUTE_ATTEMPTS {
            let stored = match self.stored(ctx, occurrence).await? {
                Some(r) => r,
                None => {
                    let mut f = Record::new();
                    f.insert("id".into(), Value::Uuid(Uuid::now_v7()));
                    f.insert("occurrence_id".into(), Value::Uuid(occurrence.0));
                    f.insert("strokes".into(), Value::Json(json!([])));
                    match self.records.create(&flow(ctx), BOARDS, f).await {
                        Ok(r) => r,
                        // another first stroke created it: read it again
                        Err(PortError::Refused(r)) if r.code == "record.duplicate" => continue,
                        Err(e) => return Err(e),
                    }
                }
            };
            let now = self.shown(Some(&stored), drawers, me, seat.animator, false);
            if let Change::Stroke { .. } = change
                && !now.may_draw
            {
                return Err(PortError::refused("board.not_allowed"));
            }
            let res = self
                .write(ctx, &stored, |f| {
                    match &change {
                        Change::Stroke {
                            color,
                            width,
                            points,
                        } => {
                            let mut all = now.strokes.as_array().cloned().unwrap_or_default();
                            if all.len() as i64 >= max_strokes {
                                return Err(PortError::Refused(
                                    Reason::new("board.full").with("max", max_strokes),
                                ));
                            }
                            all.push(
                                json!({"by": me, "color": color, "width": width, "points": points}),
                            );
                            f.insert("strokes".into(), Value::Json(J::Array(all)));
                        }
                        Change::Clear => {
                            f.insert("strokes".into(), Value::Json(json!([])));
                        }
                        Change::Allow(p) => {
                            f.insert("drawer_id".into(), p.map_or(Value::Null, Value::Uuid));
                        }
                    }
                    Ok(())
                })
                .await;
            match res {
                Ok(r) => {
                    return Ok(Changed {
                        board: self.shown(Some(&r), drawers, me, seat.animator, false),
                        room_link: seat.link,
                    });
                }
                Err(e) if e.is_recomputable() => continue,
                Err(e) => return Err(e),
            }
        }
        Err(PortError::refused(kernel_api::CONTENDED))
    }
}
