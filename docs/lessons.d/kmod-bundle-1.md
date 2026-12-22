# Findings: kmod/bundle-1

Same columns as [lessons.md](../lessons.md). f-matching part 2: confirm rules (ADR 022).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-bundle-1-1 | A pupil already in a live pair could be accepted into a second one from an older proposal or a group | An accept or a group confirm refuses `matching.already_held` when a party on a fixed-places side holds them all before any write | `crates/server/tests/matching.rs` `a_matched_beneficiary_is_not_matched_twice` (fails without the check, both paths) | 022 | enforced |
| kmod-bundle-1-3 | Review rev1 MUST: counted in the caller's view, the check let the remote coordinator match a pupil a hidden in-person pair already follows | The count is tenant-wide, as the flow principal (view on pairs only, kmod/engagement-system-flow); the refusal names only the side | `a_pupil_matched_out_of_sight_is_not_matched_again`; mutation `already-held-counts-tenant-wide` | 022 | enforced |
| kmod-bundle-1-2 | Two concurrent accepts for the same pupil with two providers both read "free": the pupil has no ledger row to lock | Open: a beneficiary-side ledger (or a unique live-pair index in the pack) would serialise them; today only the provider's places are race-proof. Follow-up row (orchestrator #11, option 2): a partial unique index on live pairs per beneficiary, with a NEXT_ migration | none yet | 022 | open |
