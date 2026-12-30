# Findings: kses/landing-lease (two landers, one at a time)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ll-lease-1 | Landing ran on one named machine; when it stopped, approved work waited for a person | Two landers share a lease in git, moved only from the value that was read. The spare takes it after 30 silent minutes; a lease that cannot be read is never taken; a dry run takes none | `tools/lanes-landing/selftest.py`; mutations `ll-lease-*` | - | enforced |
| ll-lease-2 | The first version took any activity as a sign of life: a first lander that failed every round kept the spare out for good, and a healthy one kept out what only the spare may land. No test ran the command that hands the lease to a run | Only finished work is a sign of life. Before one of two is made to wait, list what only that one does. Test the switch where the program is started, not only the part it switches | `tools/lanes-landing/selftest.py`; mutations `ll-lease-rest`, `ll-lease-rest-waits`, `ll-lease-failed-round`, `ll-lease-failed-gives-back`, `ll-lease-named`, `ll-lease-rest-command`, `ll-lease-own-round`, `ll-lease-rest-run`, `ll-lease-live-run`, `ll-lease-dry-run` | - | enforced |
