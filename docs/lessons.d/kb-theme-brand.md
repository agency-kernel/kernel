# Findings: lane KB, kb/theme-brand

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kb-16 | kb/theme-brand (G-THEME-6-7-3): a theme overlay could declare `assets` (logo slots, favicon) but the build copied none and no shell drew them, a font family could be named but never loaded, and the side panel had one flat fill | The build copies every brand file (refusing one that is missing or resolves outside the tenant directory) and writes `theme/<tenant>/brand.json` per scheme; the web shell heads a sidebar with the full logo (its scheme's file, else the light one) and a rail with the mark, sets the favicon and adds one @font-face per `assets.fonts` entry (family and path kept to plain characters by the schema); `sidebar.background.{start,end}` draw the side panel as a gradient, both defaulting to its flat fill, text checked on each stop | `test/unit/theme-brand.test.ts`, `test/e2e/theme-brand.spec.ts`; mutations `kb-brand-copy-stays-inside`, `kb-brand-scheme-file`, `kb-brand-gradient-default` | 012 | enforced |
