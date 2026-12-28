# Lessons from kmob/diagnostics-early

Same columns as [lessons.md](../lessons.md).

| Id | Finding | Rule | Check | Status |
|---|---|---|---|---|
| kmob-32 | The apps' crash reporter sent nothing before the app had its API (`setReportSink` is called from an effect), so a crash while the app starts or draws its first screen was lost: the crashes most worth knowing. | A report made before the first sink is kept, at most MAX_REPORTS, each once, with the page being drawn if there is one yet (`setReportPage`, set where the page is drawn and cleared at a reset) and its stack, and sent with the first sink, with that sink's app. Once a sink was set, none (a sign-out) keeps nothing, so no report of one person's page leaves with the next one's API. | `test/unit/diagnostics.test.ts` (before the first sink; a first none; a sink, none, then the next sink; a repeated start-up crash); mutations kmob-diag-early-kept, -bounded, -once, -app, -signout, -each-once | done |
