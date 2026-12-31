# Findings: a pupil whose name exists at the site (k-tutor-creates-pupil, part 3)

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| same-name-1 | A tutor who added a pupil the site already had, whom they do not see, gave the pupil a second record | An answer that depends on a record the caller does not read is an owner decision, written in an ADR with its bounds: here the site alone, the code alone, and asked once the write is allowed | `a_tutor_brings_in_a_pupil_met_at_their_session`; mutations `kppl-same-name-*` | 006 | enforced |
| same-name-2 | Where surnames are kept short, a pupil stored whole before the setting was not found, because only the short name was looked for | A check of a value that a setting may shorten on its way in looks for it as typed and as stored | `a_tutor_brings_in_a_pupil_met_at_their_session`; mutations `kppl-same-name-typed`, `kppl-same-name-stored` | 006 | enforced |
