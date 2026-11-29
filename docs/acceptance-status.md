# Acceptance status: docs/planning-module.md §6 against main

- **Audited on:** main e2ce38c, branch `feat/acceptance-full` (planning step 15, tests beyond the core cut).
- **How:** every test cited was opened and its assertions checked against each clause of the item, not by name.
  Paths are relative to the repository root; `acceptance_full.rs` is `crates/server/tests/acceptance_full.rs`
  (this branch).
- **Status:** **covered**, **partly** (the clauses not asserted are listed), **missing**, or **gap** (a test is written,
  `#[ignore = "gap: ..."]`, because the product does not do what §6 asks; routed to the owning lane, the product is not
  changed here).
- **Owner:** the orchestrator copies the status column into §6 (this branch does not edit `planning-module.md`).

## Summary

With this branch:

| Status | API (6.1) | Scope probes (6.2) | Playwright (6.3) |
|---|---|---|---|
| Covered | T3a, T4, T5a, T6, T8, T12, T15 | P4, P5, P6, P8 (P8 without a mutation) | E3, E4a (one agency) |
| Partly | T1, T2, T3b, T5b, T9, T10, T13 | P1, P2, P3, P7 | E1a (mocked API), E2 (API only), E5, E6, E7 |
| Missing | T7, T11, T14 | | E1b, E4b, E8 |

On main before this branch: 11 covered, 18 partly, 6 missing (P4 and P6 were partly). This branch adds: T1 (combined scenario), T2 (three pairs at once), P4 (meetings), P6 (a sibling); and three
gap tests (T1/T2 commitment end, T2 clash skipped and reported, T13 occurrence list filter value).

## Gaps found (for the owning lanes)

| Test (acceptance_full.rs) | §6 item | What the product does instead |
|---|---|---|
| `t1_t2_a_series_follows_its_pairs_commitment_end` | T1, T2 | A series cannot name its pair (`POST /v1/series` has no `engagement_id` input, 422) and nothing reads `engagement.commitment_ends_on`: the commitment end neither bounds a series nor extends it on save (extension flow, planning step 7) |
| `t2_an_extension_skips_and_reports_a_clashing_date` | T2 | An extension with one clashing date is refused whole (409 `occurrence.conflict` naming the clash); §6 asks for the free dates to be added and the clash skipped and reported |
| `t13_an_unknown_filter_value_is_refused_on_the_occurrence_list` | T13 | `GET /v1/occurrences?f.status=sleeping` answers 200 with an empty page; the generic records route refuses the same value 422 `filter.not_an_option` (asserted in the same test as the control) |

Contract notes for §6 (the text, not the product): T6 "other scopes 400" and T13 "unknown filter value 400" are 422
in the contract (`command.input_unknown`, `filter.not_an_option`), like every refused input or filter value.

## 6.1 API

| # | Status | Tests | Not asserted / notes |
|---|---|---|---|
| T1 | partly | `slice1.rs::t1_closed_days_are_inherited_and_the_series_stops_at_its_last_day`, `slice1.rs::edge_3_monthly_on_the_31st_across_the_period_end`, `acceptance_full.rs::t1_a_series_from_the_31st_meets_closed_days_and_stops_at_its_last_day` (from the 31st, a closed day skipped or taken with `allow`, stops at its own last day before the period end, all dates closed → `series.no_occurrence`) | "a provider commitment ending before the period": gap `t1_t2_a_series_follows_its_pairs_commitment_end` |
| T2 | partly | `slice1.rs::t2_extension_adds_only_missing_dates_once`, `slice1.rs::a_refused_extension_changes_nothing`, `acceptance_full.rs::t2_three_series_extended_at_once_add_only_their_missing_dates` (three pairs, six concurrent extensions, one moved and one cancelled, a closed day, replay adds nothing) | "commitment-end saves": gap `t1_t2_...`; "conflicts skipped and reported": gap `t2_an_extension_skips_and_reports_a_clashing_date` |
| T3a | covered | `conflicts.rs::t3a_one_off_adjacent_accepted_overlap_refused`, `conflicts.rs::t3a_series_and_edits`, `conflicts.rs::t6_move_onto_a_taken_slot_is_refused_and_silent` | |
| T3b | partly | `planning_server.rs::a_series_edit_moves_a_joint_session_and_its_children_by_the_move_command`, `joint.rs::children_share_the_room_never_a_person_and_attaching_needs_edit`, `planning_server.rs::a_child_keeps_its_group_slot_and_leaving_the_group_is_checked` | "bulk create": bulk exists for commands only (`/v1/bulk/{entity}/{command}`) |
| T4 | covered | `joint.rs::t4_cancelling_a_joint_session_cancels_its_children_atomically`, `joint.rs::t4_moving_one_child_detaches_it_and_never_touches_its_sibling` | "editing one child never conflicts with its sibling" shown through moves (a child cannot change its times in the group) |
| T5a | covered | `slice1.rs::t5a_cancel_with_declared_inputs_guard_and_dry_run`, `commands.rs::t5a_cancel_tells_each_party_once`, `commands.rs::t5a_a_cancelled_sessions_report_is_frozen` | the report write's 409 is asserted through the kernel `sign` (code `occurrence.cancelled`), not over HTTP |
| T5b | partly | `conflicts.rs::t3a_one_off_adjacent_accepted_overlap_refused` (a cancelled session takes no slot), `joint.rs::t4_cancelling_...` (room freed) | "pairings dropped": no test; "unstarted report dropped": the product keeps the draft frozen (`commands.rs::t5a_a_cancelled_sessions_report_is_frozen`), a design difference to settle in §6 |
| T6 | covered | `commands.rs::t6_provider_move_inputs_guards_access_messages_and_timers`, `commands.rs::t6_move_replay_key_answers_the_first_result_once`, `commands.rs::t6_two_racing_requests_with_one_key_move_once`, `conflicts.rs::t6_move_onto_a_taken_slot_is_refused_and_silent` | "other scopes 400" is 422 `command.input_unknown` |
| T7 | missing | `planning.rs::ending_a_pair_records_how_it_ended` (end kind only) | the cascade on a pair's end is not built (`packs/tutoring/blueprints/engagement.yaml` header: step 8) |
| T8 | covered | `matching.rs::proposals_name_only_candidates_the_caller_may_see`, `matching.rs::concurrent_agreements_cannot_overbook` | |
| T9 | partly | `reports.rs::sections_per_participant_with_score_rows`, `reports.rs::validation_and_correction` | "attendance locked once the report is validated"; "a roster change reopens a submitted report and is refused on a validated one" |
| T10 | partly | `crates/kernel/src/tests/variants.rs::derived::*` (field event, grace, meeting opening), `automations.rs::derive_jobs_follow_the_variant_and_its_declared_instants` | "meeting with only the animator"; a "to launch" state |
| T11 | missing | none | no threshold alert exists |
| T12 | covered | `cut_acceptance.rs::t12_golden_run_then_replaying_every_event_sends_nothing_new`, `event_actor.rs::family_told_of_a_provider_cancel_not_of_a_staff_cancel` | |
| T13 | partly | `crates/kernel/src/tests/integrity.rs::record_rules_hold_for_every_writer`, `records.rs::versions_refuse_stale_and_blind_updates`, `records.rs::typed_filters_combine_and_refuse_what_the_contract_lacks` | end before start not on series; `record.stale` on `learner`, not `occurrence`; unknown filter value on the occurrence list: gap `t13_an_unknown_filter_value_is_refused_on_the_occurrence_list` |
| T14 | missing | none | no field guard limits a one-off in a pair (no such blueprint guard; no mutation) |
| T15 | covered | `automations.rs::two_instances_fire_each_timer_once`, `automations.rs::crash_mid_run_leaves_nothing_and_runs_once`, `automations.rs::expired_lease_holder_changes_nothing`, `crates/kernel/src/tests/messaging.rs::racing_dispatchers_send_each_row_once` | 12 timers, not 1,000; lease reclaim by forced expiry, not a killed process |

## 6.2 Scope probes

| # | Status | Tests | Mutations | Not asserted / notes |
|---|---|---|---|---|
| P1 | partly | `cut_acceptance.rs::p1_families_reach_only_their_childrens_occurrences` | `cut-p1-parent-children` | "also for occurrences added by an extension" |
| P2 | partly | `conflicts.rs::p2_room_clash_with_another_site_names_nothing` | `conflict-hidden-only-counted` | own-site rooms and groups covered elsewhere (`planning.rs::planning_records_follow_the_role_families`, `joint.rs::t4_*`) without P2 mutations |
| P3 | partly | `planning.rs::remote_coordinators_and_learners_see_their_sessions_only` | `planning-remote-occurrences-mode` | "nor a meeting they neither lead nor manage" |
| P4 | covered (this branch) | `cut_acceptance.rs::p4_providers_act_on_their_own_sessions_only`, `acceptance_full.rs::p4_only_staff_create_a_meeting` | `cut-p4-tutor-own`, `acceptance-p4-meeting-deny-by-default` | |
| P5 | covered | `planning.rs::pair_participants_are_eligible_and_the_referent_changes_by_command` | `pair-referent-eligible`, `staff-memberships-only`, `referent-not-the-same`, `pair-provider-eligible` | |
| P6 | covered (this branch) | `slice1.rs::acting_for_needs_a_relationship_or_delegation`, `acceptance_full.rs::p6_a_child_never_reads_a_siblings_occurrence` | `acting-for-check`, `acceptance-p6-learner-own` | |
| P7 | partly | `reports.rs::row_flags_equal_outcomes_across_the_report_lifecycle`, `crates/kernel/src/tests/row_flags.rs::*` | `row-flag-*` | occurrence flags (move, cancel, attendance, report) for every role on the golden tenants; a mutation changing a command's `from` list |
| P8 | covered | `conflicts.rs::p8_provider_and_beneficiary_clash_hidden_count_and_dry_run` | none cite it (`conflict-hidden-only-counted` guards the same code through P2) | |

## 6.3 Playwright (`spikes/s4-ui/test/`; every live spec runs against one agency)

| # | Status | Specs | Not asserted / notes |
|---|---|---|---|
| E1a | partly | `e2e/session-create.spec.ts` (mocked API) | "the save is refused while it lasts"; a real API |
| E1b | missing | | |
| E2 | partly | `e2e/route-form.spec.ts` (request body only, mocked); API: `slice1.rs::series_edits_keep_cancelled_and_moved_occurrences` | the outcomes in a browser |
| E3 | covered | `live/sessions.spec.ts` "E3: ..." and "E3 in the history: ..." | one agency |
| E4a | covered | `live/sessions.spec.ts` "E4a: ..." | one agency |
| E4b | missing | | |
| E5 | partly | `live/calendar.spec.ts` "E5: ..." | "closed days shown" |
| E6 | partly | `live/sessions.spec.ts` (status filter) | period chips, custom range, provider and beneficiary pickers, current period by default, export rows equal the list total |
| E7 | partly | `live/reports.spec.ts` | attendance with reasons, sections per provider, validation locks attendance |
| E8 | missing | | |
