# Findings: kmsg/invite-link

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row f-invites-email, part 2.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-link-1 | A link opens in the agency the device last used; someone invited has used none, so the app could not tell which agency invited them | A link may name the agency, and show numbers of its record as they are at the send; each argument once, each field visible and never empty | `a_link_names_the_agency_and_shows_the_records_fields`, manifest `a_records_own_address_reaches_its_one_person`; mutations kmsg-link-agency, -args-once, -visible-field, -number, -never-empty, -fields-address | 006 | enforced |
| kmsg-link-2 | The mutation of the link's internal-field check also removed the type check, and its only case was a text field: the check could go and every test stayed green (review of invite-link) | A mutation removes one check, and its case passes every other check | manifest `a_records_own_address_reaches_its_one_person` (an internal number, one that may be empty); mutations kmsg-link-visible-field, -never-empty | 004 | enforced |
