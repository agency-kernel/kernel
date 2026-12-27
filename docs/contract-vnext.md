# Contract vnext

Frozen by the merge queue from v269 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

A new route, `POST /v1/occurrences/{id}/assistant` (f-ai-assistant, part 1): a person in a session's call whom
`video.assistant.ways` lists asks the AI about that session. The body is the help chat's (`{messages: [{from: person |
assistant, text}]}`, oldest first, the last the person's); the answer is `{text, cut_short}`. Anyone else gets not
found. Refusals are the gate's: `ai.not_connected`, `ai.switched_off` (until `ai.features` lists the new feature
`session_assistant`), the month's limit. Two new settings, `video.assistant.ways` and `video.assistant.context`.

## Who must follow

Nobody: the route and the feature are new, and both settings default to empty, so nothing changes until an agency
lists the feature. A client that offers the assistant calls the new route.
