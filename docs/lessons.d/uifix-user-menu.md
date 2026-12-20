# Findings: uifix/bundle-8 (user menu)

Same columns as [lessons.md](../lessons.md). G-PCM2-MENU (#187): on a phone the web header drew "Dark mode" and
"Search Ctrl K" as buttons that wrapped under every page title.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-um-1 | The header's own controls kept their wide-screen form at the compact size and pushed the title bar onto two rows | At the compact size the header's own controls (light/dark, search, sign out) fold into one user menu button, a real menu (arrow keys, Escape gives focus back, the scheme a menuitemcheckbox); search keeps its dialog and Mod+K; an item runs only after the menu has given focus back to its button, so a dialog it opens returns focus there; from medium up they stay in the bar | `spikes/s4-ui/test/e2e/user-menu.spec.ts`, `spikes/s4-ui/test/e2e/sign-out.spec.ts`; `tests/mutations.d/ui-user-menu.yaml` | 012 | enforced |
