# Findings: feat/ui-tiles

Same columns as [lessons.md](../lessons.md). UI conception Phase 1 (`spikes/s4-ui`): tiles.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ti-1 | The tile's warning and danger accents were two CSS classes named after the threshold, so no other tone could colour a tile | A tile may name an icon, a tone (any registry tone) and a caption (all optional). The accent is the tone token's colour (`var(--token)` on the web, the theme value on native); a threshold that holds wins over the tile's own tone; an unknown tone or icon draws nothing and the value stays | `test/unit/tiles.test.ts`; `test/e2e/tiles.spec.ts` (web and native) | 012 | enforced |
| ti-2 | — | Open for F0-a's walk: `tone` and `icon` checked with `isKnown` at build | — | 012 | open |
