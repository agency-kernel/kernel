# Contract vnext

Frozen by the merge queue from v62 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `manifest::FieldType` gains `Decimal` (`type: decimal` in a blueprint, a `numeric(18, scale)` column) and
  `manifest::FieldRules` gains `scale` (0 to 6, required on a decimal, refused elsewhere; `min` and `max` apply to a
  decimal too, in whole units). x-decimal-field part A2, on v61's `Value::Decimal`.

## Who must follow

- Code that matches every `FieldType` arm adds the decimal one.
- A rule (CEL) reads a decimal as a double until part B: exact to about 15 significant digits, so past that (scale 6
  with a 10-digit integer part) a comparison at a boundary can be wrong. Packs need nothing until they declare a
  decimal field.
