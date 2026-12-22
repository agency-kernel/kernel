# Findings: kgap/bundle-4

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row 1 (f-ui-gaps, rest): renderer (`spikes/s4-ui`).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-bundle-4-1 | Count strings had one form, so a French panel read "1 actifs" and a pack overrode six core strings with "(s)" | A count text goes through `countText` (or `pluralTemplate`): the `<key>.one` string where the locale's plural rule reads the count as one, else `<key>`; a language adds `.one` only where its singular differs | `test/unit/plurals.test.ts`; `test/unit/renderer-strings.test.ts` (countText keys scanned, every `.one` has its key and placeholders); `test/e2e/filter-panel.spec.ts` G-PCL-7 web and native (fail with the panel's count read through `interpolate`) | - | enforced |
| kgap-bundle-4-2 | A sidebar item's count was drawn on its icon, the phone tabs' placement, so in a list row it ran into the label | Where a count sits follows the navigation's shape (`badgeAtEnd`): a pill at the end of a sidebar row, on the icon in a rail and in tabs; web and native share the rule | `test/unit/nav-badge.test.ts`; `test/e2e/nav-badges.spec.ts` G-PCL-12 web and native (fail with the count on the icon) | - | enforced |
