# Findings: kgap/slow-tests-split (the two slowest tests become parts)

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-slow-split-1 | Two tests set the floor of a merge-run shard on 1 Jan (orch #803): `read_scopes` `contacts_follow_who_a_role_reads` (176 s there, 110 s locally) and `reports` `an_agency_chooses_who_validates_and_corrects` (172 s, 106 s). Each ran three independent matrices one after the other in one test, and `--partition hash` deals a test whole to one shard. | A test that runs independent parts one after the other becomes one test per part, each with its own world, named `<old name>_<part>`. The old name stays a prefix, so the mutations that filter on it still run every part. | The mutations that filter on the old names are all still caught: the 5 of rpr-6 and 4 of the 17 kppl-scopes ones, one for each part. Longest part: 44.6 s and 69 s locally. | 028 | proposed |
