# Findings: kgread/ui-should-bundle

Same columns as [lessons.md](../lessons.md). Should rows G-PCA-18, G-PCA-16 and G-PCA-15 (pack gaps.md), one bundle.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgread-ui-should-bundle-1 | A gender pill could not carry today's ♂ / ♀ marks: the icon registry had no gender symbols, so `icon_map` drew nothing (G-PCA-18) | As kglook-3: a registry name goes in all four lists at once (names.ts, the web shapes from the pinned Lucide, the native Lucide map and its component); `mars` and `venus` have no faithful Ionicons outline, so the outline set falls back to the default by name | `test/unit/icon-sets.test.ts` (outline fallbacks listed by name), `native/src/theme/theme.test.ts` (web and native lists agree) | 012 | enforced |
| kgread-ui-should-bundle-2 | The filter panel's renderer folded fields past `more_after`, but the block schema refused the key, so no page could use it (G-PCA-16) | A prop a renderer reads is declared in its block schema in the same change, with its example in the block's catalogue | `test/unit/filter-panel.test.ts` (schema takes `more_after` 1..20), `examples.yaml` `more-after` | - | enforced |
| kgread-ui-should-bundle-3 | The weekly grid's note for a record whose parent is not set yet named the generic field label (« Renseignez d'abord Personne »), with no way for a pack to say it in its own words (G-PCA-15) | A block's fixed sentence a pack may need to word differently is an optional `Label` prop that falls back to the core string | `test/unit/weekly-grid.test.ts` (`unbound` accepted, sent localised) | - | enforced |
