# Findings: uifix/detail-header

Same columns as [lessons.md](../lessons.md). G-PCA-13: the live records detail dropped its header.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-dh-1 | `detail@1`'s `subtitle` and `badges` were drawn only by the mock detail; the records-API detail (web and native) ignored them, so every people drawer opened on the last name alone though the pack specs set both | A prop the schema accepts is drawn by every renderer of the block, the live (records API) one included, not only the mock; the shared part (which fields, in which format, empty ones left out) lives in the runtime (`detailSubtitle`) so web and native draw the same line | `spikes/s4-ui/test/e2e/detail-header.spec.ts` (web and native); `test/unit/detail-header.test.ts`; `tests/mutations.d/ui-detail-header.yaml` | - | enforced |
