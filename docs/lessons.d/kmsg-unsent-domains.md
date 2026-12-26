# Findings: kmsg/unsent-domains

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row f-invites-email, part 4.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-unsent-1 | Children may hold an address made for them with no mailbox behind it, and a message there would bounce or reach the wrong person | An address in a domain of `messaging.unsent_domains`, or below one, is refused with its own reason by the dispatcher, whatever step reaches it | `an_address_in_an_unsent_domain_receives_nothing`, `a_domain_covers_itself_and_what_is_below_it`; mutations kmsg-unsent-refused, kmsg-unsent-boundary | 004 | enforced |
