# Findings: kgppl/theme-sizes

Same columns as [lessons.md](../lessons.md). Lane KG-PPL, G-THEME-28, theme values per size class (`spikes/s4-ui`).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgppl-sz-1 | A theme had one set of values for every screen width, so a phone could not have its own page look (larger radii, another active colour) without a second tenant | A theme (the pack's `theme.yaml` or the agency's overlay) may set `sizes: { <size class>: { token: value } }`, applied after that owner's scheme values; an unknown size or token is refused (`ui.theme.unknown_size`, `ui.theme.unknown_token`); the contrast pairs are checked per scheme on the sized values (`ui.theme.contrast_low` names the size); a size with values has its own theme file `<scheme>-<density>-<size>`, listed in the screen doc (`theme.sizes`), and the client reads it at that size; a theme without sizes is compiled and served as before | `test/unit/theme-sizes.test.ts` "a size value applies at that size only", "the validator refuses an unknown size or token", "contrast is checked per scheme on the sized values", "sizesOf lists the sizes"; e2e `test/e2e/theme-sizes.spec.ts`; mutations `kgppl-size-values-apply`, `kgppl-size-unknown-refused`, `kgppl-size-contrast-checked`, `kgppl-size-theme-file` | 012 | enforced (web and the shared host; native reads the same host files) |
