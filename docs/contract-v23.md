# Contract v23

Frozen by `tools/contract/bump.py` from v22. Changed: `surface.txt`.

## What changed

Two new reason codes (422) for the attendance record rules of a participation (demo lane A1, U8):
- `participation.absence_reason_required`: an absence (`absent_excused`, `absent_unexcused`) needs an
  `absence_reason`.
- `participation.reason_without_absence`: an `absence_reason` goes with an absence only.

## Who must follow

- The UI: show these codes' labels where it shows refusals. Participations are read-only on the records edge for now
  (lesson a1-4); these rules hold for every writer.
