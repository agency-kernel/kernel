# Contract vnext

Frozen by the merge queue from v237 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Added only: `POST /v1/help/chat` (row f-ai-help-chat), the help assistant. Body `{ messages: [{ from: person |
assistant, text }] }`, oldest first, the last the person's; answer `{ text, cut_short }` (true: the answer stopped at the longest allowed). For whoever reads the
agency's help (`GET /v1/help`). Refused, before anything is sent or counted: `ai.not_connected` (no proven `ai`
connection the route can use: only the simulator), `ai.switched_off` (help_chat not in `ai.features`, the default),
`ai.monthly_limit`, `ai.no_question`, `ai.question_too_long`, and the new `ai.unknown_speaker` (422: a `from` other
than person or assistant). Nothing of the conversation is kept.

## Who must follow

Nobody: a new route and a new reason, no change to an existing answer. The help screen may offer the chat.
