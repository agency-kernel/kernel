# Lessons: ksrc/level-school-type

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-lst-1 | A specialty took only levels whose cycle was the word `high`, while the cycle is the agency's own text: an agency with other words could choose none | A rule compares a field with a closed list of values, never words an agency writes itself; a pack rule's test uses an agency's own words for the free text beside it | crates/server/tests/sites.rs `specialties_go_by_level`; mutation class-specialty-levels | 035 | enforced |
