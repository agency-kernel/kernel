# Findings: lane KG-LOOK, kglook/brand-fonts-css

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kglook-6 | kglook/brand-fonts-css (G-THEME-32): the web shell put the brand's @font-face rules in an inline `<style>`, which the server's CSP (`default-src 'self'`) refuses, so a brand font named in a theme overlay never loaded in the served app; the e2e test ran without the CSP and passed | Anything the shell adds to the document head is a same-origin file, never inline CSS or script; a test of it runs under the server's own CSP header | `test/e2e/theme-brand.spec.ts` (G-THEME-32 test sets the CSP of crates/server/src/ui.rs), `test/unit/theme-brand.test.ts` | - | enforced |
