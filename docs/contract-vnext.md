# Contract vnext

Frozen by the merge queue from v119 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Manifest: a `rederive` cascade gains `on_set` (derive again when one of these fields changes). Derived rules read
  `attendance` on `participations` where the pack holds the field and hides it from no reader.
- Tutoring pack: an in-person tutorial or meeting is settled by its recorded attendance, and again when that changes
  after the end; a field event is done by the clock.
- HTTP: `POST /v1/pairs/{id}/extend` and `POST /v1/pairs/extend` (scheduling module): the pair's series run on to
  `until_on`; the answer lists the sessions added (`items`) and the dates left out (`blocked`: series, start, the
  clash) and the series that stop at their period's end before that day (`stopped`: series, `ends_on`). A pair one of
  whose series would pass `series.max_occurrences` is refused whole. The second takes `ids` and answers one outcome per
  pair (`results`); its preview runs each pair alone, so it does not show two of its pairs taking the same slot. New
  reasons `series.none_for_pair` and `series.too_long`, new key `series.extend_max_pairs`.

## Who must follow

Nobody. A blueprint that declares none of the new keys loads and runs as before, and no route changes shape. A client
that treats a settled session as final reads it again after its attendance changes.
