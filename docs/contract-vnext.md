# Contract vnext

Frozen by the merge queue from v214 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `manifest::KeyDecl` gains `safety: Option<Safety>` (`lower` or `higher`, `int` keys only), and the new enum
  `manifest::Safety` with `stricter(a, b)` (ADR 011 amendment of 26 Dec, row k-config-groups). Reads do not use
  it yet.

## Who must follow

- A pack registry may write `safety:` on an `int` key; on any other type, the pack is refused at load. A key with
  the `org_unit` scope that also lists `org_unit` in `targets:` is refused at load too. No key of the built-in packs
  does either yet.
