# Findings: lane K-MOB, kmob/timezone-badge

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmob-6 | k-timezone-badge part A: an instant with no zone of its own showed in the reader's zone only, so a reader outside the agency's zone saw times that did not match the agency's, with nothing to say so. A gap that changes at each side's summer-time change (the US and the EU change two weeks apart) is easy to get wrong | An instant shows in the record's zone, else the agency's when the tenant shows both times; a reader whose wall clock differs at that instant also gets their own time on every format that shows a time (`when` included), with their weekday when their day differs; a date-only format shows the agency's day alone. The comparison is of wall clocks at the instant, never of fixed offsets. Formats hold no words: the second time needs the platform string `runtime.your_time` | `test/unit/timezone-badge.test.ts` (New York, Auckland, Lagos, the March 2027 changes, a record's own zone, a span, date-only formats, `when` and `date_range`, the switch off, `bothTimes`, the web and both native option builders); mutations kmob-both-times-differ, kmob-date-only-no-time, kmob-when-both-times, kmob-web-both-times | - | enforced for pages; the zone and switch reach documents in part B, messages in part C |
