# Contract vnext

Frozen by the merge queue from v178 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A pupil's feedback gains `form` (`full` or `short`, the setting `feedback.form` when it was started; null: full). The
  server sets it; a create that sends it is refused.
- The short form asks nothing to be completed. New codes: `session_feedback.not_offered` (409; it is for lessons by
  video), `session_feedback.not_on_form` (409; an answer of the full form), `session_feedback.message_too_long` (422;
  over 500 characters).

## Who must follow

The pupil's feedback screen: show the short form where `form` is `short`. With the default setting nothing changes.
