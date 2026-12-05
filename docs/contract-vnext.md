# Contract vnext

- **Status:** written by `tools/contract/bump.py` on branch `uifix/occurrence-participants` (lane UIFIX, G57), from
  main's newest version (v47); the merge queue numbers it at landing (`tools/merge-queue/renumber.py`).
- **Frozen files:** `contracts/vnext/surface.txt`; `http.json` and `http-modules.json` are unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: one route and three reason codes; nothing removed or narrowed.

- `POST /v1/occurrences/{id}/participants` (action `edit` on the occurrence, `?dry_run=true` previews), body
  `{ "party_id": uuid, "role": "organiser" | "provider" | "beneficiary" }` (the organiser role and the blueprint's
  participation roles), answers 201 `{ id, occurrence_id, party_id, role }`: one participation of the session, with
  the session's site and provider, written as the caller. A session the caller may not see is 404 whatever the body.
- Reasons: `occurrence.participant_not_a_member` (422: the party is not a member of the agency the caller sees; an
  unknown id, another agency's person and a member of a site the caller does not see alike),
  `occurrence.participant_role` (422: not a participation role), `occurrence.not_open` (409, param `status`: the
  session is past its initial state: started, ended or cancelled). A party already there is the store's refusal.

## Who must follow

Nobody: additive. Clients that add organisers or learners to a session after it was created (session detail,
group and event sessions) post here.
