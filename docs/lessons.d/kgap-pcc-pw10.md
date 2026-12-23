# Findings: kgap/pcc-pw10

Same columns as [lessons.md](../lessons.md). Lane K-GAP, G-PCC-PW10.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-pcc-pw10-1 | The shell folded its controls into a user menu only at the compact size; on a desktop, light/dark and sign out were text buttons and nothing named the signed-in person. | A shell layout one product needs at every size is a declared option (`navigation.user_menu`), not a new default: absent, every tenant keeps its shell. What the shell shows about the person comes from a query of their own record, so access stays the query's, and a refused read shows nothing. | `test/unit/user-menu-every-size.test.ts`; `test/e2e/user-menu.spec.ts` G-PCC-PW10 (red without the shell change); mutation kgap-pcc-pw10-every-size | - | enforced |
