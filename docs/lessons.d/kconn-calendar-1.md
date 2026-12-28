# Findings: kconn/calendar-1

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row f-calendar-sync.

| Id | Finding | Rule | Check | Source | Status |
|---|---|---|---|---|---|
| cal-1 | One person taking back their yes at the provider looks like a refused key, and would have marked the connection of the whole agency as failing | A failure says whose it is before anything is reported: the agency's account, one person, or one entry | `a_failure_is_the_agencys_or_the_persons`; mutation `calendar-one-persons-trouble` | ADR 049 | enforced |
| cal-2 | A kind of session added to the pack later would have been left out of calendars in silence | A closed list that follows another list is complete or refused | `a_calendar_file_that_does_not_fit_the_pack_is_refused`; mutation `calendar-kind-decided` | ADR 049 | enforced |
| cal-3 | `calendar.yaml` accepted a reason for an absence as the title, a colleague who booked as a participant, and forgot that a cancelled session can be archived, which would have brought it back | A pack file that lets data out names only what the blueprint already says it is: its display, its overlap rule's times, rooms and idle states, its participants, its roster | `a_calendar_file_that_does_not_fit_the_pack_is_refused`; mutations `calendar-off-again`, `calendar-only-participants`, `calendar-title-shown` | pre-review | enforced |
| cal-4 | The fake ports of the gate's test named one provider and always had a key, so six rules of the gate could go with every test green | A fake port can say everything the real one can: another provider, no key, which version was reported | `an_entry_goes_to_the_provider_the_agency_connected`; mutations `calendar-its-provider`, `calendar-no-key`, `calendar-removal-failed` | pre-review | enforced |
| cal-5 | The place could be a person, because the overlap rule guards people too, and the kind any required choice, a reason for an absence with it; the test saw neither, as no such field has those shapes today | A refusal is tested where the thing refused has every other quality asked for, not where it fails for another reason | `a_calendar_file_never_names_a_person_or_a_reason`; mutations `calendar-place-no-person`, `calendar-kind-no-reason` | review | enforced |
