# Contract vnext

Frozen by the merge queue from v293 or later (it numbers it when the branch lands).

## What changed

Additive (k-person-history, part 3):

- `GET /v1/me/activity?limit=`: what the signed-in person did, newest first: `items` of `{ kind, entity, id, at, fields }`.
  `entity` and `id` name the record to open. Kinds: `session_given` (a session of theirs that is over, as its main tutor
  or as a giver on its roster, whoever was absent: `fields.status` says so) and `report_handed_in` (their part of a
  report, submitted or validated; `about` holds its session, `{ entity, id, fields }`, null where they may not see it).
  Theirs alone: it takes no person, and acting for someone is refused (403). `limit` is 1 to
  `activity_feed.entries_max`; there is no paging. An entry shows only while the person may see its record. Of a joint session
  each tutor has the session of their own within it, not the shared one: a joint session without them shows to nobody.
  A field event shows to its main tutor, and to a giver on its roster only if they may see the event otherwise. A session
  handed to a substitute stays its main tutor's: no route names a substitute yet.
- Settings `activity_feed.kinds` (both by default; empty: an empty feed), `activity_feed.entries` (50, when the request
  gives no number) and `activity_feed.entries_max` (100, the platform's).
- Manifest: a blueprint's `feed` (optional): `kind`, `person`, `when`, `at`, `shows` and `about` (`by`, `shows`). Its
  kinds are worded by `feed.<kind>`.
- Sessions filter by `givers` (`exists` on `party_id`: who is on the roster to give it, among the participations the
  reader may see), and a report's sections by `submitted_at`.

## Who must follow

Nobody has to.
