| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kconn-list-export-columns-1 | The CSV export knew the stored fields only, so 21 of 30 lists (names, schools, counts) answered `field.unknown`; every export test asked for stored fields | A list route and its export take the same columns: a new kind of computed column is added to `Blueprint::read_labels`, which both read | `records.rs` `every_computed_column_can_be_exported` | 004 | enforced |
