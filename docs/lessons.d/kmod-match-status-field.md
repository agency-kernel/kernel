# Findings: kmod/match-status

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. A person's matching status as a filterable read-model column (G-PCW-41).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-match-status-field-1 | A matching status on the person list was asked (G-PCW-41) while the matching page already grades providers (`holds::grade`): a second formula would show one tutor as partly matched in the list and fully on the matching page, the ledger's places left (which hidden pairs took too) being read by one and not the other. | A status shown in two places is graded the same way: the read-model `fills` kind mirrors the module's grade (places less held, capped by the ledger's places left, one place with no ledger), each count under the reader's own view, so it never shows more than the counts it reads. | `a_person_reads_their_matching_status_under_their_view`, one fixture row per branch of the module's grade (manager, site-A coordinator: a site-B ledger, a site-A ledger whose place a site-B pair took, an archived ledger, no ledger, a paused pair beside an ended one, more pairs than places), and a fill with no `room` in `a_fill_without_room_reads_the_places_less_the_pairs`; load refusals in `sums_ratios_and_ages_read_only_what_they_may`, a sum of an internal number included; mutations `kmod-match-status.yaml`, one per condition of the grade and of the fill's load check | 022 | enforced |
