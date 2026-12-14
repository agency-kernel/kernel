# Findings: lane KB, kb/theme-button

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kb-10 | kb/theme-button (G-THEME-23): every button's radius, padding and label weight were fixed in the button rules (`radius.card`, 14px, `font.weight.strong` for primary), so a tenant could not give its primary button a pill shape or a shadow without changing every card; native buttons drew a regular-weight primary label | Buttons read `button.{radius,paddingX,weight}`, `button.primary.{radius,weight,shadow}` and `button.secondary.{radius,weight}`, component tokens aliasing system tokens (new `control.paddingX.md` and `shadow.none`), each defaulting to what the rules read before; native reads the same tokens through `buttonShape` and leaves out a shadow that draws nothing | `test/unit/theme-button.test.ts`; mutations `kb-button-defaults-unchanged`, `kb-button-web-primary-shadow`, `kb-button-native-clear-shadow` | 012 | enforced |
