# Contract vnext

Frozen by the merge queue from v256 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A command's `requires_when` rule may name a condition in `only_if`, over the record and its related records: the rule
  asks only while it holds, and also when it cannot be told. The row's `_can` flag follows.

## Who must follow

A pack that declares none of these keys loads and answers as before. No route changes shape.
