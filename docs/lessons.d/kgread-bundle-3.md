# Findings: kgread/bundle-3

Same columns as [lessons.md](../lessons.md). Small tier-2 rows, one commit each (lane-common PR size).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgread-bundle-3-1 | A list's status showed as an outlined pill with its icon in the table, but as a plain pill on the cards (phones, and the cards view): the card badge took the column's tones and not its `icon_map` (G-PCA-20) | A card draws its badge from the column that shows the same field, in full: format, tones and icons together (`cardBadgeFormat`, `cardTones`, `cardBadgeIcons`) | `test/unit/table-pcl.test.ts` (native card), `test/e2e/table-pcl.spec.ts` (web card); mutations `kgread-card-badge-icons-*` | - | enforced |
