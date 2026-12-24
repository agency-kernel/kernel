# Contract vnext

Frozen by the merge queue from v135 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Row k-call-whiteboard: a session's shared whiteboard. New routes `GET /v1/occurrences/{id}/board` (the strokes, who
may draw, whether the reader is the animator, whether the call is over) and `POST .../board/strokes`, `.../board/clear`,
`.../board/drawer`, under the join rules (anyone else: not found); new refusals `board.not_allowed` (403), `board.full`
(409, `max`) and `board.stroke_invalid` (422, `max_points`). A LiveKit join token no longer lets its page send data
to the room (`canPublishData: false`): board changes reach the call from the server, on the `board` topic.

Row k-call-controls: a LiveKit join answer's `room` gains `controls` (the call controls this person gets, from
`raise_hand`, `people`, `noise_reduction`, `devices`, `background`, `mic_boost`), `backgrounds` (the agency's picture
names, when `background` is among them), `hands` (who has a hand raised now) and `hands_version`. New route `POST
/v1/occurrences/{id}/hand` (`up`, optional `party_id`) under the join rules, answering `hands` and `version`; new
refusal `call.control_off` (403). A raised hand reaches the call from the server, on the `hands` topic, as the whole
list with its `version`: a page keeps the list with the highest version.

## Who must follow

A client that shows a call may show its board from these routes and listen to the `board` topic of the room. A call
page that sent data to the room itself must send it through a server route instead (none did). A call page shows only
the controls its join answer names; an older page ignores the new fields.
