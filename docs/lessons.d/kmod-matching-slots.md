# Findings: kmod/matching-slots

Same columns as [lessons.md](../lessons.md). The slot check of the matching page (ADR 022).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-matching-slots-1 | The pair (outcome) does not carry the slot, its agreed proposal does; an ended pair keeps its agreed proposal | The slot check selects the party's proposals by the slot constraints, then keeps those whose linked outcome is live (a second typed list, `id in [...]`), so an ended pair frees its slot | `crates/server/tests/matching.rs` `the_slot_check_lists_live_overlapping_slots_the_caller_sees` | 022 | enforced |
| kmod-matching-slots-2 | A slot listed from rows the caller cannot see would reveal another site's pair | Both lists are the caller's own; the remote coordinator, a tutor and another tenant get nothing | same test | 022 | enforced |
| kmod-matching-slots-3 | A slot field the request does not declare, or a constraint reading one the slot check does not take, would fail at run time | `holds.slot` is checked at load: its request a subset of the matcher's, its constraints compiled against that subset | `crates/manifest/src/tests.rs` `matcher_holds_refusals_at_load` | 022 | enforced |
