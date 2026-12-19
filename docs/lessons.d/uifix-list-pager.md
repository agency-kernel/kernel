# Findings: uifix/list-pager

Same columns as [lessons.md](../lessons.md). G-PCC-PW5 (#108), part 1 of 2: a records list paged by Previous and
Next only, with its range above the rows, where the existing screen ends each list in a footer with the range, the
page numbers and a "Go to" entry.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-lp-1 | A list of many pages could only step one page at a time, and showed no page count | A paged list can show a numbered footer (`pager: numbered`): its range, the first and last page and those around the current one with gaps between, and a "Go to" entry held to the pages; which numbers show is one runtime rule (`pageItems`) shared by web and native | `spikes/s4-ui/test/unit/pager.test.ts`; `spikes/s4-ui/test/e2e/list-pager.spec.ts`; `tests/mutations.d/ui-list-pager.yaml` | - | enforced |
