# Findings: kses/queue-halves (merge queue: a red batch is halved)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| mq-halves-1 | 29 Dec: after a red batch each approval ran alone, one full set of checks each, so one bad branch of eight held the seven good ones back for hours | A red batch is halved, and a red half again, until its red member runs alone; what landed since clears nobody else, and once the red one is out the rest batch again | `tools/merge-queue/selftest.py` (one red branch of eight: the seven others land); mutations `mq-halves-*`, `mq-select-heals`, `mq-triage-halves` | - | enforced |
