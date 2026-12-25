# Findings: lane K-MSG, a parent sees the meeting they booked (row f-messages-onboarding)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-book-1 | A parent could book a meeting and not see it afterwards, so each message about it was refused, or lay hidden in their inbox | Whoever booked a place sees that place and its meeting while they hold it, and nobody else's; a message about a record is tested up to its sending | `a_parent_sees_only_the_place_they_booked`; mutations kmsg-booker-own-place, kmsg-booker-own-meeting, kmsg-booker-gave-back | 004 | enforced |
| kmsg-book-2 | The people on a record were found by the attribute's column, and every such attribute has the column `id`: a second one (`bookers`) took the place of the first, so participants no longer saw their sessions | What an attribute reads is kept on the attribute itself; the property test draws every people attribute of the pack | `sql_filter_equals_point_decisions`, `whoever_takes_part_in_a_session_sees_it`; mutation kmsg-people-by-attribute | 004 | enforced |
