# Findings: boui/bundle-4

Same columns as [lessons.md](../lessons.md). Small console items.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-24 | The team table said what each role "can do" ("Everything"), while the operator policies give every role one right today and ADR 029 never lets an operator read agency records without a support grant (review #79) | A role is shown by its name; what it may do is the server's to say, and the console states no right the policies do not grant | support.spec.ts "the team: … their role by name" | | done |
