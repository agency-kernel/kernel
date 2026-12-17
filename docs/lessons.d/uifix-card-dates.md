# Findings: uifix/card-dates

Same columns as [lessons.md](../lessons.md). G48: phone cards showed date fields as raw timestamps.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-cd-1 | A records list drawn as cards (a phone, `collapse: cards`) showed its card title and meta fields with no format, so a date or a timestamp read as raw ISO text (`2027-03-16T08:30:00Z`) where the table drew it formatted (found by a pack lane) | A card draws a field as the table draws it: the format of the column that shows the field; a field no column shows is drawn by its type (a date as `date`, a timestamp as `datetime`), never raw. One helper (`cardFieldFormat`, runtime) for the web and native cards | unit `spikes/s4-ui/test/unit/card-dates.test.ts`; e2e `table-cards.spec.ts` "G48 web" and "G48 native"; mutations `tests/mutations.d/ui-card-dates.yaml` | - | enforced |
