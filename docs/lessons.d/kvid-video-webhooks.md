| Id | Rule | Check | Status |
|---|---|---|---|
| kvw-1 | A provider that signs with the platform's own secret and has one address for every tenant (LiveKit's webhooks) gets its own entry: the token is checked over the exact bytes before anything is read, and the tenant comes from what the platform itself named (the room), never from the path. Presence that can arrive out of order keeps the latest value, not the last delivered. | `video_webhooks.rs`; mutations kvw-body-hash, kvw-leave-kept, kvw-last-leave-stays | new |
