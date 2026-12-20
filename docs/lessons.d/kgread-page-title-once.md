# Findings: kgread/page-title-once

Same columns as [lessons.md](../lessons.md). G-PCC-PW9, walkthrough row 13 (finding A8).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgread-page-title-once-1 | Every page showed its title twice: the shell's h1, then the page's own `page-header@1` card | A page that opens with its `page-header@1` (first node in reading order, not hidden by `show_if`, not in tabs, a drawer or a repeat) names itself there: the shell leaves out its title and that header is the level-1 heading, on web and native, so a page has one title and one h1 | `spikes/s4-ui/test/unit/page-title-once.test.ts`; `test/e2e/page-header.spec.ts` (one level-1 heading, the shell bar has no h1, web and native); mutations `kgread-page-title-once-web-shell`, `kgread-page-title-once-native-shell` | - | enforced |
