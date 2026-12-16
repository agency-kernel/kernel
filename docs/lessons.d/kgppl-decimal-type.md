# Findings: kgppl/decimal-type

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Lane KG-PPL, x-decimal-field part A2 (stacked on kgppl/decimal-codec; split #118). Test
`a_decimal_field_is_checked_at_load` (manifest); mutation in `tests/mutations.d/kgppl-decimal-type.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgppl-dec-2 | A pack could not declare an exact decimal: an amount or a number of hours with decimals was an int in hundredths or a float | `type: decimal` needs `rules.scale` (0 to 6; refused on other types) and is a `numeric(18, scale)` column; `min`/`max` apply to it in whole units. A ref on a decimal is refused by the general ref check (a ref is a uuid field or a json list). Refused at load until part B: a default, a command or module input, a label copy. A scale past 6 has no column type (`SqlType::sql` stops loudly), so the load's refusal is what keeps Postgres from rounding. Rules read a decimal as a double: exact to about 15 significant digits, so past that (scale 6 with a 10-digit integer part) a comparison at a boundary can be wrong until part B reads it exactly | `a_decimal_field_is_checked_at_load`; mutations `decimal-needs-scale`, `decimal-scale-at-most-6`, `decimal-not-a-ref`, `decimal-scale-only-on-decimal`, `decimal-no-command-input`, `decimal-no-label-copy` | 011, 024 | enforced (tier 1) |
