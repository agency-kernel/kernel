# Findings: lane KG-LOOK, kglook/icons-users

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kglook-3 | kglook/icons-users (G-PCA2-3): a pack's admin screens needed user-plus, user-x, user-minus, user-search, user-cog, shield-check, gauge and trending-up; the registry had none, so those actions and tiles drew no icon | A registry name is added in all four lists at once (names.ts, the web shapes from the pinned Lucide, the native Lucide map and its component), and in the outline set through its generator where Ionicons has a faithful drawing; the others fall back to the default set by name | `test/unit/icon-sets.test.ts` (outline fallbacks listed by name), `native/src/theme/*.test.ts` (web and native lists agree) | 012 | enforced |
