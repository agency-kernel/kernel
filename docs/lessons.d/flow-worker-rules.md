- **flow-worker-rules-1:** a worker that waited on review with scheduled check-ins paid a full context reload per
  check-in and found nothing new each time. Rule: workers never poll (AGENTS.md "Flow"). Check: worker briefs carry
  the rule; the orchestrator restarts a worker on the result.
- **flow-worker-rules-2:** a red nightly was noticed only when a later branch hit the same failure. Rule: a red
  nightly goes first in the next worker brief (AGENTS.md "Flow"). Check: the `nightly-red` issue is opened by
  `nightly.yml` and read when a brief is written.
