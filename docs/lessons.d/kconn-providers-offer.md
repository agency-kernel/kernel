# Findings: kconn/providers-offer

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row k-channels-offer.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| providers-offer-1 | Written providers were linked for tests only, and nothing said which of them the owner had approved | The approved names, and every host each may call, are written in one test; another name on offer fails it | `only_simulators_and_approved_providers_are_on_offer` | 037 | enforced |
| providers-offer-2 | A provider was made again for each round, so its connections, and the access tokens of Firebase, were thrown away each time | What a provider keeps lives as long as the process, one of each | the one static of each in `server::providers` | 037 | review |
| providers-offer-3 | Four AI providers put on offer for the connection check were at once asked by the help chat and the session assistant, which share the list; a test tried to reach one, and only the network rules of the machine refused it | A provider on offer is used by every feature of its kind: before it enters the list, read each feature that takes the list | `a_real_provider_is_never_called` | 037 | enforced |
