# Contract vnext

- **Status:** written by `tools/contract/bump.py` on branch `kgses/choices-required-if` (kernel gap lane KG-SES,
  G66), from main's newest version; the merge queue numbers it at landing (`tools/merge-queue/renumber.py`).
- **Frozen files:** `contracts/vnext/surface.txt`; `http.json` and `http-modules.json` are unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: one optional blueprint key and one optional metadata property; nothing removed or narrowed.

- A command input (`InputDecl`) may declare `choices: { setting, dimension, by }` (G66): its list is the value of the
  `text_list` config key `setting`, targeted by `dimension` with the record's `by` field as its value (a session's
  `delivery_mode` as `mode`). The pack sets one list per value with `applies_when`; a tenant value narrows every
  list, never adds; every list stays within the input's `options` (the key's `allowed`). The command refuses a value
  outside the record's list with the existing `field.not_an_option` (422), its `options` param listing that list.
- A `text_list` key's `allowed` now holds each value of a list (it was only read for a text value).
- `GET /v1/meta/{entity}`: each command input gains `choices` (null, or `{ by, lists: { <value>: [options] } }` as the
  caller's tenant holds them).
- The tutoring pack's wiring (a key `occurrence.cancel_reasons` targeted by mode, the cancel reason's `choices`) lands
  with the occurrence blueprint's lane; this version adds the capability only.

## Who must follow

Nobody must: an input without `choices` behaves as before. A client that shows a command's inputs should offer the
list of the record's `by` value (the s4 runtime's `formFieldMeta` does, given the row).
