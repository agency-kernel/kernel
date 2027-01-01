# Findings: lane K-DS (kds/bundle-10)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-b10-1 | The clock of a countdown took the date of every answer, a kept copy's too, and could fall back by its age | The server's time never goes back: a date older than the newest seen is not the time | `test/unit/timed-notice.test.ts` "A KEPT ANSWER HOLDS THE CLOCK BACK" | 012 | enforced |
