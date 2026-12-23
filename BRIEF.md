# Brief for the next session

**Goal:** a multi-tenant SaaS platform for service agencies where agencies change fields, screens, workflows,
automations and permission rules through versioned config, without code deploys, and the architecture can't erode.
A first customer's whole app is to be rebuilt as a pack (config and data, no new code) in a separate private repo.

**Where it stands (28 Nov 2026):**
- On main:
  - the kernel: forced RLS with a bound tenant predicate lint, Cedar access with the residual turned into SQL, records
    with a unit of work, rules and an optimistic version check on every writer, the outbox and messaging delivery on
    the lease core, durable automations and jobs (timers, fan-out, pause, shadow), the config registry with reason
    codes, commands as config;
  - the planning module, steps 0–5, 7 and 9–13: planning pack, series and org-unit calendars, lifecycle variants,
    cancel and move as commands, matching with availability and a capacity ledger, reports
    (`docs/planning-module.md`);
  - contract frozen at v1 and now at v6 (`contracts/`, `docs/contract-v*.md`);
  - pilot gates (ADR 027): api, worker and migrate roles, migration ledger, `/livez` and `/readyz`, origin secret,
    PgBouncer transaction pooling, worker drain; OpenTofu modules and a manual, switched-off deploy workflow;
  - fitness checks, licence gate, leak check, mutation checks (nightly, in shards), smoke gate on pull requests, the
    merge queue and a self-hosted runner.
- ADRs 001–028 are in `docs/decisions/`. Spikes S1–S5 and S7–S10 have results in `spikes/*/RESULTS.md`.
- In flight, each on its own branch from main (some paused as work in progress):
  - flow fixes from ADR 028: `approve.sh` finds a Python ≥ 3.11 and an hourly watchdog issue (`ci/queue-watchdog`);
    `tests/mutations.yaml` split into `tests/mutations.d/` (`test/mutations-d`); `tools/regen.sh` regenerates
    generated files (`tools/regen`);
  - planning step 6, bulk commands (`feat/planning-bulk`); step 8, parent/child occurrences
    (`feat/planning-parent-child`); step 14, calendar and dialogs UI (`feat/planning-ui`).
- Open follow-ups: issue #67 (pilot gates).

**How work lands:** AGENTS.md "Flow". Branch from main, one small pull request, the tier's review, then approve it
into the merge queue (`tools/merge-queue/approve.sh <branch>`); never the merge button. Workers push, report and
stop; they never poll.

**Read, in this order, only as far as your task needs:**
1. `AGENTS.md`, then `CLAUDE.md` for commands and gotchas.
2. `docs/architecture.md`, then `docs/decisions/README.md` for the decision list.
3. `docs/guards.md` and `docs/lessons.md` before designing anything.

**Next:**
1. Land the three flow fixes, then planning steps 6, 8 and 14.
2. Step 15, seeded scenarios and acceptance with screenshots: closes the timed cut.
3. Flow fixes still to build (ADR 028): unnumbered `contracts/next/` cut at release, sorted-key i18n, reasons and
   config files, review findings as a PR checklist, a PR size cap and a check that fails when the base is not main.
4. A tenant running on an external pack (one catalog per pack); then build the first customer pack in waves.

**Constraints:**
- This repo stays independent of any employer or customer project: no names, code or data.
- No paid cloud resources without the owner's explicit yes.
