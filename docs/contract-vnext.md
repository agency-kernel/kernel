# Contract vnext

Frozen by the merge queue from v195 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## Lookups

- New route `POST /v1/lookups/{kind}` (`address`, `town`), body `{text}`: `{state, items}`, `state` one of `ok`, `off`,
  `short`, `long`, `failed`. Off until the agency sets `lookup.address_enabled`. Own rate class `lookup` (429 as for
  the others), per person and per agency.
- Manifest and metadata: `source.connector` on a free text field, with an editable `fill` only.
- Kernel entity `Lookup` for policies; settings `lookup.*` and `edge.*lookup*`; environment `AP_LOOKUP`.
- Follows: a deployment that wants suggestions sets `AP_LOOKUP`. Nobody else.
