# Findings: kmsg/recipients-1

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row 2 (k-notify-recipients), part 1 of 5.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-notify-recipients-2 | Several sets may name the same person | One row per person and step, and the cap counts people, not mentions | guardians_are_reached_and_nobody_twice; mutation kmsg-recipients-once | 006 | enforced |
| kmsg-notify-recipients-3 | A set has no natural bound | A step over the agency's cap is refused with its reason and reaches nobody; it is never cut, which would leave people out unseen | a_step_over_the_agencys_cap_reaches_nobody; mutation kmsg-recipients-cap | 024 | enforced |
| kmsg-notify-recipients-4 | Being messaged can tell a person what an internal field says | A set reads no internal field; only the Party a step names itself may be in one | manifest `message_recipients_resolve_in_the_pack`; mutation kmsg-recipients-no-internal | 004 | enforced |
