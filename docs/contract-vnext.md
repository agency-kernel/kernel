# Contract vnext

Frozen by the merge queue from v74 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `LabelDecl` gains `read` (`caller`, the default, or `kernel`; the enum `LookupRead` of v74), as `LookupDecl` did in
  v74 (G-PCB-17). A reference label declared `read: kernel` shows the target's display to whoever reads the row, even
  where they may not read the target. It is refused at load when it copies a `field`, or when a field of the target's
  display is not in the target's `access.summary`.
- The tutoring pack's `org_unit` gains `access.summary: [name]`, and `engagement.site_label` is declared
  `read: kernel`, so a tutor reads the school of the pairs they deliver.

## Who must follow

Nobody. The field is optional and defaults to the previous behaviour (`caller`). A pack that wants a reference's name
shown with the row declares `read: kernel` on that label.
