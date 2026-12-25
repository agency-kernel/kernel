# Contract vnext

Frozen by the merge queue from v156 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Row k-call-guests (watching): new routes `GET /v1/occurrences/{id}/watch` and `GET /v1/occurrences/{id}/watches`.
The first answers, inside the join window, a person holding a `video.watch.roles` role who sees the session: `room`
(`service`, `url`, `token`, `watcher: true`, `shown`, `expires_at`, `reconnect`) and `closes_at`, or `opens_at` before
the window. The token publishes nothing (no camera, microphone, screen or data) and carries the participant attribute
`role: watcher`; with `shown` false the watcher is hidden from the room. The second answers the same people `items`
(`watcher_id`, `watched_at`, `shown`), newest first. Anyone else: not found.

## Who must follow

A call page may show that a participant with the attribute `role: watcher` is watching, and may offer staff the
watch route; one that does neither still works. No existing route or answer changes.
