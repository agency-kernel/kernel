# Contract vnext

Frozen by the merge queue from v243 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A tutoring session that becomes `done` opens one `session_feedback` in `draft` for its pupil, on the form of
  `feedback.form`, shortly after (a job of its own). It is empty: every answer is null.
- `POST /v1/records/session_feedback` by the pupil for such a session now answers 409 `record.duplicate`: before, it
  created the feedback.
- New setting `feedback.opens_for` (`in_person`, `remote`; both by default). An empty list opens none, as before.
- New permit `system-timer-feedback` in the pack's policies: `system_timer` creates a `SessionFeedback`.
- Manifest: `on_enter` takes `effect: record.open` with `opens`, and `setting`; jobs of kind `<entity>.starts.<entity>`.

## Who must follow

- A screen or an app where a pupil fills in a feedback: read the pupil's `session_feedback` of the session first and
  open the draft found; post only when there is none.
- An agency that writes its own policies: add the permit `system-timer-feedback`, or empty `feedback.opens_for`.
  Without either its sessions settle as before, no feedback opens, and each job is refused with `access.forbidden`.
