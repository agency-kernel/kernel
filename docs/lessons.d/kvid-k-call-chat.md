# Findings: kvid/k-call-chat

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Mutations are entries of `tests/mutations.d/kvid.yaml` (`scripts/mutate.sh --only <id>`); each was run on this
branch: its test passed unmutated and failed with the protection removed, with the assertion named in `fails_with`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kch-1 | A call's chat carries what adults and minors say to each other (row k-call-chat-files, part 1). A chat that a person outside the call can read, that a watcher can write in, that is open before or after the call, or that is written under the name of the person acted for, breaks the call's own rules | Messages are records of their own that only the flow principal sees (`call_message`, Cedar flow-only, the timer forbidden). The module's chat route decides: the people in the call write and read inside the window, as themselves, on a live session with a call; staff in scope (`video.watch.roles`, the session under their own view) read at any time and never write; anyone else, and everyone with `video.chat.enabled` off, gets the unknown-session answer. Messages are kept in sending order (UUIDv7 id), bounded by `video.chat.max_chars`, and shown for `video.chat.keep_days` | `crates/server/tests/video_chat.rs` (before, in and after the window; another family, a pupil and a coordinator outside the call; staff with and without a watch role; acting for; empty and too-long messages; the keep days to the second; a cancelled session; a session without a call; chat off; no person, timer or webhook reads the table; the same people's next session holds none of the first one's messages; a read shows the newest `video.chat.read_max`); mutations `kch-chat-off`, `kch-only-a-live-session`, `kch-only-inside-the-window`, `kch-only-a-session-with-a-call`, `kch-a-watcher-reads-only`, `kch-only-staff-in-scope-read`, `kch-written-as-themself`, `kch-an-empty-message-refused`, `kch-the-agency-s-limit`, `kch-kept-for-the-agency-s-days`, `kch-in-sending-order`, `kch-timer-reads-no-message`, `kch-no-person-reads-a-message`, `kch-one-session-only`, `kch-the-newest-up-to-the-cap` | 003 | enforced |

Known limit: `video.chat.keep_days` hides a message from every reader once its days are over. The row stays in the
table (readable by the flow principal only) until the platform can delete rows after a period: no module can delete
a record today, and ADR 041 names retention periods as a row of its own (kvid #202).
