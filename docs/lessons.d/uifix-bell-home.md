# Findings: uifix/bundle-8 (bell home)

Same columns as [lessons.md](../lessons.md). G-PCM2-BELL (#187): pupils and parents got no header bell because its one
route was a page they may not open; pointing it at `page.home` was refused as an unknown route where the tenant
declares its home as `screens.home` only.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-bh-1 | The renderers and the compiler treat `page.home` as each principal's landing page, but the validator knew only declared routes, so a shell reference (the bell) could not follow the home | `page.home` is always a route a reference may name (it resolves to the principal's landing page); the home itself must still be a declared page or route | `spikes/s4-ui/test/unit/bell-home.test.ts`; `tests/mutations.d/ui-bell-home.yaml` | 012 | enforced |
