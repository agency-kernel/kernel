# Contract vnext

Frozen by the merge queue from v92 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Manifest: `source.fill` (`pick`, `join`, `split`, `map`/`else`), checked at load. Declared and checked only: the kernel
  does not write the copies yet.
- Follows: nobody, no field of a shipped pack declares a fill.
