# Contract vnext

Frozen by the merge queue from v204 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Added only. Two routes, `GET` and `POST /v1/occurrences/{id}/chat` (the chat of a session's call: the messages,
`may_write`, `max_chars`; a new message, `body` text), and two reasons, `call.chat_empty` (422) and
`call.chat_too_long` (422, param `max`). Nothing removed or changed.

## Who must follow

Nobody: an added route and added reasons. A client that shows the chat calls the new routes; an unknown session,
a person outside the call and a chat turned off all answer 404.
