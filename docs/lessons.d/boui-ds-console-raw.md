# Findings: boui/ds-console-raw

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-71 | The raw-colour test of web and native never read the console: after five branches moved its colours to tokens, the theme page still wrote `'#000000'` for a field with no colour, and the theme model still filtered on `'ref.'` to count readers no one read | A rule over renderers names every app it covers; when a part moves onto the shared tokens, the test is widened to that part in the same row, with no file left out, rather than counted down in a ceiling | test/unit/console-tokens.test.ts; mutations boui-ds-console-raw-colour, boui-ds-console-ref-token | - | done |
