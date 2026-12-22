# Findings: boui/console-publish-ambiguous-time

Same columns as [lessons.md](../lessons.md). Scheduling on the console's Changes & publish page, after the #30 review note.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-5 | A wall time the autumn clock change repeats resolved to the later pass in Paris and the earlier in New York: one correction step lands on whichever side the guess starts from | A repeated wall time is its first occurrence in every zone: try the zone's offsets a day either side, keep those that read back as the wall time, take the larger | publish.spec.ts "a wall time … has twice is its first occurrence" (Paris and New York) | | done |
| boui-6 | After a scheduled publish the draft is gone, so a drafted time zone fell back to the live one: the banner showed the New York time as a Paris time | A scheduled time reads in the zone it was scheduled in, with its offset; the zone is kept with the scheduled version | same spec, banner and history chip | | done |
