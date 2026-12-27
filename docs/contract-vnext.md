# Contract vnext

Frozen by the merge queue from v278 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `kernel_api::Settings::setting_for_record(ctx, key, entity, id)`: the value of a key for one record the caller
  reads. The kernel takes the targets from the record (`mode`, `programme` and `kind` from the field the vocabulary
  names, else the record's access attribute of that name, and the unit it sits in) and the audience from the
  principal, never from the caller. A dimension the record does not give is absent, one it gives a value that maps
  to no target makes a key that lists it fail with `config.target_missing`, and a record the caller may not read is
  not found. The default reads with no targets, so a key that takes groups is refused (`config.target_missing`) by
  an implementation that does not resolve records.

## Who must follow

No existing request or answer changes shape. A module that reads a key that takes groups for a record uses `setting_for_record`; no key of the built-in packs lists `targets:` yet, so no read changes today.
