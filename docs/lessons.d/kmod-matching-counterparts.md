# Findings: kmod/matching-counterparts

Same columns as [lessons.md](../lessons.md). Both perspectives of the matching page (ADR 022).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-matching-counterparts-1 | Review rev5 MUST 2: candidates ranked providers for a pupil only; the provider's perspective and the matched/unmatched split were missing | A side declares `find:` (windows that fit a slot, a pool of who can be on that side); one module call lists the side's fitting people with their status, split unmatched/matched; both sides are declared, so both perspectives are the same code | `crates/server/tests/matching.rs` `both_perspectives_split_matched_and_unmatched` | 022 | enforced |
| kmod-matching-counterparts-2 | A people search built from rows the caller cannot see would list hidden pupils or providers | Windows, pool and status are each the caller's typed list; a same-tenant tutor and another tenant find nobody | same test | 022 | enforced |
| kmod-matching-counterparts-3 | A `find:` naming a request field the matcher lacks, a pool constraint reading a request, or a non-uuid party field would fail at run time | `find:` checked at load: request subset, windows constraints compiled against it, pool constraints literal-only, party fields uuid and filterable | `crates/manifest/src/tests.rs` `matcher_holds_refusals_at_load` | 022 | enforced |
| kmod-matching-counterparts-4 | Review rev5 round 1: the bound and `truncated` had no test that could fail, and a full page of the pool (a person may have several records, `individual.actor_id` is not unique) could drop a party while saying nothing | A full page of windows or of the pool answers `truncated`; both are tested at a lowered `matching.candidates_max` | `counterparts_are_bounded_and_say_so`, `a_full_pool_page_says_it_is_cut` | 022 | enforced |
