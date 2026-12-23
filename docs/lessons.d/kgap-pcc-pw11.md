# Findings: kgap/pcc-pw11

Same columns as [lessons.md](../lessons.md). Lane K-GAP, G-PCC-PW11.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-pcc-pw11-1 | The shell's mode switch marked a mode only on that mode's own route, so on every other page no mode looked current. | A shell control that shows a state has to be able to resolve that state on every page, not only on the page that sets it. Here: the page's own items name it (`contexts`), else the last choice in the tab. The validator refuses a name that matches nothing. | `test/unit/mode-switch-context.test.ts`; `test/e2e/shell-header-slot.spec.ts` "(header switch) web: a page of one mode marks it" (red without the change) | - | enforced |
