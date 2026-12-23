# Findings: boui/console-ux-change-bar

Same columns as [lessons.md](../lessons.md). The change bar and the review page (row bo-ux-change-bar).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-13 | The change bar's link named the review page by its resource (`versions`), not its page id (`publish`): an unknown id falls back to home, so the link led home and typecheck could not tell | A link test follows the link and checks where it lands, from both the agency's console and the platform team's view | changebar.spec.ts "one bar on every agency page", "the platform team sees the same bar" | | done |
| boui-14 | The settings page kept its own draft counter beside the new bar: two counts of the same draft on one page | One count of changes not live yet, in the bar every agency page shows; a page does not repeat it | changebar.spec.ts and settings.spec.ts read the bar | | done |
| boui-17 | The bar said "Everything is live" while Screens held unpublished changes in their own draft and a publish was planned for later (review of bo-ux-change-bar): it counted one draft and spoke for all | A count says what it counts and claims nothing beyond: the bar names the four pages its draft covers and is left off pages with their own count | changebar.spec.ts "no bar on Screens and Terminology", "a publish planned for later" | | done |
