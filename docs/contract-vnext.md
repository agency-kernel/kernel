# Contract vnext

Frozen by the merge queue from v111 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A pack may declare popups in `packs/<pack>/popups.yaml` (`popups/1`, ADR 036): `manifest::popups` holds the
  declaration and `Manifest` gains `popups` (empty without the file). Its limits are config keys: `popups.declared_max`,
  `popups.counts_max` and `popups.condition_max_length`.

## Who must follow

Nobody has to: a pack without `popups.yaml` behaves as before.
