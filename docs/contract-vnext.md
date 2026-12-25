# Contract vnext

Frozen by the merge queue from v209 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Staff in scope correct a complete feedback with the command `correct`: its answers and the message, the row's version,
  and `inputs.reason` (`mistake`, `unsuitable` or `other`, the last with `inputs.detail`), which the history keeps.
  Never the pupil, a guardian of the pupil or the tutor it is about, whatever other role they hold or whoever they act
  for.
  New codes: `session_feedback.staff_corrects` and `session_feedback.own_session` (409),
  `session_feedback.answer_needed` (422). A plain update of a complete feedback stays `field.locked`.
- A blueprint's lock may name the commands it lets through (`LockDecl.except`).

## Who must follow

The staff screen of a feedback: offer `correct` where the row's `_can.correct` is true. Nothing else changes.
