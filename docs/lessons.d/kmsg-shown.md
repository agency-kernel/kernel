# Findings: kmsg/names-shown

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row 5 (f-messages-session), the names on sessions and pairs.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-shown-1 | A yes for "the pupil, their guardians and the tutor" would have been built as `read: kernel`, which also shows the names to a substitute, a pair's referent and a coordinator out of the person's scope | A name opened for the people a record names is a `shown_to` label, never `read: kernel`; before a label opens, list every role that views the record and what it reads before and after | kernel a_record_names_its_people_to_each_other_and_to_nobody_else; mutations kmsg-shown-to-named-only, -guardian | 004 | enforced |
| kmsg-shown-2 | Who a name is shown to could follow a masked field | `shown_to` names a person of the record (a field its access map reads as a user) that no reader has masked, and shows a person's display only, within the target's summary | manifest a_lookup_matches_and_shows_no_internal_field; mutations kmsg-shown-internal-key, kmsg-shown-person-key | 004 | enforced |
| kmsg-shown-3 | A coordinator could read anyone's name by putting themself on a session beside them (found in review) | A right that comes from being named on a record needs the role named for it, and is never given to whoever may create the record | kernel naming_oneself_on_a_record_shows_no_name; mutations kmsg-shown-not-to-creators, kmsg-shown-in-role | 004 | enforced |
