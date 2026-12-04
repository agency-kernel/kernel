# Contract vnext

- **Status:** written by `tools/contract/bump.py` on branch `kgrpt/matching-calls` (lane KG-RPT, G50), from main's
  newest version (v44); the merge queue numbers it at landing (`tools/merge-queue/renumber.py`).
- **Frozen files:** `contracts/vnext/surface.txt`; `http.json` and `http-modules.json` are unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Breaking for the two matching routes' request bodies; no route, answer or reason code added or removed.

- `POST /v1/matching/proposals` and `POST /v1/matching/proposals/{id}/accept` declare their `input:` in the route
  registry, as the planning calls do, so a route form or a row action can post them.
- A proposal's body is flat: `matcher` (one of the declared matchers), the matcher's request fields at the top level
  (for `pairing`: `site_id`, `title`, `service_type_id`, `delivery_mode`, `beneficiary_id`, `weekday`,
  `start_minute`, `end_minute`, `starts_on`) and, optionally, `provider_id` (the matcher's `proposal.party`). The
  nested `{ "matcher": ..., "request": { ... } }` form is no longer read.
- With `provider_id`, the proposal is for that provider alone. A provider who is no candidate under the caller's view
  (hidden, unknown, full, or with no window covering the slot) is one answer: 409 `matching.not_a_candidate`, nothing
  saved. Without it, the best candidates are proposed as before.
- An accept's body is `{ "matcher": ... }` and nothing else.
- A field the matcher does not declare, or a required one left out, is refused before anything runs, as the body
  extractor refuses a body (422, plain text naming the body's fields), instead of the earlier 422
  `matching.request_invalid` problem for an unknown field. Wrong values are still `matching.request_invalid`.
- Group drafts (`/v1/matching/group-drafts`, `/confirm`) are unchanged: `{ matcher, request, members[, party] }`.

## Who must follow

- HTTP clients and the UI: post proposals flat, as the declared inputs say; a matching page proposes one pair from a
  route form (with `provider_id`) and accepts from a row action posting `{ "matcher": "pairing" }` to the
  proposal's accept route. Show `matching.not_a_candidate` on the provider input.
- Packs: a matcher's request must not declare a field named `matcher` or named as its `proposal.party`
  (`crates/server/tests/planning_server.rs::matching_inputs_are_the_matchers_request` compares the route's inputs
  with the matcher's request).
