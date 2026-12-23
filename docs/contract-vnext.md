# Contract vnext

Frozen by the merge queue from v100 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- New reason codes of the pack upgrade dry run (row bo-packs-versions, `kernel::pack_upgrade`), each with `level`
  (tenant, unit with `unit`, or unpublished: the open settings draft) where a stored value is concerned:
  `upgrade.key_removed`, `upgrade.not_settable`, `upgrade.now_secret`, `upgrade.out_of_range` (`min`, `max`),
  `upgrade.value_refused` (`cause`), `upgrade.default_changed` (`from`, `to`), `upgrade.targeted_changed`, `upgrade.overlay_stale` (`path`),
  `upgrade.overlay_refused` (`cause`, `params`), and `upgrade.not_an_export`.
- No route: the dry run runs from the `pack-upgrade-dry-run` command on an export; the operator route follows the
  platform door (ADR 029).

## Who must follow

Nobody: new codes only, answered by no route yet.
