# Contract vnext

Frozen by the merge queue from v256 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A command's `requires_when` rule may name a condition in `only_if`, over the record and its related records: the rule
  asks only while it holds, and also when it cannot be told. The row's `_can` flag follows.
- An access attribute of a blueprint may read a label that copies a text field of another record, so a policy may follow
  the state of a parent.
- Session and report records gain `report_state`, `session_report` and (a score) `section_status`: texts, nullable. Rows
  written before hold none until their session or section next changes state.
- New refusal `report.withheld` (409): a report is not signed while its session keeps it out of sight.

## Who must follow

A pack that declares none of these keys loads and answers as before. No route changes shape.
