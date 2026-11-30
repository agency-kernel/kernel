# Contract v24

- **Status:** frozen by `tools/contract/bump.py` from [contract v23](contract-v23.md) (main's newest), on branch
  `feat/session-feedback`. Numbers follow landing order; on a conflict in `contracts/`, run
  `tools/contract/bump.py --redo`.
- **Frozen files:** `contracts/v24/surface.txt`; `http.json` and `http-modules.json` are v23's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: two reason codes; nothing removed or narrowed.

- Reasons: `session_feedback.occurrence_mismatch` (422), a pupil's feedback whose site, provider or beneficiary is not
  its session's; `session_feedback.session_not_done` (409), feedback written or completed on a session that did not
  take place (any state but `done`).
- The tutoring pack gains the `session_feedback` entity (module reporting) on the generic records edge: four ratings
  (1 to 5), `appreciation` (one of exercises, reading, discussion, presentation, other), an optional
  `message_to_provider` (at most 2000), a draft → complete lifecycle and the pupil's own `complete` command, which
  requires every answer but the message.

## Who must follow

- HTTP clients and the UI: show the two new reasons with their labels. Offer feedback only on a session in `done`,
  to the pupil it is about; a provider or a member of staff sees a pupil's feedback only once it is complete.
