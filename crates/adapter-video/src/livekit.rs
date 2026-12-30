//! LiveKit rooms behind the `VideoRooms` port (row f-video-livekit): a self-hosted LiveKit server or LiveKit's hosted
//! service, both reached the same way (server URL, API key and secret; nothing else differs).
//!
//! **Rooms.** `open_room` creates the room through the server API (`RoomService/CreateRoom`, a short admin token
//! with only `roomCreate`), named `<tenant>_<occurrence>`: the tenant is part of the name, so `close_room` closes only a
//! room of the caller's tenant and answers `NotFound` for any other, without asking the server. The stored link is
//! `livekit:<room>`, a reference no browser opens: a person gets in only with a token of their own.
//!
//! **Joining.** `participant_token` signs the token one person joins one room with (`roomJoin` on that room only,
//! publish and subscribe), for an opaque identity (the person's id: no name or email goes to the provider), valid
//! from now until the join window closes and never longer than `MAX_TOKEN_TTL`. Who may ask for one is decided before
//! (the join route: a participant, inside the window, the session live); this module only signs.
use std::collections::BTreeMap;
use std::time::Duration;

use base64::Engine as _;
use chrono::{DateTime, Utc};
use jsonwebtoken::{EncodingKey, Header, encode};
use kernel_api::{PortError, PortResult, Reason, RequestCtx, Room, RoomRequest, VideoRooms};
pub mod webhook;

use serde::Serialize;
use serde_json::json;

/// The stored link of a LiveKit room: `livekit:<room name>`.
pub const LINK_PREFIX: &str = "livekit:";
/// A participant token never lives longer than this, whatever the join window.
pub const MAX_TOKEN_TTL: chrono::TimeDelta = chrono::TimeDelta::hours(4);
/// An admin token for one server call.
const ADMIN_TTL_SECS: i64 = 60;
/// How long after its expiry a webhook's token is still taken (seconds): the clocks of two servers differ a little.
const WEBHOOK_LEEWAY_SECS: i64 = 60;
/// How long the server keeps a room no one is in (seconds): a day, so a room opened when a session is planned the day
/// before is still there; a join opens it again in any case ([`LiveKitRooms::reopen`]).
pub const EMPTY_TIMEOUT_SECS: u32 = 86_400;

/// Where the LiveKit server is and the key pair the platform signs with.
#[derive(Clone)]
pub struct LiveKitConfig {
    /// `https://<host>` (or `http://` to a loopback host for a local run); clients connect to the same host over
    /// `wss://` (`ws://` locally).
    pub url: String,
    pub api_key: String,
    pub api_secret: String,
}

impl std::fmt::Debug for LiveKitConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // the secret is never printed
        f.debug_struct("LiveKitConfig")
            .field("url", &self.url)
            .field("api_key", &self.api_key)
            .finish_non_exhaustive()
    }
}

/// What a person joins with: the server to connect to and their own token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinGrant {
    pub url: String,
    pub token: String,
    /// When the token ends: the page asks the join route for a new one before then (row k-call-reconnect).
    pub expires_at: DateTime<Utc>,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
struct VideoGrant<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    room: Option<&'a str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    room_create: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    room_join: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    room_admin: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    can_publish: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    can_subscribe: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    can_publish_data: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    can_publish_sources: Option<&'static [&'static str]>,
    /// Not listed to the others in the room (a watcher an agency does not show: row k-call-guests).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    hidden: bool,
}

/// The attribute a watcher's token carries, and its value (the page says the call is watched when it reads it).
pub const WATCHER_ATTRIBUTE: &str = "role";
pub const WATCHER: &str = "watcher";
/// The same attribute's value on a guest's token (row k-call-guests part 2): the page names them a guest.
pub const GUEST: &str = "guest";

/// What a participant may publish: camera and microphone; a screen only with `screen_share` (LiveKit's source names).
const AV_SOURCES: &[&str] = &["camera", "microphone"];
const AV_AND_SCREEN_SOURCES: &[&str] =
    &["camera", "microphone", "screen_share", "screen_share_audio"];

#[derive(Serialize)]
struct Claims<'a> {
    iss: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    sub: Option<&'a str>,
    nbf: i64,
    exp: i64,
    video: VideoGrant<'a>,
    /// What the others in the room read about this person (a watcher is marked `watcher`).
    #[serde(skip_serializing_if = "Option::is_none")]
    attributes: Option<BTreeMap<&'static str, &'static str>>,
}

pub struct LiveKitRooms {
    cfg: LiveKitConfig,
    http: reqwest::Client,
}

impl LiveKitRooms {
    /// Refuses a URL that is not https (http only to a loopback host), has a user part, a path or a query, and an
    /// empty key or secret.
    pub fn new(cfg: LiveKitConfig) -> Result<Self, String> {
        let u = reqwest::Url::parse(&cfg.url).map_err(|e| format!("video: LiveKit URL: {e}"))?;
        let loopback = matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
        if !(u.scheme() == "https" || (u.scheme() == "http" && loopback)) {
            return Err(
                "video: the LiveKit URL must be https (http only to a loopback host)".into(),
            );
        }
        if !u.username().is_empty()
            || u.password().is_some()
            || u.path() != "/"
            || u.query().is_some()
        {
            return Err("video: the LiveKit URL is a bare origin (no user, path or query)".into());
        }
        if cfg.api_key.trim().is_empty() || cfg.api_secret.trim().is_empty() {
            return Err("video: the LiveKit API key and secret are both required".into());
        }
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| format!("video: HTTP client: {e}"))?;
        let url = u.as_str().trim_end_matches('/').to_string();
        Ok(Self {
            cfg: LiveKitConfig { url, ..cfg },
            http,
        })
    }

    /// The URL a browser connects to: the server's host over `wss` (`ws` for a local http server).
    pub fn client_url(&self) -> String {
        match self.cfg.url.strip_prefix("https://") {
            Some(rest) => format!("wss://{rest}"),
            None => format!("ws://{}", self.cfg.url.trim_start_matches("http://")),
        }
    }

    /// What a page joining a room must be allowed to reach (its `connect-src`): the signalling socket and the
    /// server's own origin (the client asks it over https for the regions of a cloud server).
    pub fn browser_sources(&self) -> [String; 2] {
        [self.client_url(), self.cfg.url.clone()]
    }

    /// The room name of an occurrence: the tenant first, so a room id names its tenant.
    pub fn room_name(ctx: &RequestCtx, request: &RoomRequest) -> String {
        Self::name_of(ctx, request.occurrence)
    }

    fn name_of(ctx: &RequestCtx, occurrence: kernel_api::RecordId) -> String {
        format!("{}_{}", ctx.tenant.0.simple(), occurrence.0.simple())
    }

    /// The stored link of `occurrence`'s room, as [`VideoRooms::open_room`] makes it: for a session planned without
    /// one (a series, a pair's own session), which its first join opens.
    pub fn link_of(ctx: &RequestCtx, occurrence: kernel_api::RecordId) -> String {
        format!("{LINK_PREFIX}{}", Self::name_of(ctx, occurrence))
    }

    /// Opens the room of `link` again, or for the first time (the server answers the same for a room that is open):
    /// called at each join, so a room the server closed while empty is there when someone joins. A link of another
    /// tenant or another provider is `NotFound`, and the server is not asked.
    pub async fn reopen(&self, ctx: &RequestCtx, link: &str) -> PortResult<()> {
        let room = Self::room_of_link(ctx, link).ok_or(PortError::NotFound)?;
        self.call(
            "CreateRoom",
            json!({ "name": room, "empty_timeout": EMPTY_TIMEOUT_SECS }),
        )
        .await
    }

    /// The room a `livekit:` link names, when it is a room of the caller's tenant.
    fn room_of_link<'a>(ctx: &RequestCtx, link: &'a str) -> Option<&'a str> {
        link.strip_prefix(LINK_PREFIX)
            .and_then(|r| Self::own_room(ctx, r))
    }

    fn own_room<'a>(ctx: &RequestCtx, room: &'a str) -> Option<&'a str> {
        let prefix = format!("{}_", ctx.tenant.0.simple());
        room.strip_prefix(&prefix)
            .filter(|rest| !rest.is_empty())
            .map(|_| room)
    }

    fn sign(&self, claims: &Claims<'_>) -> PortResult<String> {
        encode(
            &Header::default(),
            claims,
            &EncodingKey::from_secret(self.cfg.api_secret.as_bytes()),
        )
        .map_err(|e| PortError::Internal(format!("video: token: {e}")))
    }

    fn admin_token(&self, now: DateTime<Utc>) -> PortResult<String> {
        self.sign(&Claims {
            iss: &self.cfg.api_key,
            sub: None,
            nbf: now.timestamp(),
            exp: now.timestamp() + ADMIN_TTL_SECS,
            attributes: None,
            video: VideoGrant {
                room: None,
                room_create: true,
                room_join: false,
                room_admin: false,
                can_publish: None,
                can_subscribe: None,
                can_publish_data: None,
                can_publish_sources: None,
                hidden: false,
            },
        })
    }

    /// The room a person's token joins, from `link` (a `livekit:` link of the caller's tenant), and when the token
    /// ends: `until`, at most `MAX_TOKEN_TTL` from `now`. A link of another tenant or another provider, a window
    /// already closed or an empty identity is `NotFound` (the join route answered after its own check: the two agree).
    fn person_room<'a>(
        ctx: &RequestCtx,
        link: &'a str,
        identity: &str,
        now: DateTime<Utc>,
        until: DateTime<Utc>,
    ) -> PortResult<(&'a str, DateTime<Utc>)> {
        let room = Self::room_of_link(ctx, link).ok_or(PortError::NotFound)?;
        let exp = until.min(now + MAX_TOKEN_TTL);
        if exp <= now || identity.is_empty() {
            return Err(PortError::NotFound);
        }
        Ok((room, exp))
    }

    /// The token `identity` joins the room of `link` (a `livekit:` link of the caller's tenant) with, valid until
    /// `until` and at most `MAX_TOKEN_TTL` from `now`. A link of another tenant or another provider is `NotFound`; a
    /// window already closed is `NotFound` too (the join route answered after its own check: the two agree). It
    /// publishes camera and microphone, and a screen only with `screen_share` (the session's animator).
    pub fn participant_token(
        &self,
        ctx: &RequestCtx,
        link: &str,
        identity: &str,
        screen_share: bool,
        now: DateTime<Utc>,
        until: DateTime<Utc>,
    ) -> PortResult<JoinGrant> {
        let (room, exp) = Self::person_room(ctx, link, identity, now, until)?;
        let token = self.sign(&Claims {
            iss: &self.cfg.api_key,
            sub: Some(identity),
            nbf: now.timestamp(),
            exp: exp.timestamp(),
            attributes: None,
            video: VideoGrant {
                room: Some(room),
                room_create: false,
                room_join: true,
                room_admin: false,
                can_publish: Some(true),
                can_subscribe: Some(true),
                // only the server tells the room anything (row k-call-whiteboard: the board is relayed after its
                // checks, `send_data`): a page cannot send to the others past them
                can_publish_data: Some(false),
                can_publish_sources: Some(if screen_share {
                    AV_AND_SCREEN_SOURCES
                } else {
                    AV_SOURCES
                }),
                hidden: false,
            },
        })?;
        Ok(JoinGrant {
            url: self.client_url(),
            token,
            expires_at: DateTime::from_timestamp(exp.timestamp(), 0).unwrap_or(exp),
        })
    }

    /// The token a watcher (staff in scope watching a session, row k-call-guests) joins the room of `link` with: they
    /// see and hear the call and publish nothing (no camera, microphone, screen or data). The others read the
    /// attribute `role: watcher`, so the page can say the call is watched; `shown` false hides them from the room's
    /// list instead (an agency's choice, `video.watch.shown`). The same checks as [`Self::participant_token`]: a link
    /// of another tenant or provider, an empty identity or a window already closed is `NotFound`.
    pub fn watcher_token(
        &self,
        ctx: &RequestCtx,
        link: &str,
        identity: &str,
        shown: bool,
        now: DateTime<Utc>,
        until: DateTime<Utc>,
    ) -> PortResult<JoinGrant> {
        let (room, exp) = Self::person_room(ctx, link, identity, now, until)?;
        // a watcher sees and hears, and publishes nothing: no track, no data
        let mut video = VideoGrant {
            room: Some(room),
            room_join: true,
            ..Default::default()
        };
        video.can_subscribe = Some(true);
        video.can_publish = Some(false);
        video.can_publish_data = video.can_publish;
        video.can_publish_sources = Some(&[]);
        video.hidden = !shown;
        let token = self.sign(&Claims {
            iss: &self.cfg.api_key,
            sub: Some(identity),
            nbf: now.timestamp(),
            exp: exp.timestamp(),
            attributes: Some(BTreeMap::from([(WATCHER_ATTRIBUTE, WATCHER)])),
            video,
        })?;
        Ok(JoinGrant {
            url: self.client_url(),
            token,
            expires_at: DateTime::from_timestamp(exp.timestamp(), 0).unwrap_or(exp),
        })
    }

    /// The token a guest (someone without an account, with a guest link, row k-call-guests part 2) joins the room of
    /// `link` with: camera and microphone only (no screen, no data), under `identity` (one the edge draws for this
    /// join: a guest is nobody in the tenant). The others read the attribute `role: guest`, so the page names them a
    /// guest. The same checks as [`Self::participant_token`]: a link of another tenant or provider, an empty identity
    /// or a window already closed is `NotFound`.
    pub fn guest_token(
        &self,
        ctx: &RequestCtx,
        link: &str,
        identity: &str,
        now: DateTime<Utc>,
        until: DateTime<Utc>,
    ) -> PortResult<JoinGrant> {
        let (room, exp) = Self::person_room(ctx, link, identity, now, until)?;
        let mut video = VideoGrant {
            room: Some(room),
            room_join: true,
            ..Default::default()
        };
        video.can_subscribe = Some(true);
        video.can_publish = Some(true);
        // only the server tells the room anything, as for everyone in the call
        video.can_publish_data = Some(false);
        video.can_publish_sources = Some(AV_SOURCES);
        let token = self.sign(&Claims {
            iss: &self.cfg.api_key,
            sub: Some(identity),
            nbf: now.timestamp(),
            exp: exp.timestamp(),
            attributes: Some(BTreeMap::from([(WATCHER_ATTRIBUTE, GUEST)])),
            video,
        })?;
        Ok(JoinGrant {
            url: self.client_url(),
            token,
            expires_at: DateTime::from_timestamp(exp.timestamp(), 0).unwrap_or(exp),
        })
    }

    /// Sends `data` to everyone in the room of `link` (a `livekit:` link of the caller's tenant) on `topic`, as one
    /// reliable message (row k-call-whiteboard: a board change, relayed once the module's checks held). The token
    /// administers that one room only, for a minute. A link of another tenant or provider is `NotFound`, refused
    /// before any call.
    pub async fn send_data(
        &self,
        ctx: &RequestCtx,
        link: &str,
        topic: &str,
        data: &[u8],
    ) -> PortResult<()> {
        let room = Self::own_room(ctx, link.strip_prefix(LINK_PREFIX).unwrap_or_default())
            .ok_or(PortError::NotFound)?;
        let now = Utc::now();
        let token = self.sign(&Claims {
            iss: &self.cfg.api_key,
            sub: None,
            nbf: now.timestamp(),
            exp: now.timestamp() + ADMIN_TTL_SECS,
            attributes: None,
            video: VideoGrant {
                room: Some(room),
                room_admin: true,
                ..VideoGrant::default()
            },
        })?;
        let body = json!({
            "room": room,
            "data": base64::engine::general_purpose::STANDARD.encode(data),
            "kind": "RELIABLE",
            "topic": topic,
        });
        self.call_with("SendData", body, token).await
    }

    async fn call(&self, method: &str, body: serde_json::Value) -> PortResult<()> {
        let token = self.admin_token(Utc::now())?;
        self.call_with(method, body, token).await
    }

    async fn call_with(
        &self,
        method: &str,
        body: serde_json::Value,
        token: String,
    ) -> PortResult<()> {
        let res = self
            .http
            .post(format!(
                "{}/twirp/livekit.RoomService/{method}",
                self.cfg.url
            ))
            .bearer_auth(token)
            .header("content-type", "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(|_| PortError::Unavailable(Reason::new("video.provider_unreachable")))?;
        match res.status().as_u16() {
            200..=299 => Ok(()),
            404 => Err(PortError::NotFound),
            _ => Err(PortError::Unavailable(Reason::new(
                "video.provider_refused",
            ))),
        }
    }
}

impl VideoRooms for LiveKitRooms {
    async fn open_room(&self, ctx: &RequestCtx, request: RoomRequest) -> PortResult<Room> {
        if request.ends_at <= request.starts_at {
            return Err(PortError::invalid("video.window"));
        }
        let name = Self::room_name(ctx, &request);
        self.call(
            "CreateRoom",
            json!({ "name": name, "empty_timeout": EMPTY_TIMEOUT_SECS }),
        )
        .await?;
        Ok(Room {
            join_url: format!("{LINK_PREFIX}{name}"),
            room_id: name,
        })
    }

    async fn close_room(&self, ctx: &RequestCtx, room_id: &str) -> PortResult<()> {
        // A room of another tenant is "not found", never closable: refused here, the server is not asked.
        let room = Self::own_room(ctx, room_id).ok_or(PortError::NotFound)?;
        self.call("DeleteRoom", json!({ "room": room })).await
    }
}
