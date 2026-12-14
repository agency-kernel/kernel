# Findings: lane KB, kb/theme-heading

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kb-11 | kb/theme-heading (G-THEME-24): the page title and section headings read `font.weight.bold` and `font.weight.strong` directly and had no letter spacing, so a tenant could not give its titles a lighter weight or tighter tracking without changing every bold text; native section headings were drawn at 700 where the web draws 600 | Page titles read `heading.title.{weight,tracking}` and section headings `heading.section.{weight,tracking}` (component group `heading`), each defaulting to what the rules read before; native reads the same tokens through `headingType`, with an `em` tracking scaled by the font size | `test/unit/theme-heading.test.ts`; mutations `kb-heading-defaults-unchanged`, `kb-heading-web-title-tracking`, `kb-heading-native-em-scales` | 012 | enforced |
