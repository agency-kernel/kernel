# Findings: feat/planning-ui

Same columns as [lessons.md](../lessons.md). Planning step 14, part 1: sessions list, filters, detail with a history
tab, cancel and move dialogs, as config on the server-driven renderer.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| pui-1 | A command form labelled its declared inputs by their raw names ("reason", "detail"): the label lookup read only the entity's fields | A form field is labelled from what it is: a command input from the command's metadata, a field from the entity's | `sessions.spec.ts` E3 (`getByLabel('Details')`, `getByLabel('Reason *')`) | 012 | enforced |
| pui-2 | A value chosen in an edit or command form before its record arrived was overwritten by the record and never previewed | What the user changed wins over a record arriving later, and changes made before the record, flags or metadata arrived are previewed once they have | `sessions.spec.ts` E3 (`data-preview` refused right after choosing the reason), two fresh runs | 012 | enforced |
| pui-3 | A disabled command button gave no reason | A command a row's flag refuses shows why, from the row's state label (`action.unavailable_in`), as the button's accessible description | `sessions.spec.ts` E3 (`toHaveAccessibleDescription('Not possible while Cancelled')`) | 012 | enforced |
