# Findings: kvid/vc-background-load

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kvb-1 | The e2e "a picture goes behind the person" failed on a loaded machine (a reviewer's full run, #412; reproduced with 6 copies at once, 2 of 6 red): the camera's background loads its processor's code and model, which takes seconds under load, before or after the processor attaches; here the processor's poll had only the 5 s default of `expect.poll`. | Every wait after a choice that loads a model or other large asset gets a timeout of its own, sized from a run under load (several copies with `--repeat-each N --workers N`), and the test is `test.slow()` when its waits add up to most of the default minute. | e2e `video-call-controls` "a picture goes behind the person": 12 of 12 at 6 workers. | - | new |
