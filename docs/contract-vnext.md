# Contract vnext

Frozen by the merge queue from v78 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Two reason codes, added (row f-video-livekit): `video.provider_refused` (503) and `video.provider_unreachable`
(503), when the video service refuses a room call or cannot be reached. Nothing changed or removed.

## Who must follow

No one has to: a client that shows reason codes by their label gets both from `packs/core/i18n`; one that
switches on codes treats them as any 503 (try again later).
