# Contract vnext

Frozen by the merge queue from v63 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Additive: a read-model lookup (`LookupDecl`) takes an optional `field`, the target's field shown in place of its
display (a plain field, never internal or json, refused at load; an instant as RFC 3339 text in UTC). G130.

## Who must follow

Nobody: packs without `field` load and read as before.
