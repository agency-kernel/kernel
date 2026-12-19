# Findings: uifix/date-range-format

Same columns as [lessons.md](../lessons.md). G-PCC-PW4 (#108): a period list showed its start and end as two date
columns, where the existing screen shows one Période column with the start, a bar with today's marker, and the end.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-drf-1 | `range` (G-PCB-3) joined two numbers only; two dates had no span format, so a period took two columns and showed nowhere how far the year had gone | A pair of fields that reads as one span is one column built by `range.to`, for numbers (`range`) and dates (`date_range`); a date span measures today against its end date counted whole, and draws the bar only with both ends | `spikes/s4-ui/test/unit/formats.test.ts` ("G-PCC-PW4 ..."); `spikes/s4-ui/test/e2e/date-range-format.spec.ts`; `tests/mutations.d/ui-date-range-format.yaml` | - | enforced |
