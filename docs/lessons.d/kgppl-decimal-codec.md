# Findings: kgppl/decimal-codec

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Lane KG-PPL, x-decimal-field part A1 (inbox kgppl #99, plan #105, split #118). Tests: the units in
`crates/kernel/src/db/numeric.rs`; mutations in `tests/mutations.d/kgppl-decimal-codec.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgppl-dec-1 | `Value` had no exact decimal (contract-v1 O6), and Postgres rounds a value with more decimals than a `numeric(p, s)` column holds, in silence, on every writer | `Value::Decimal` is a decimal's canonical text, sent and read in Postgres's binary NUMERIC by a small codec (digits regrouped, never a float, no crate). `db::param_for`, the boundary of every writer (records edge, bulk, automations, a module's Records port), binds only `numeric::canonical(text, scale)`: more decimals than the scale is `field.decimal_scale`, not a plain decimal or too many digits is `field.decimal_invalid`; never rounded | codec units (round trips, the Postgres bytes of 12.50 and 0.0001, canonical or refused) and `every_writer_binds_the_canonical_text_or_is_refused`; mutations `decimal-scale-refused`, `decimal-param-for-canonical`, `decimal-codec-sign` | 011, 024 | enforced (tier 1) |
