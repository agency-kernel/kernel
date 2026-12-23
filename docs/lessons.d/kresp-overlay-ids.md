# Findings: kresp/overlay-ids

Same columns as [lessons.md](../lessons.md). Lane K-RESP, first part of k-overlay-in-apps (ADR 030 decision 11).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-overlay-ids-1 | The console's Screens page names the pack's `ui/pages` node ids, while the apps compile their pages from each tenant's pages folder. Nothing tied the two together: one tenant's learners page had no `filters` node, one tenant had no sessions page, one tenant's reports page lacked five of the pack's nodes, and two app nodes lacked a field of their pack node | Every pack page has an app page of the same id in every tenant of that pack (or is listed as left out, with the reason); its node ids are node ids of that app page, and its nodes' fields are shown there. Today's gaps are listed and may only shrink | unit overlay-ids.test.ts (CI s4-checks) | 030 | enforced |
