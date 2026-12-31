//! LiveKit's webhooks (k-video-webhooks): the server posts each room and participant event, with an `Authorization`
//! header that is a token signed with the platform's API secret, whose `sha256` claim is the SHA-256 (base64) of the
//! exact body. One address for every tenant: the room's name says whose session it is ([`LiveKitRooms::room_name`]).
//! Nothing in the body is read before the token holds for these bytes.
use base64::Engine as _;
use chrono::{DateTime, Utc};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode};
use kernel_api::{TenantId, Uuid};
use serde::Deserialize;

use super::LiveKitRooms;

/// Why a request is not a genuine webhook of this deployment's LiveKit server. For the log only: the caller is told the
/// same for each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotGenuine {
    /// No token, or one that is not signed with this deployment's secret by its key, or out of date.
    Unsigned,
    /// A genuine token for other bytes.
    OtherBody,
    /// Genuine, but not an event this adapter can read.
    Malformed,
}

/// One event, as the platform takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// LiveKit's id of the event: a repeat has the same.
    pub id: String,
    /// `participant_joined`, `participant_left`, `room_started`, `room_finished`, ...
    pub kind: String,
    /// The tenant and the session the room is of; `None` for a room the platform did not name.
    pub session: Option<(TenantId, Uuid)>,
    /// Who: the identity their token named (the signed-in person's id), for a participant's event.
    pub identity: Option<String>,
    pub at: DateTime<Utc>,
}

/// LiveKit's names of the events the platform keeps.
const PARTICIPANT_JOINED: &str = "participant_joined";
const PARTICIPANT_LEFT: &str = "participant_left";
const ROOM_STARTED: &str = "room_started";
const ROOM_FINISHED: &str = "room_finished";

/// What a participant's event says about who is in the call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Joined,
    Left,
}

/// What a room's event says about the call itself: it started, or the video server closed it (the last one left
/// and its empty timeout passed, or it was closed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Call {
    Started,
    Finished,
}

impl Event {
    /// Whether the call started or was closed; `None` for every other event.
    pub fn call(&self) -> Option<Call> {
        if self.kind == ROOM_STARTED {
            Some(Call::Started)
        } else if self.kind == ROOM_FINISHED {
            Some(Call::Finished)
        } else {
            None
        }
    }

    /// Whether someone joined or left; `None` for every other event.
    pub fn presence(&self) -> Option<Presence> {
        if self.kind == PARTICIPANT_JOINED {
            Some(Presence::Joined)
        } else if self.kind == PARTICIPANT_LEFT {
            Some(Presence::Left)
        } else {
            None
        }
    }
}

#[derive(Deserialize)]
struct Claims {
    sha256: String,
}

#[derive(Deserialize)]
struct Body {
    id: String,
    event: String,
    #[serde(rename = "createdAt")]
    created_at: Option<Seconds>,
    room: Option<Named>,
    participant: Option<Person>,
}

/// Unix seconds: LiveKit's JSON writes a 64-bit number as text, a hand-made event may write it as a number.
#[derive(Deserialize)]
#[serde(untagged)]
enum Seconds {
    Number(i64),
    Text(String),
}

impl Seconds {
    fn value(&self) -> Option<i64> {
        match self {
            Self::Number(n) => Some(*n),
            Self::Text(t) => t.parse().ok(),
        }
    }
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct Person {
    identity: String,
}

/// The tenant and session of a room the platform named: `<tenant>_<session>`, both in simple form.
pub fn session_of(room: &str) -> Option<(TenantId, Uuid)> {
    let (t, o) = room.split_once('_')?;
    let simple = |s: &str| {
        (s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| Uuid::parse_str(s).ok())
            .flatten()
    };
    Some((TenantId(simple(t)?), simple(o)?))
}

impl LiveKitRooms {
    /// The event in `body`, when `authorization` is a token this deployment's LiveKit server signed for these exact
    /// bytes. `now` is the real time (not a tenant's clock, which tests may move): the token's expiry is checked against it.
    pub fn webhook(
        &self,
        authorization: Option<&str>,
        body: &[u8],
        now: DateTime<Utc>,
    ) -> Result<Event, NotGenuine> {
        let token = authorization
            .map(|a| a.strip_prefix("Bearer ").unwrap_or(a).trim())
            .filter(|t| !t.is_empty())
            .ok_or(NotGenuine::Unsigned)?;
        let mut v = Validation::new(Algorithm::HS256);
        v.set_issuer(&[self.cfg.api_key.as_str()]);
        v.set_required_spec_claims(&["iss", "exp"]);
        // checked below against the platform's clock, not the system's
        v.validate_exp = false;
        let key = DecodingKey::from_secret(self.cfg.api_secret.as_bytes());
        let data =
            decode::<serde_json::Value>(token, &key, &v).map_err(|_| NotGenuine::Unsigned)?;
        let exp = data
            .claims
            .get("exp")
            .and_then(serde_json::Value::as_i64)
            .ok_or(NotGenuine::Unsigned)?;
        if exp + super::WEBHOOK_LEEWAY_SECS < now.timestamp() {
            return Err(NotGenuine::Unsigned);
        }
        let claims: Claims =
            serde_json::from_value(data.claims).map_err(|_| NotGenuine::Unsigned)?;
        let digest = ring::digest::digest(&ring::digest::SHA256, body);
        let ours = base64::engine::general_purpose::STANDARD.encode(digest.as_ref());
        if claims.sha256 != ours {
            return Err(NotGenuine::OtherBody);
        }
        let b: Body = serde_json::from_slice(body).map_err(|_| NotGenuine::Malformed)?;
        let at = b
            .created_at
            .and_then(|c| c.value())
            .and_then(|t| DateTime::from_timestamp(t, 0))
            .unwrap_or(now);
        Ok(Event {
            id: b.id,
            kind: b.event,
            session: b.room.and_then(|r| session_of(&r.name)),
            identity: b.participant.map(|p| p.identity),
            at,
        })
    }
}
