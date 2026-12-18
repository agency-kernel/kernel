# Contract vnext

Frozen by the merge queue from v63 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

The blueprint read model (manifest surface) gains three column kinds that read as counts (G-PCA2-1):

- `counts[].sum: { minutes_between: [from, to] }`: the count sums whole minutes between two timestamp fields of the
  counted rows instead of counting them (0 when none).
- `read_model.ratios: [{ name, of, over, label }]`: a whole percent of two plain counts of the same blueprint, null
  when `over` is 0.
- `read_model.ages: [{ name, of, unit: months, label }]`: whole months from a date field of the record to the
  tenant's today, null when the field is.

Each reads under the reader's own view like a count, sorts and filters like one (int), and appears in
`GET /v1/meta/{entity}` `read_model` with `kind: ratio` or `kind: age`. Additive: existing blueprints load unchanged.

## Who must follow

Nobody must: packs may declare the new kinds. Clients that switch on `read_model[].kind` should treat `ratio` and
`age` as ints (the UI compiler reads them as readable columns).
