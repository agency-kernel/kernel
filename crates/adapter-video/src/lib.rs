//! Video-room adapters behind the `VideoRooms` capability port (ADR 010).
//!
//! **Stub.** `StubVideoRooms` keeps rooms in memory and returns join links on a reserved domain (`.invalid`), so
//! modules and tests can use the port without a provider account. A real adapter (for example a self-hosted
//! LiveKit or Jitsi) implements the same trait and is chosen per tenant by configuration; nothing paid is called.
use std::collections::BTreeMap;
use std::sync::Mutex;

use kernel_api::{PortError, PortResult, RequestCtx, Room, RoomRequest, VideoRooms};

/// In-memory rooms, keyed by tenant and room id.
#[derive(Default)]
pub struct StubVideoRooms {
    rooms: Mutex<BTreeMap<(String, String), RoomRequest>>,
}

impl StubVideoRooms {
    pub fn new() -> Self {
        Self::default()
    }
    /// Number of open rooms for a tenant (for tests).
    pub fn open_count(&self, ctx: &RequestCtx) -> usize {
        let t = ctx.tenant.to_string();
        self.rooms
            .lock()
            .map(|m| m.keys().filter(|(k, _)| *k == t).count())
            .unwrap_or(0)
    }
}

impl VideoRooms for StubVideoRooms {
    async fn open_room(&self, ctx: &RequestCtx, request: RoomRequest) -> PortResult<Room> {
        if request.ends_at <= request.starts_at {
            return Err(PortError::invalid("video.window"));
        }
        let room_id = format!("room-{}", request.occurrence);
        let mut rooms = self
            .rooms
            .lock()
            .map_err(|_| PortError::Internal("room map poisoned".into()))?;
        rooms.insert((ctx.tenant.to_string(), room_id.clone()), request);
        Ok(Room {
            join_url: format!("https://video.invalid/{}/{room_id}", ctx.tenant),
            room_id,
        })
    }

    async fn close_room(&self, ctx: &RequestCtx, room_id: &str) -> PortResult<()> {
        let mut rooms = self
            .rooms
            .lock()
            .map_err(|_| PortError::Internal("room map poisoned".into()))?;
        // A room of another tenant is "not found", never closable.
        rooms
            .remove(&(ctx.tenant.to_string(), room_id.to_string()))
            .map(|_| ())
            .ok_or(PortError::NotFound)
    }
}

/// Adapter for tenants without video: every call is refused.
pub struct NoVideo;

impl VideoRooms for NoVideo {
    async fn open_room(&self, _: &RequestCtx, _: RoomRequest) -> PortResult<Room> {
        Err(PortError::Unavailable(kernel_api::Reason::new(
            "video.not_enabled",
        )))
    }
    async fn close_room(&self, _: &RequestCtx, _: &str) -> PortResult<()> {
        Err(PortError::Unavailable(kernel_api::Reason::new(
            "video.not_enabled",
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel_api::{ActorId, RecordId, TenantId, TimeDelta, Utc, Uuid};

    fn ctx() -> RequestCtx {
        RequestCtx::user(TenantId(Uuid::new_v4()), ActorId(Uuid::new_v4()))
    }

    #[tokio::test]
    async fn rooms_are_tenant_scoped() {
        let v = StubVideoRooms::new();
        let (a, b) = (ctx(), ctx());
        let now = Utc::now();
        let req = RoomRequest {
            occurrence: RecordId(Uuid::new_v4()),
            starts_at: now,
            ends_at: now + TimeDelta::hours(1),
        };
        let room = v.open_room(&a, req).await.unwrap();
        assert!(room.join_url.starts_with("https://video.invalid/"));
        assert_eq!(v.open_count(&a), 1);
        assert_eq!(
            v.close_room(&b, &room.room_id).await,
            Err(PortError::NotFound)
        );
        assert_eq!(v.close_room(&a, &room.room_id).await, Ok(()));
        assert_eq!(v.open_count(&a), 0);
    }

    #[tokio::test]
    async fn invalid_window_and_no_video() {
        let now = Utc::now();
        let req = RoomRequest {
            occurrence: RecordId(Uuid::new_v4()),
            starts_at: now,
            ends_at: now,
        };
        assert!(matches!(
            StubVideoRooms::new().open_room(&ctx(), req.clone()).await,
            Err(PortError::Invalid(_))
        ));
        assert!(matches!(
            NoVideo.open_room(&ctx(), req).await,
            Err(PortError::Unavailable(_))
        ));
    }
}
