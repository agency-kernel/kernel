# Contract vnext

Frozen by the merge queue from v120 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Reason `matching.incompatible` (409): an accept whose pair breaks a compatibility rule of the matcher that is on (ADR 022 amendment 4). One code for every rule; it names none. Registry keys `matching.rule.gender` and `matching.rule.level` (bool, on by default) turn the tutoring pack's two rules off.

## Who must follow

Nobody: additions only. A client that shows reasons by code adds the label `reason.matching.incompatible` (en and fr are in the core pack).
