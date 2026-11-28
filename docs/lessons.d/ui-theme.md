# Findings: feat/ui-theme

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables there.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uit-1 | The web renderer's CSS read three token names that no theme defines (`--color-surface`, `--color-danger`, `--color-border`) and hid it behind raw fallbacks (`#fff`, `#b00020`, `#ccc`): the record drawer, form errors and the reference picker stayed white in a dark theme, and no agency could restyle them | Renderer styles read only declared design tokens: no raw colour, no `var()` fallback, no variable that a compiled theme does not define. A pack may set values for core token names and never add a name | `test/unit/theme.test.ts` "reads only declared tokens" (listed the 12 offences on the old CSS); `validateTheme` refuses unknown names from a pack or a tenant (`ui.theme.unknown_token`) | 012 | enforced |
| uit-2 | An agency overlay that changes only `color.brand.primary` on top of a pack with its own dark scheme kept the pack's dark `onPrimary`: 3.5:1 on its buttons | Contrast is checked on the compiled theme of every scheme after every layer (core, pack, scheme, agency), over every text/background pair the renderer uses (`CONTRAST_PAIRS`), not only on the agency's own values | `theme.test.ts` (a pack dark muted text and an unmeasurable colour are refused); the fixture agency had to set its own `onPrimary` | 012 | enforced |
