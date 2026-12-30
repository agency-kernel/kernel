# Findings: ksrc/duration-format

Same columns as [lessons.md](../lessons.md). Lane K-SRC, factory "figures".

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-df-1 | The format `minutes` is a time of day, so a length in it reads as a clock (90 is 01:30). | A length has its own format (`duration`: a number of hours, shown in hours and minutes in the reader's words); a format's name is not reused for another meaning. | spikes/s4-ui/test/unit/formats.test.ts; mutation `duration-to-the-minute` | 025 | enforced |
