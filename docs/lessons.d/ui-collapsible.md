# Findings: feat/ui-collapsible

Same columns as [lessons.md](../lessons.md). UI conception Phase 1 (`spikes/s4-ui`): collapsible sections.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| co-1 | A first draft named the choice `collapse: open | closed`; both words are pack status names, and the H1 scan refused them | A detail section may fold behind its heading: `collapsed: true` (folded at first) or `false` (shown, foldable); absent, as before. Web uses `<details>`/`<summary>` (the disclosure for keyboard and screen readers), native a heading button with `aria-expanded`. Prop values avoid pack vocabulary: a boolean, not status-like words | `test/unit/collapsible.test.ts`; `test/e2e/collapsible.spec.ts` (web and native); `test/unit/fitness.test.ts` (H1) | 012 | enforced |
| co-2 | — | Open: a collapsible layout region (not only detail sections) needs `compile.ts` to pass the key through, after F0-a's walk | — | 012 | open |
