# Contract vnext

Frozen by the merge queue from v293 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- HTTP: a session carries `stage` (filterable), computed: its state, except `to_launch` for a remote tutorial or meeting
  whose call is open and which has not started (a joint session is never to launch: its pupils' sessions are), and
  `closed` once every section of its report is validated, deleted ones left out (or, with no section left, once a report
  is signed). Everyone who reads the session reads it, the pupil and family too. `status` and what depends on it are
  unchanged. It also carries `phase`, which `stage` is made from: read `stage`, since `phase` alone may outlive its
  state (a session cancelled while its call was open).
- HTTP: a participation carries `attendance_state` (filterable), computed from what is stored of that person: `present`,
  `late` or `absent` as recorded, `present` when nothing is recorded and they joined the call, else `expected`; empty for
  someone taken off the session. It does not follow the session's outcome: someone who never came to a remote session is
  still `expected` there, and `occurrence_status` on the same answer says `beneficiary_absent`, `missed` or `cancelled`.
- Manifest: a blueprint may declare `marks`, text fields the derivation writes by rule beside the state; no write sets one
  and no state, guard, lock, record rule or timer reads one. A `rederive` cascade may be `marks_only`: the outcome stays
  as it is. A `rederive` cascade with `on_set` on visible fields may name a target whose commands an agency's setting can
  switch off. Modules that derive an entity with marks declare the job `<entity>.marks`.

## Who must follow

Clients that work these states out from the times, the report and the two kinds of absence may read them instead. A
session whose report was validated before this version keeps showing its outcome until its report changes or it is derived
again. A blueprint without `marks` loads and derives as before.
