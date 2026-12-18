# Findings: uifix/notice-actions

Same columns as [lessons.md](../lessons.md). G-PCA-10: notice@1 draws its node actions.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-na-1 | The compiler walked and kept a notice's node actions (access-pruned like any node's), but the web and native notice renderers drew only the label, so the dashboards' "see the charts" under their notice was in the document and never on screen, with no error anywhere | A block renderer draws every part of the node the document carries (`actions` included) or the block's schema refuses that part at compile time; a part the compiler keeps is never silently dropped by a renderer | `spikes/s4-ui/test/e2e/notice-actions.spec.ts` (web and native: the action shows and opens its page); `tests/mutations.d/ui-notice-actions.yaml` | - | enforced |
