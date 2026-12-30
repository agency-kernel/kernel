# Findings: ksrc/own-fields-preview

Same columns as [lessons.md](../lessons.md). Lane K-SRC, k-own-fields-preview-loop.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-ofp-1 | A form with a tenant's fields built its metadata anew on every draw. Its preview effect depended on that object, so one edit was previewed about twice a second for as long as the form stayed open, up to the write limit. No test counted the requests, and it reached main. | An effect that sends a request depends on what was served or typed, never on a value built while drawing. A form's test counts the previews of one edit, after waiting longer than the time between two. | `spikes/s4-ui/test/e2e/own-fields.spec.ts` (PREVIEWED AGAIN, PREVIEWED WITHOUT AN EDIT), web and native | 038 | enforced |
