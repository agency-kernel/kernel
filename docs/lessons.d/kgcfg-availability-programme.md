# Findings: availability windows of a programme (lane KG-CFG, G99)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| avprog-1 | A programme's configuration page edits its weekly windows on the grid, but a window named only a party: making the party optional for programme windows could let a window name nobody, and a person-attribute policy (`resource.party == principal`) reads a missing attribute | A window names a party, a programme or both, refused otherwise by a record rule on create (`availability.owner_missing`); a policy reading an optional person attribute tests `resource has party` first; a programme window is read in its site's scope, and only managers add or change one (it says when the programme runs; owner decision, 4 Dec), so a coordinator's write policy excludes `resource has programme` | `server/tests/availability_programme.rs` `a_window_names_a_party_or_a_programme`, `programme_windows_stay_in_their_scope`, `a_programme_keeps_its_windows`, `only_managers_set_a_programmes_windows`; mutations `availability-owner-required`, `availability-programme-manager-only` | 004 | enforced |
