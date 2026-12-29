# Findings: bos/filters-catalogue (a list's own filters, added from the server's catalogue)

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| filtcat-1 | A block's `items` replace the pack's filters there (ADR 039 decision 2), so an agency adding one filter to a list of two would have seen the two vanish. | Adding the first filter to a list copies the pack's filters as they show in the newest draft (in their order, those taken off left out) before the new one; every add is planned on the newest draft, once per field. Going back to the pack's filters takes the entry away, never leaves an empty list. The catalogue's refusals are shown with their reason, not hidden. | `screens/filters-add.spec.ts`; mutations `bos-filters-seed-shown`, `-seed-removed`, `-refused-shown`, `-back-to-pack` | 039 | rule |
