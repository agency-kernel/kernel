# Findings: feat/ui-form-values

Same columns as [lessons.md](../lessons.md). G26/G92 for the pack lane: a create form in a child table or opened
from a route takes its parent from the route or the row.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| fv-1 | A create form under a parent (a room under its school, a contact under its organisation) could not take the parent's id: the user had to pick it again, or the write lacked it | A records form's `values` (field to an argument: `params.<name>`, `row.<field>` or a literal) prefill the fields it lays out, which stay editable, and fix the others, sent with every preview and write. The values are part of the form's identity: another parent starts a fresh form | `spikes/s4-ui/test/e2e/form-values.spec.ts` (mutations `ui-form-fixed-values-sent`, `ui-form-values-prefill`) | 012 | enforced (renderer); the prop joins the form's schema after the schema split |
