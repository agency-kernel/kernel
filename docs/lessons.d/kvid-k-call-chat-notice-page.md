# Findings: kvid/k-call-chat-notice-page

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Mutations are entries of `tests/mutations.d/ui-video-livekit.yaml` (`scripts/mutate.sh --only <id>`); each was
run on this branch: its test passed unmutated and failed with the protection removed, with the assertion named in
`fails_with`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kch-5 | The call's page read the chat every 3 s to see the others' messages, though the server now tells the call of each one (kch-4) | The page reads the chat again on the server's notice on the `chat` topic (`{"t":"message","id"}`), at once, and on nothing else: not a person's message (the call's tokens cannot send, and a page drops what a person sent), not another kind on the topic, not another topic. A slower safety read (`CHAT_SAFETY_READ_MS`, 15 s) only catches a notice the call missed and a chat turned on or off. The notice carries no text: what is shown is always the chat read's answer | `spikes/s4-ui/test/e2e/video-call-chat.spec.ts` (a message shown on its notice; only the server's notice reads the chat again); `test/unit/video-call-chat.test.ts` (`noticeOf`); mutations `kch-notice-reads-the-chat`, `kch-notice-only-a-notice` | 003 | enforced |
