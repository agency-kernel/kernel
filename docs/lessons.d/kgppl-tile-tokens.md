# Findings: kgppl/theme-tile

Same columns as [lessons.md](../lessons.md). Lane KG-PPL, G-THEME-26, UI stat tile tokens (`spikes/s4-ui`).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgppl-tl-1 | A stat tile took its radius, padding and shadow from the shared block rule, its value size from `font.size.display` and always drew its icon first in the flow, so a tenant could not give tiles a larger radius, a 32 px value or a top-right icon without changing every block | A tile reads `tile.{radius,padding,shadow}`, its value `tile.value.{size,tracking}` and places its icon by `tile.icon.placement` (`start`: in the flow, or `top-end`: the top right corner; any other value is refused, `ui.theme.unknown_icon_placement`); each defaults to what the tile rendered before, in every density | `test/unit/tile-tokens.test.ts` "tile tokens default to what the tile read before them", "a tenant overlay sets the tile tokens; an unknown tile token or icon placement is refused", "a tile reads the tile tokens in the web renderer"; e2e `test/e2e/tile-tokens.spec.ts`; mutations `kgppl-tile-defaults-unchanged`, `kgppl-tile-reads-tokens`, `kgppl-tile-icon-top-end`, `kgppl-tile-placement-refused` | 012 | enforced (web; native tiles read them later) |
