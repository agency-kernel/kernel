# Contract vnext

Frozen by the merge queue from v165 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Manifest: `conflicts.roster` gains `ignore_states` (states of a roster row in which its person takes no slot), and a
  `fields` cascade may name `run_as`. A cascade's target rules that carry `on_set` count only where its command writes
  one of those fields.
- HTTP: `POST /v1/occurrences/{id}/participants` answers `status` too; new
  `POST /v1/occurrences/{id}/participants/remove` (this session only). New reason `occurrence.participant_fixed` (409),
  new key `occurrence.provider_removes_people`.
- Tutoring pack: a participation is `active` or `removed` (`status`, a list filter; `removed_at`), a score row carries
  `removed_at`, and a submitted section goes back to draft when someone is taken off its session or put back.
- Manifest: a `through` access attribute gains `ignore_states` (states in which a row puts nobody on the record), and
  the pack's `participants` ignores `removed`: whoever is taken off no longer views or joins the session.

## Who must follow

Nobody. A blueprint that declares none of the new keys loads and checks as before, and requests work as before. A client that lists a session's people to staff or to its provider filters `status=active`: those two readers
see the rows of people taken off as well.
