# Contract vnext

Frozen by the merge queue from v73 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `LookupDecl` gains `read` (`caller`, the default, or `kernel`), with the new enum `LookupRead` (G-PCB-15). A lookup
  declared `read: kernel` shows the target's display to whoever reads the row, even where they may not read the
  target. It is refused at load when it names a `field`, or when a field of the target's display is not in the
  target's `access.summary`.
- The tutoring pack's `participation.party_label` is declared `read: kernel`, so a session's provider reads the name
  of each participant of the sessions they deliver.

## Who must follow

Nobody. The field is optional and defaults to the previous behaviour (`caller`). A pack that wants names shown with
the row declares `read: kernel` on that lookup.
