# Contract vnext

Frozen by the merge queue from v77 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

The blueprint read model (manifest surface) gains a distinct count (G-PCB-19):

- `counts[].distinct: { of, with }`: instead of the number of counted rows, the number of distinct values of `of` (a
  uuid field of the counted rows) together with the values of `with` (uuid fields of the record itself), each value
  once, nulls left out. The rows stay under the reader's own view; the record's own fields count for whoever reads
  it. Refused at load on a count with `through` or `sum`, or naming a field that is no uuid or is internal.

The tutoring pack's occurrence gains `expected_count`: its provider, its beneficiary and every party of its
participations, each once (a planned one-to-one session reads 2 where `head_count` reads 0). It reads, sorts and
filters like a count (int) and appears in `GET /v1/meta/occurrence` `read_model` with `kind: count`. Additive:
existing blueprints load unchanged.

## Who must follow

Nobody must: packs may declare distinct counts; lists may show `expected_count` next to `head_count`.
