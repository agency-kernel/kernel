# Contract vnext

Frozen by the merge queue from v61 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `kernel_api::Value` gains `Decimal(String)`: a decimal's canonical text, exactly its column's scale of decimals, no
  exponent (`"12.50"`). Exact: never a float (x-decimal-field, part A1; contract-v1 open point O6).
- Reasons `field.decimal_invalid` (422, `field`) and `field.decimal_scale` (422, `field`, `scale`). Every write of a
  decimal (records, bulk, automations, a module's Records port) is refused with one of them rather than rounded.

## Who must follow

- Code that matches every `Value` arm adds the decimal one (modules: a decimal reads as its text; rules see it as a
  double for comparisons, its stored value stays exact). No pack declares a decimal field yet: that is part A2.
