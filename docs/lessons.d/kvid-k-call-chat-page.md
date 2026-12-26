# Findings: kvid/k-call-chat-page

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Mutations are entries of `tests/mutations.d/ui-video-livekit.yaml` (`scripts/mutate.sh --only <id>`); each was
run on this branch: its test passed unmutated and failed with the protection removed, with the assertion named in
`fails_with`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kch-2 | The call page shows the call's chat (row k-call-chat-files, part 1; the server is kch-1). A page that shows a chat the server did not give, that offers a watcher a box to write in, that names a person the call itself does not name, or that loses a refused message, would undo on screen what the server decides | The page shows only the server's answer: a read when the call is joined, again every few seconds (the call's tokens cannot message each other and the server does not tell the call of a new message) and after each send; a "not found" shows no chat, and takes away one that was shown. The box to write in is there only when the answer says `may_write` (staff who watch read only), limited to the answer's `max_chars`. An author is "You", the call's own label ("Person N"), or someone no longer in the call, never a name. A refused message says why (empty, too long with the limit, not sent) and stays in the box. What is typed while a message is on its way stays in the box. An answer is dropped only when older than the one shown, so a late read never takes back a message just sent, and reads slower than the time between two still show (review rev7 #212) | `spikes/s4-ui/test/e2e/video-call-chat.spec.ts` (read, send, others' messages with the next read, shown once; refusals; not found before and while open; a watcher reads, no box; words typed during a send kept; reads slower than 3 s shown; a late read after a send), `test/unit/video-call-chat.test.ts`; mutations `kch-page-in-the-call`, `kch-page-watcher-reads`, `kch-page-watcher-no-box`, `kch-page-not-found-shows-nothing`, `kch-page-read-again`, `kch-page-mine-as-you`, `kch-page-never-named`, `kch-page-sent-once`, `kch-page-limit-said`, `kch-page-empty-said`, `kch-page-box-limit`, `kch-page-refused-kept`, `kch-page-typed-kept`, `kch-page-slow-line-shown`, `kch-page-late-read-dropped` | 003 | enforced |

Known limit: the others' messages come with the next read, up to `CHAT_POLL_MS` (3 s) later. A message from the
server on the call's `chat` topic when one is sent (as the board's) would show them at once: a server change of its own.
