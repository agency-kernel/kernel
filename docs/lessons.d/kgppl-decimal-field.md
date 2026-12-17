# Findings: kgppl/decimal-field

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Lane KG-PPL, x-decimal-field part A3 (stacked on kgppl/decimal-type; split #118). Test
`a_decimal_is_exact_refused_not_rounded_and_filtered_as_a_number` (server, decimal_field); mutations in
`tests/mutations.d/kgppl-decimal-field.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgppl-dec-3 | A decimal on the records edge could be lost to a JSON float or rounded by its column, and its range was left to the column's CHECK | On the edge a decimal is written as text or a JSON integer (a JSON float is `field.wrong_type`) and read as its canonical text; more decimals than the scale is `field.decimal_scale` and not a decimal `field.decimal_invalid`, on the edge and through a module's Records port alike; `min`/`max` are checked on the digits (`field.too_small` / `field.too_large`) before the column's CHECK. Lists filter (`eq`, `range`) and sort it as a number. The tutoring pack's `engagement.weekly_hours` (scale 1, 0 to 40) | `a_decimal_is_exact_refused_not_rounded_and_filtered_as_a_number`; mutations `decimal-no-float`, `decimal-range-min`, `decimal-range-max`, `decimal-edge-reasons` | 011, 024 | enforced (tier 1) |
