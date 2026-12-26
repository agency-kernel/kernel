# Findings: kvid/k-call-chat-trace

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Mutations are entries of `tests/mutations.d/kvid.yaml` (`scripts/mutate.sh --only <id>`); each was run on this
branch: its test passed unmutated and failed with the protection removed, with the assertion named in `fails_with`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kch-3 | Staff in scope (a `video.watch.roles` role) read a call's chat at any time, minors' messages included, and nothing recorded it, while a watch leaves a trace (k-call-chat part 1 had left it open; the orchestrator chose to record it, #142) | A staff read from outside the call writes a `call_chat_read` trace (session, reader, hour, first read in it) as the flow principal before the messages are returned; at most one a reader, session and hour (a unique index, a second read in the hour adds none and is not refused); the people in the call reading inside the window leave none. The traces are read by the people who may watch the session, newest hour first, and by nobody else; no person reads the table directly | `crates/server/tests/video_chat.rs` `a_staff_read_of_the_chat_leaves_one_trace_an_hour`; mutations `kch-trace-staff-read-traced`, `kch-trace-not-the-call`, `kch-trace-one-an-hour`, `kch-trace-second-read-kept`, `kch-trace-newest-first`, `kch-trace-read-by-watchers`, `kch-trace-no-read-without-trace`, `kch-trace-as-themself`, `kch-trace-one-session-only`, `kch-trace-timer-reads-none`, `kch-trace-no-person-reads` (the last five from review rev6 #235) | 003 | enforced |

Known limit: as the messages, the traces stay stored until the platform can delete rows after a period (row
k-record-retention).
