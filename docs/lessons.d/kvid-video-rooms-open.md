# Lessons of kvid/video-rooms-open (k-video-rooms-open)

| # | Rule | Check | Status |
|---|---|---|---|
| kvro-1 | A session held by video (`video.room_modes`) has its call: its room is opened when it is planned, a session planned without one (a series, a pair's own session) gets it at its join, and every join opens the room again, since the video server closes a room nobody is in. An on-site session never gets one. Without a video provider a session is planned without its room, never refused. | `crates/server/tests/video_rooms.rs`; mutations kvro-planned-with-its-room, kvro-on-site-has-no-room, kvro-series-room-at-join, kvro-join-reopens | enforced |
