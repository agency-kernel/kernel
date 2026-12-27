# Findings: kvid/f-ai-assistant-internal

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Mutations are entries of `tests/mutations.d/kvid.yaml` (`scripts/mutate.sh --only <id>`); each was run on this
branch: its test passed unmutated and failed with the protection removed, with the assertion named in `fails_with`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kai-5 | Review of f-ai-assistant part 1 (#315): the session assistant tells the AI each closed choice `video.assistant.context` lists, and an organiser's seat reads the session as the flow principal, so a field masked from them (ADR 004) would still be read and told. | A field the blueprint marks internal (`access.internal`) is never told, whatever the setting lists and whoever asks. | Unit `assistant::tests::only_a_closed_choice_or_a_time_is_told` (an internal closed choice and an internal time are not told). Mutation `kai-assistant-no-internal-field-told`. | 004 | new |
