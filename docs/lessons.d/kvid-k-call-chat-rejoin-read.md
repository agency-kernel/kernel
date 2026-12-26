# Findings: kvid/k-call-chat-rejoin-read

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Mutations are entries of `tests/mutations.d/ui-video-livekit.yaml` (`scripts/mutate.sh --only <id>`); each was
run on this branch: its test passed unmutated and failed with the protection removed, with the assertion named in
`fails_with`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kch-6 | With the chat read on the server's notice (kch-5), the messages sent while a call's line was lost waited for the 15 s safety read once it was back: their notices never reached it (rev9 #260) | A call back on the line after a loss (reconnecting, then joined) reads its chat at once, as on a notice | `spikes/s4-ui/test/e2e/video-call-chat.spec.ts` "back on the line after a loss"; mutation `kch-rejoin-reads-the-chat` | 003 | enforced |
