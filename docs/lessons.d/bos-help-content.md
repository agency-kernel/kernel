# Lessons of bos/help-content

| Rule | Check | Status |
|---|---|---|
| A wall in front of `Kernel::open` that repeats one inside it (a user actor under a non-user cause is already refused by `Kernel::principal`) proves nothing: its mutation survives. Put the mutation on the wall that is the only one (here the pack's no-system forbid), and drop the repeat. | `bos-help-no-system-principal` in `tests/mutations.d/bos.yaml` | mutation |
