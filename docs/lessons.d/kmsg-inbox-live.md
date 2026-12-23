# Findings: kmsg/inbox-live

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row 1 (k-inbox-live).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-1 | "Mark all as read" writes many rows at once: it could mark what the reader was not shown, or stop at the scan's bound without saying so | It marks only messages up to the newest one shown, about records the reader may view, within the agency's keeping time; past the bound it answers `more` | server `--test inbox`; mutations kmsg-read-all-until, -read-all-under-view, -read-all-more, kmsg-inbox-keep-days | 004 | enforced |
| kmsg-2 | A mark whose request never reached the server left the button off for good, with nothing said | A write that fails to reach the server is shown like a refusal and leaves its control usable | e2e `inbox-live.spec.ts` a mark that never reached the server | 011 | enforced |
