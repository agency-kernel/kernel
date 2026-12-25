//! Rating a session's call (row k-call-rating): after hanging up, the page asks the people `video.rating.ways` names
//! (by the way they are in the call, as for the controls) how the call went, once per session.
//!
//! - **Who is asked.** A person in the call under the join rules (crate::join), always as themself, holding a way the
//!   setting lists, while the session is live and has a call (a room), from the window's opening until
//!   `video.rating.hours` after it closes.
//!   Anyone else, or at any other time: the answer an unknown session gets (`NotFound`).
//! - **The answer.** 1 to 5 (the blueprint's rules), or none for "not now": either way they were asked, and are not
//!   asked again. One `call_rating` record per person per session, written by the flow principal; a second answer is
//!   refused (`call.already_rated`).
//! - **Who reads them.** Nobody but the flow principal in this row: a list for staff is a later row.
use chrono::TimeDelta;
use kernel_api::{
    ConfigKey, ListQuery, Op, PortError, PortResult, Record, RecordId, Records, RequestCtx,
    Settings, Uuid, Value,
};

use crate::derived::{Derivation, instant_at};
use crate::flow;
use crate::join::{CLOSES_AT, Joiner, OPENS_AT, Seated};

/// The call ratings (blueprint `call_rating`).
pub const RATINGS: &str = "call_ratings";
const WAYS: ConfigKey = ConfigKey("video.rating.ways");
const HOURS: ConfigKey = ConfigKey("video.rating.hours");

impl<R: Records, S: Settings> Derivation<R, S> {
    /// Whether this person, in the call as `seat` says, is to be asked about the call of `occurrence`: a way of theirs
    /// is listed, and they have not answered yet.
    pub(crate) async fn to_ask(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        seat: &Seated,
    ) -> PortResult<bool> {
        if !seat.granted(&self.settings.setting(ctx, WAYS).await?) {
            return Ok(false);
        }
        Ok(!self.answered(ctx, occurrence).await?)
    }

    /// Whether the person signed in behind `ctx` has answered for `occurrence` (read as the flow principal).
    async fn answered(&self, ctx: &RequestCtx, occurrence: RecordId) -> PortResult<bool> {
        let q = ListQuery::default()
            .filter("occurrence_id", Op::Eq, Value::Uuid(occurrence.0))
            .filter("rater_id", Op::Eq, Value::Uuid(ctx.actor.0))
            .limit(1);
        Ok(!self.records.list(&flow(ctx), RATINGS, q).await?.is_empty())
    }

    /// The answer of the person signed in behind `ctx` about the call of `occurrence`: `stars` 1 to 5, or none for
    /// "not now". See the module doc.
    pub async fn rate(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        who: &Joiner,
        stars: Option<i64>,
    ) -> PortResult<Record> {
        let seat = self.seated(ctx, occurrence, who).await?;
        if !seat.granted(&self.settings.setting(ctx, WAYS).await?) || !self.live(&seat.o)? {
            return Err(PortError::NotFound);
        }
        // only a session that has a call: one in person, or online without a room, has none to rate
        if crate::room_link(&self.records, ctx, occurrence)
            .await?
            .is_none()
        {
            return Err(PortError::NotFound);
        }
        let now = self.clock.now(ctx.tenant);
        let opens = instant_at(
            self.manifest,
            &self.settings,
            ctx,
            &self.blueprint,
            OPENS_AT,
            &seat.o,
        )
        .await?;
        let closes = instant_at(
            self.manifest,
            &self.settings,
            ctx,
            &self.blueprint,
            CLOSES_AT,
            &seat.o,
        )
        .await?;
        let hours = self
            .settings
            .setting(ctx, HOURS)
            .await?
            .as_i64()
            .unwrap_or(0);
        if now < opens || now > closes + TimeDelta::hours(hours) {
            return Err(PortError::NotFound);
        }
        let mut f = Record::new();
        f.insert("id".into(), Value::Uuid(Uuid::now_v7()));
        f.insert("occurrence_id".into(), Value::Uuid(occurrence.0));
        // always the signed-in person, never someone they act for
        f.insert("rater_id".into(), Value::Uuid(ctx.actor.0));
        f.insert("stars".into(), stars.map_or(Value::Null, Value::Int));
        f.insert("rated_at".into(), Value::Time(now));
        match self.records.create(&flow(ctx), RATINGS, f).await {
            Err(PortError::Refused(r)) if r.code == "record.duplicate" => {
                Err(PortError::refused("call.already_rated"))
            }
            other => other,
        }
    }
}
