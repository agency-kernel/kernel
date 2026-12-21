# Findings: kvid/f-video-livekit

Same columns as [lessons.md](../lessons.md). LiveKit rooms behind the `VideoRooms` port and the join route's token.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kvl-1 | The platform holds one LiveKit key pair for every tenant: whatever it signs reaches every tenant's rooms | Rooms are named `<tenant>_<occurrence>`; the admin token of a server call grants `roomCreate` only and lives 60 s; `close_room` refuses a room of another tenant (`NotFound`) before the server is asked | `crates/adapter-video/tests/livekit.rs`; mutations `kvl-admin-token-creates-only`, `kvl-close-own-tenant-only` | — | enforced |
| kvl-2 | A stored LiveKit link is not a page: whoever holds a token is in the room, so the token is the door | The join route (participant, inside the window, session live: G11) answers the server and a token of the caller's own (identity = their id, no name or email), `roomJoin` on that room only, until the window closes and at most 4 h, `Cache-Control: no-store`; a link of another tenant or a closed window is `NotFound`; without the adapter a LiveKit link offers no join | `livekit.rs` tests, `crates/server/tests/video_livekit.rs`; mutations `kvl-token-own-tenant-only`, `kvl-token-join-only`, `kvl-token-window-closed`, `kvl-token-max-ttl`, `kvl-join-token-for-the-caller`, `kvl-join-token-no-store` | — | enforced |
| kvl-3 | The API secret signs every token | Read from `AP_LIVEKIT_API_SECRET` (kind secret), never printed (`Debug` hides it), never in a file | `the_config_is_checked_and_the_secret_never_printed`; mutation `kvl-secret-not-printed` | 024 | enforced |
