# Findings: kmod/onboarding-sign-entity

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. The signature entity of the commitments (f-onboarding-docs-contract, part 2a).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-onboarding-sign-entity-1 | The first review of the signing branch found that a guardian's or a coordinator's reach over the signatures had no test: with the person or the site taken out of the policy, every suite stayed green, because the tests read the rows as the manager only. | A pack entity's read policy is tested per role on the kernel port, with rows at two sites: each reader sees their own or their site's rows and no other, and the system timer, which the pack lets read most records, sees none. | `each_reader_sees_their_own_or_their_sites_signatures`; mutations `signature-guardian-reads-all`, `signature-tutor-reads-all`, `signature-coordinator-any-site`, `signature-remote-any-site`, `signature-timer-reads` | 050 | enforced |
