# Contract vnext

Frozen by the merge queue from v152 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- An effect of a derived state (`on_enter`) may name `listed: { key, value }`: it runs only while that
  setting's list holds the value.

## Who must follow

A pack that declares none of these keys loads and answers as before. No route changes shape.
