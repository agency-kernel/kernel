# Findings: uifix/nav-icons

Same columns as [lessons.md](../lessons.md). G-UX-6: nav icons from the icon registry.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-ni-1 | Every nav item declares a registry icon (`icon: IconName`), but the web and native shells still drew a fixed emoji map (`ICON_GLYPHS`, marked deprecated "until the shell draws `<Icon name>`"), so a name outside the 12 old ones drew a bullet, the theme's icon set never reached the menu and the demo walkthrough failed its navigation column on 10 screens | A shell draws what the document declares through the one registry renderer (web `Icon`, native `Icon`), never a parallel table; a deprecated stand-in is removed in the change that replaces it, so nothing can fall back to it | `spikes/s4-ui/test/e2e/nav-icons.spec.ts` (web and native, sidebar and phone tabs: an SVG of each item's icon, no emoji left); `tests/mutations.d/ui-nav-icons.yaml` | - | enforced |
