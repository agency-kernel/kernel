# Findings: kvid/k-call-chat-topic

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Mutations are entries of `tests/mutations.d/kvid.yaml` (`scripts/mutate.sh --only <id>`); each was run on this
branch: its test passed unmutated and failed with the protection removed, with the assertion named in `fails_with`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kch-4 | The call's page learned of the others' chat messages only by reading the chat every 3 s, since the call's tokens cannot send to the room (row k-call-chat-trace, part 2) | A chat message the server keeps is told to that session's room by the server, on the `chat` topic, as the board and the hands are: its id and time only, never its text, so the video provider never carries what was written and a page reads the chat again under the module's rules (a staff read leaves its trace). A refused message tells nothing; a call that does not hear it still has the message | `crates/server/tests/board_relay.rs` `a_board_change_goes_to_its_call_and_a_refused_one_does_not` (its chat part); mutations `kch-topic-call-told`, `kch-topic-chat-topic`, `kch-topic-no-text` | 003 | enforced |
