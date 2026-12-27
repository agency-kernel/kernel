# Findings: kvid/f-ai-assistant-zone

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Mutations are entries of `tests/mutations.d/kvid.yaml` (`scripts/mutate.sh --only <id>`); each was run on this
branch: its test passed unmutated and failed with the protection removed, with the assertion named in `fails_with`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kai-6 | The session assistant told the AI a session's times in UTC (f-ai-assistant, part 1), so a tutor asking "what time is my session" read an hour the agency's clock does not show. The owner chose the agency's zone (27 Dec). | A time the assistant tells is in the agency's zone (`tenant.time_zone`), with its offset, and the zone is named once, first, whenever a time is told; never without one. The session's own zone, a free text, is not told. | Unit `assistant::tests::the_zone_is_told_with_a_time_only`, `only_a_closed_choice_or_a_time_is_told`; server `session_assistant` (Paris). Mutations `kai-zone-times-in-the-agency-zone`, `kai-zone-named`, `kai-zone-only-with-a-time`, `kai-zone-read-from-the-setting`. The earlier row kai-3 now says the same. | - | new |
