# Findings: lane K-DS (kds/look-color)

Same columns as docs/lessons.md; folded there at merge.

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-lc-1 | A theme that chose the Modern look and gave no brand colour there lost the colours it already had and was drawn in the look's own blue | When neither the pack nor the agency names a brand colour, the look starts from the brand colours their classic values draw, also when they are set on the palette; a named colour stands alone | `test/unit/look.test.ts` "ITS OWN COLOURS STAY", "A COLOUR SET ON THE PALETTE STAYS", "A COLOUR IT NAMES STANDS ALONE" | 012 | enforced |
