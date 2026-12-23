# Contract vnext

Frozen by the merge queue from v106 or later (it numbers it when the branch lands). Changed: `surface.txt`,
`http.json`.

## What changed

- The kernel applies a blueprint's `shorten` (declared since v106), and the tutoring pack declares it for pupils'
  surnames. It cuts the text on every create and update, imports and previews included. Only a new text is cut: a write
  that changes the mode, or that makes the record one the rule applies to (a tutor becoming a pupil), leaves the stored
  text until the next one is written.
- `GET /v1/meta/{entity}`: each field gains `shorten`: null, or `{ when, by, by_default, values, letters, mixed, with }`
  with the tenant's values while the rule is on. `by_default` is the value a create that leaves `by` out gets (null:
  none), so a form can say what is kept before a mode is chosen.
- One more refusal code, 422: `individual.mode_required` (`field`).
- Three config keys: `person.surname_short_modes` (no mode by default), `person.surname_letters`,
  `person.surname_mixed`.

## Who must follow

Nobody while a tenant lists no mode: every write and answer is as before. Once it lists one, a client that sends a
whole surname gets the short one back in the answer, and a pupil without a delivery mode is refused; a form may read
`shorten` to say so beforehand.
