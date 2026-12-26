# Contract vnext

Frozen by the merge queue from v244 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A pair (`engagement`) says whether it was paused by itself: `auto_paused`, read and filtered on. A pair is paused by itself
  where the agency turns it on (`engagement.pause_quiet`, off by default): a remote one whose two people have had no remote
  session for `engagement.quiet_days` and none planned, during a school year and counting from its first day at the earliest. It resumes by itself once one is planned.
- `engagement.pause` also runs on a pair paused by itself, which then stays paused; on one staff paused it is refused with
  `engagement.already_paused` (409), in place of the state refusal.
- New commands `engagement.pause_quiet` and `engagement.resume_quiet`: the platform's own, no person runs them.
- New reasons `engagement.already_paused` and `engagement.paused_by_staff`.

## Who must follow

- Nobody. A screen may tell a pair that paused itself from one staff paused (`auto_paused`).
- An agency that published its own policy set has no rule for `system_pair_quiet`: nothing is paused there until it
  publishes a set that holds the block `pair-quiet` (ADR 021).
