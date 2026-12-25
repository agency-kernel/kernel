# Lessons of kresp/k-filter-panel-computed

| id | What was missing | Rule | Check |
|---|---|---|---|
| kresp-k-filter-panel-computed-1 | filter-panel@1 looked a field up among the entity's stored fields only, so a computed column (a date, a count) the meta lists under `read_model`, with its type and served operators, was left out without a word (G-PCW-23) | A block that reads a field's type takes it from `fields`, else from `read_model`; a column of no known type is no field. The served operators still decide which widget shows | unit `filter-panel-computed.test.ts`, e2e `filter-panel.spec.ts` "G-PCW-23" (a computed date on web at 375, 768 and 1440 px and on native; a computed timestamp on both); mutations `kresp-k-filter-panel-computed.yaml` |
