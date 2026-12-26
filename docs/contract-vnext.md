# Contract vnext

Frozen by the merge queue from v237 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Added only: `GET /v1/occurrences/{id}/chat/reads` (row k-call-chat-trace), the traces of staff reading a session's
call chat, one a reader and hour, newest first: `{ items: [{ reader_id, hour, read_at }] }`. For the people who may watch
the session (a `video.watch.roles` role, the session in their scope), at any time; anyone else gets not found. A read of
`GET /v1/occurrences/{id}/chat` by such staff from outside the call now writes that trace before answering; the
answer itself is unchanged.

## Who must follow

Nobody: a new route, and no change to an existing answer. A screen that shows staff who read a chat may use it.
