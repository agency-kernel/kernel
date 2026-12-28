# Contract vnext

Frozen by the merge queue from v316 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- HTTP: `POST /v1/occurrences` takes a meeting or a field event without `beneficiary_id`; any other kind is refused
  (`occurrence.beneficiary_required`, 422). `beneficiary_id` of a session is then null wherever a session is read, and
  so is its preview check. A list of sessions filters by `audience` and `theme_id`.
  A session with no pupil has no report.
- Manifest: `create.copy` may name a nullable field of the parent for a required one: a parent without a value gives
  none, and the create is refused for the field.
- HTTP: `POST /v1/series` plans meetings: `kind` (`tutorial`, `meeting`), `meeting_type`, `audience`,
  `max_participants`, `theme_id` and `organisers`, given to every session; a series of meetings names no
  `beneficiary_id` (null when read). `repeat` (`daily`, `weekly`, `monthly`, `yearly`) stands for the plain `rrule`;
  exactly one of the two is given (`series.one_repeat`, 422). An `organiser` of a `roster` is a member the caller sees,
  like one of `organisers`. New key `series.frequencies` (all four by default), new reason
  `series.frequency_not_allowed` (422, `freq`).

## Who must follow

Nobody: new fields, routes and keys; a blueprint that declares none of the new keys loads and checks as before. A client
that reads the `beneficiary_id` of a session or a series takes null for a meeting or an event. An
agency's own policy set that reads `resource.beneficiary` of an `Occurrence` or a `Series` asks
`resource has beneficiary` first, or it no longer validates and the agency is refused everything (no route publishes
such a set today).
