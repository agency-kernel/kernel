# 051. A chart series leaves a control out, or names its own date: declared in the page, never silent

- **Status:** proposed
- **Date:** 2026-12-29

## Context

A chart's controls (a filter bar or panel, a period) send one filter, written on the chart's entity. Since G-PCL-33 a
series that counts another entity maps each field the controls send to a field of its own (`fields`, see
docs/ui-config.md), and publish checks each mapped field on that entity. A series that leaves a control field
unmapped is refused (`ui.filter.series_field_unmapped`), so a chart either filters every series or does not publish.

Some series have no field for a control. Memberships store no start: a period cannot narrow "people holding a role".
Adding a start date to memberships would be a kernel migration with nothing to fill the rows held today, so a period
over memberships would count from the migration day, not from when each role began. Which date such a series should
read is the pack's question, not yet settled.

## Decision

1. **A series names, for each control field, its own field or none.** In a series' `fields`, a control field maps to a
   field of the series' entity (as before), or to null: the series is not narrowed by that field. A date the pack
   settles on later is one line in the page (`created_at: starts_at`), not a kernel change.
2. **Never silent.** Null is written by the page. A control field the series does not name is still refused, and a key
   no control of the chart sends, null or not, is refused (`ui.filter.series_field_unknown`).
3. **What is sent.** The series is sent the controls' filter without the terms on a field it leaves out: an `and` keeps
   the others, and an `or` holding such a term is left out whole, since it no longer narrows. Nothing left: no filter.
   An `exists`' condition names the related entity's fields and is kept as it is. Publish checks nothing on the
   series' entity for that field.
4. **Said where it is read.** The series' legend entry says "(not narrowed by every filter)", in the reader's language
   and to a screen reader, for every kind of chart; a one-series donut, whose legend names categories, says it under
   its legend. Nobody reads a period total into it.

## Consequences

- A chart can show a series beside a period that does not apply to it; its legend says so. The words are general (the
  renderer does not name each control); a page that needs more names it in the series' label.
- No kernel, API or access change: the server judges each series' filter as before, and receives fewer terms.
- Reviewed by mutation: tests/mutations.d/kresp-k-membership-period.yaml.
