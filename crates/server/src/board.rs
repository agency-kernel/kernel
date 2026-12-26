//! The shared whiteboard of an online session (row k-call-whiteboard): the scheduling module's board, at the session's
//! `/board` routes. The module decides who reads, who draws and what fits (`mod_occurrences::board`); this edge only
//! reads the request, answers, and tells the call. Every accepted change goes to the room's people through the video
//! provider's server API (one reliable message on the `board` topic), never from one page to another: the call's
//! tokens cannot send to the room, so nobody draws past the checks. A change the call did not hear (the provider
//! unreachable) is still kept, and a page that misses a change reads the board again (each message carries the
//! board's stroke count).
use axum::{
    Json, Router,
    extract::{Path, State},
    http::HeaderMap,
    routing::{get, post},
};
use kernel_api::{RecordId, RequestCtx, Uuid};
use mod_occurrences::board::{Board, Change, Drawers};
use serde::Deserialize;
use serde_json::{Value as J, json};

use crate::api::{joiner, video};
use crate::{Problem, Shared, ctx};

/// The topic board messages go on in the call (the page listens to it).
pub const TOPIC: &str = "board";
/// The topic raised hands go on (row k-call-controls): `{"t":"hands","hands":[...],"version":n}`, the whole list each
/// time with the board record's version it was written at, so a page drops a list older than one it has shown.
pub const HANDS_TOPIC: &str = "hands";

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/occurrences/{id}/board", get(board))
        .route("/v1/occurrences/{id}/board/strokes", post(stroke))
        .route("/v1/occurrences/{id}/board/clear", post(clear))
        .route("/v1/occurrences/{id}/board/drawer", post(drawer))
        .route("/v1/occurrences/{id}/hand", post(hand))
}

fn occurrence(i: &str) -> Result<RecordId, Problem> {
    Uuid::parse_str(i).map(RecordId).map_err(|_| {
        Problem(kernel_api::PortError::Invalid(
            kernel_api::Reason::new("field.wrong_type").with("field", "id"),
        ))
    })
}

fn shown(b: &Board) -> J {
    json!({
        "strokes": b.strokes,
        "drawer": b.drawer,
        "drawers": match b.drawers {
            Drawers::Animator => "animator",
            Drawers::AnimatorAndOne => "animator_and_one",
            Drawers::Everyone => "everyone",
        },
        "may_draw": b.may_draw,
        "animator": b.animator,
        "after_call": b.closed,
    })
}

/// The board of one session, as the signed-in person sees it: inside the join window for whoever may join; after
/// it, a board kept with the session for whoever sees the session. Anything else answers as an unknown session.
async fn board(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let o = occurrence(&i)?;
    let (no_room, who) = joiner(&s, &c, o).await?;
    let b = s.derivation()?.board(&c, o, no_room, &who).await?;
    Ok(Json(shown(&b)))
}

async fn change(s: &Shared, c: &RequestCtx, o: RecordId, ch: Change) -> Result<Json<J>, Problem> {
    let (no_room, who) = joiner(s, c, o).await?;
    let done = s
        .derivation()?
        .change_board(c, o, no_room, &who, ch.clone())
        .await?;
    let n = done.board.strokes.as_array().map_or(0, Vec::len);
    let told = match &ch {
        Change::Stroke {
            color,
            width,
            points,
        } => json!({
            "t": "stroke", "n": n,
            "stroke": { "by": c.actor.0, "color": color, "width": width, "points": points },
        }),
        Change::Clear => json!({ "t": "clear", "n": n }),
        Change::Allow(p) => json!({ "t": "drawer", "n": n, "drawer": p }),
    };
    // Tell the call. Not heard (no provider, a demo link, the provider unreachable): the change is kept all the same,
    // and the others read the board again when they see a count they did not expect.
    tell(c, &done.room_link, TOPIC, &told).await;
    Ok(Json(shown(&done.board)))
}

/// One message to everyone in the call, through the provider's server API; a call that does not hear it (no
/// provider, a demo link, the provider unreachable) is not an error: the change is kept.
pub(crate) async fn tell(c: &RequestCtx, room_link: &str, topic: &str, message: &J) {
    if room_link.starts_with(adapter_video::livekit::LINK_PREFIX)
        && let video::Video::LiveKit(lk) = video::configured()
    {
        let _ = lk
            .send_data(c, room_link, topic, message.to_string().as_bytes())
            .await;
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandBody {
    up: bool,
    /// Whose hand: the signed-in person's own when absent; the animator lowers another's.
    #[serde(default)]
    party_id: Option<Uuid>,
}

/// A hand raised or lowered in the session's call (row k-call-controls): the person's own, with `raise_hand`; the
/// animator lowers anyone's. Answers the hands raised now; the call hears the same list.
async fn hand(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Json(b): Json<HandBody>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let o = occurrence(&i)?;
    let (no_room, who) = joiner(&s, &c, o).await?;
    let (hands, link) = s
        .derivation()?
        .raise_hand(&c, o, no_room, &who, b.party_id, b.up)
        .await?;
    tell(
        &c,
        &link,
        HANDS_TOPIC,
        &json!({ "t": "hands", "hands": hands.list, "version": hands.version }),
    )
    .await;
    Ok(Json(
        json!({ "hands": hands.list, "version": hands.version }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrokeBody {
    color: i64,
    width: i64,
    points: Vec<i64>,
}

/// One stroke on the board, by someone who may draw now (the animator, or as `video.board.drawers` says).
async fn stroke(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Json(b): Json<StrokeBody>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let ch = Change::Stroke {
        color: b.color,
        width: b.width,
        points: b.points,
    };
    change(&s, &c, occurrence(&i)?, ch).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClearBody {}

/// Every stroke removed: the animator only.
async fn clear(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Json(_): Json<ClearBody>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    change(&s, &c, occurrence(&i)?, Change::Clear).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrawerBody {
    party_id: Option<Uuid>,
}

/// Who draws besides the animator (a participant of the session), or nobody: the animator only, when
/// `video.board.drawers` is `animator_and_one`.
async fn drawer(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Json(b): Json<DrawerBody>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    change(&s, &c, occurrence(&i)?, Change::Allow(b.party_id)).await
}
