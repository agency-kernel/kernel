# Contract vnext

Frozen by the merge queue from v135 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Row k-call-whiteboard: a session's shared whiteboard. New routes `GET /v1/occurrences/{id}/board` (the strokes, who
may draw, whether the reader is the animator, whether the call is over) and `POST .../board/strokes`, `.../board/clear`,
`.../board/drawer`, under the join rules (anyone else: not found); new refusals `board.not_allowed` (403), `board.full`
(409, `max`) and `board.stroke_invalid` (422, `max_points`). A LiveKit join token no longer lets its page send data
to the room (`canPublishData: false`): board changes reach the call from the server, on the `board` topic.

## Who must follow

A client that shows a call may show its board from these routes and listen to the `board` topic of the room. A call
page that sent data to the room itself must send it through a server route instead (none did).
