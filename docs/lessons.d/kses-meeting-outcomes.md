# Findings: kses/meeting-outcomes (how a meeting ends)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| sout-5 | A meeting was held as soon as anyone came: one whose animator waited alone, or whose people waited for nobody, read as held | An outcome is decided per type and mode, from who came on each side, and every cell has its case in one test | `session_outcome::a_meeting_ends_as_who_came_says`; mutations `meeting-outcome-*` | 018 | enforced |
