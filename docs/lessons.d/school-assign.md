| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| school-assign-1 | A rule over the sites of a scope added them all up against the maximum of one relation: 51 open sites were refused, whatever their stage | A relation on a list of the record's own ids has its maximum for each id; test it with more ids than the maximum | `people_come_to_a_site_at_the_stages_the_agency_allows`; mutation `kppl-assign-many-sites` | - | enforced |
| school-assign-2 | A load check looked for a relation's readers by its selected fields and missed `size()` | A check that refuses every use walks the whole expression, and counts what it cannot follow as a use | `a_relation_on_a_list_is_asked_when_a_field_is_set_only`; mutation `kppl-assign-list-size` | - | enforced |
