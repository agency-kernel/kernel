# Findings: lane KB, kb/theme-nav

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kb-12 | kb/theme-nav (G-THEME-25): menu items had a fixed 6 by 10 px padding, `radius.card` and `font.weight.strong` for the current item, and the side panel had no shadow, so a tenant could not draw pill-shaped menu items or a raised sidebar; native menu items drew the current item at regular weight | Menu items read `nav.item.{paddingX,paddingY,radius,weight}` and `nav.item.current.weight`, the sidebar and rail `nav.sidebar.shadow`, each defaulting to what the rules read before (new system tokens `inset.item.{x,y}`); native reads the same tokens through `navItemShape` and `sidebarShadow` and leaves out a shadow that draws nothing | `test/unit/theme-nav.test.ts`; mutations `kb-nav-defaults-unchanged`, `kb-nav-web-sidebar-shadow`, `kb-nav-native-current-weight` | 012 | enforced |
