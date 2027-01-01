# Rules for everyone working in this repo (people and agents)

## Findings become rules

This applies to every piece of work: kernel, modules, packs, UI, spikes, tooling, reviews.

Before designing or building a feature, read docs/guards.md: these are problems a platform like ours already had.

1. **Fix generically.** When something is missing or wrong, fix the class of problem, not the one case: a block,
   a primitive, a typed prop kind, a kernel feature, a field type, a validation, a lint. Code specific to one
   module, entity, role or tenant is allowed only with a written reason, and it is listed as debt in the
   module's README.
2. **No hard-coding of what config owns.** Entity, role, site, column, status and label names, limits and
   thresholds come from blueprints, config and i18n, never from kernel, renderer or adapter code.
3. **Every fix has a check that fails without it** (test, lint, fitness test, schema). Findings come from reviews,
   from tests, from implementation surprises and from production. A lesson in `docs/lessons.d/` is optional: write
   one only when the same problem hit twice.
4. **Checks must be able to fail.** A security or correctness test that would pass with the protection removed
   does not count: use a mutation check or an independent oracle.
5. **Review before merge.** Every branch gets an independent review (the reviewer gets the goal and the diff,
   not the author's reasoning). Confirmed findings are fixed under rules 1–4 before merge.
6. **Rebuild behaviour, not structure.** Packs and modules are modelled from the domain, never from an existing
   app's code layout: guard GK9 in [docs/guards.md](docs/guards.md) says what that excludes and how it is checked.

## Review tiers (how high the bar is)

| Tier | Scope | Bar |
|---|---|---|
| 1 Core | Tenancy, access, identity, messaging send rules, money, data integrity: kernel, outbox, migrations, access translators, token handling | Self-review, independent review (max 2 rounds; later rounds only for regressions), a mutation check per protection, scale run when performance is claimed |
| 2 Features | Modules, packs, config, UI blocks and screens built on the kernel | Self-review, one independent review round (cheaper model allowed), generic checks must pass (scope probes, UI security oracle, fitness, licence); no hand-written mutation checks, no scale runs. A fix after that round merges without a second review when CI is green on the reviewed head and the fix ships with a test that fails without it (before/after output shown; "Working fast", tier-2 fix checks) |
| 3 Docs and prototypes | Design notes, research, tooling, spikes not merged into kernel code | Self-review plus leak check; merge directly unless it changes an ADR (then tier 2) |

A branch touching any tier-1 path is tier 1. When in doubt, the higher tier applies. Automated checks run on every
tier; only the manual work changes.

## Flow ([ADR 028](docs/decisions/028-flow-v2.md))

- **Land through the queue only.** Approve with `tools/merge-queue/approve.sh <branch>` after the review; the queue
  tests the merge with current main and pushes it. Never use the merge button, `gh pr merge` or a push to main.
- **No stacked branches.** Branch from main. A big feature lands as small pull requests behind a switch.
- **At most 4 pull requests in flight.** Start new work only when one of yours merges.
- **One review round for every pull request.** A second round only for core changes (tenancy, access, identity,
  money). New findings in a later round go to a follow-up pull request.
- **Numbers are the queue's (lane P1).** A branch never picks a migration number or a contract version: it adds
  `crates/kernel/migrations/NEXT_<name>.sql` and, for a contract change, `contracts/vnext/` with
  `docs/contract-vnext.md` (`tools/contract/bump.py`). The merge queue numbers them in the merge it tests and lands
  (main's newest + 1, in landing order: `tools/merge-queue/renumber.py`), so no branch rebases to renumber. A
  numbered migration a branch adds, a stale placeholder (already landed) or a contract file both main and the branch
  changed is refused (`unnumbered`). Never
  edit a frozen version or a landed migration.
- **Mutation entries only for tier-1 walls** (tenancy, access, identity, messaging send rules, money), never for
  tooling or process scripts. They live in `tests/mutations.d/<area>.yaml`, one file per area (README there); a
  branch never edits another area's file.
- **Done means merged, or escalated with a reason.** At most 2 queue retries (red, conflict, stale), then escalate.
- **Workers never poll.** No scheduled check-ins, no wake-up loops, no waiting turns on CI or review. Push, report
  what is waiting on what, and stop; the orchestrator restarts you on the result. The session ends when its pull
  request is merged or escalated.
- **Lanes report through PR comments**, not session messages.
- **A red nightly goes first.** While a `nightly-red` issue is open, the next worker brief starts with it: fix the
  cause on its own branch before new feature work, or name who owns it. No separate job watches it.
- **Shared files: one file per branch.** A new rules block goes in its own file,
  `packs/<pack>/access/policies.d/<entity or feature>.cedar` (loaded after `policies.cedar` in file-name order,
  `join_policies` in crates/manifest/src/lib.rs), never appended to `policies.cedar`; change a block where it lives.
  Likewise a new automation, message template, reason code or set of labels goes in `automations.d/`, `messaging.d/`,
  `core/reasons.d/` or `i18n/<lang>/`, one file per branch, an automation's lock line beside it in
  `automations.d/<name>.lock` (packs/README.md). Lessons (optional)
  go in `docs/lessons.d/<branch-slug>.md`; never hand-edit a
  generated file, regenerate it: `tools/regen.sh` runs every generator listed in `tools/regen/generated.toml`, and
  `tools/regen.sh --check` (a CI step) fails when a committed generated file differs from what they write.
- **Schema changes.** Change the blueprint, run `tools/regen.sh`; when it says `schema changed: add
  migrations/NEXT_<name>.sql`, add that placeholder migration (reaching own-schema placements), regen again;
  `cargo test -p kernel migration_schema` is the hard stop: the queue runs it, pull request CI does not, so run it
  locally (docs/deploy.md "Schema changes").
- **Merge conflicts.** In a generated file (listed in `tools/regen/generated.toml`: pack names, closed values, the
  Cedar schema, golden files, the tenant schema `crates/kernel/generated/tenant_tables.sql`, lockfiles): take main's
  side, run `tools/regen.sh`, commit what it writes; never merge one by hand (the tenant schema holds the RLS
  policies: its diff is still reviewed at tier 1). In `contracts/`: `tools/contract/bump.py --redo`; a branch's own `contracts/vnext/` never needs a refresh onto a
  newer main: its pull request CI and the queue both test the numbered merge (`queue.py pr-build`, renumber.py). Migrations are
  all hand-written and frozen once landed, 0002 included: a schema change is a new `NEXT_<name>.sql`, numbered by
  the queue. In a
  migration, `crates/server/routes.yaml`, `crates/fitness/allow.yaml` or a Cedar policy: resolve by hand and get it
  reviewed. No `.gitattributes` merge driver for any of these: they must conflict loudly.

## Working fast (process)

**Flow first.** Every plan, brief and task is designed for flow: cut waiting, not care. Before starting, ask:
- What will this wait on? A runner, a review, another branch, an answer.
- Can that wait be removed, or run in parallel?
- What is the smallest piece that can merge on its own?

The quality bar stays: the review tiers, checks that can fail, and fixing findings generically. Speed comes from
less queueing, smaller batches, generated work and parallel lanes, never from skipping a check.

**Speed-ups first.** A fix that removes waiting, repeated manual work or a recurring failure for everyone comes
before the next feature step: a stuck queue, a slow or flaky check, a step done by hand twice, a conflict that will
come back. An hour that saves a day wins.
- At every hand-off, name what made you wait or redo work, and the one change that would stop it for good.
- The second time a problem hits, make the permanent fix (a tool, an early-failing check, a rule) and write a lesson.
- Small: do it now. Bigger: its own small pull request at the top of the queue, with its cost, what it saves and
  whom it unblocks.
- Speed never comes from skipping a check.
- Status reports name what is waiting, on what, and the ETA.

- **Self-review before hand-off.** Before reporting a branch as done, review your own diff against AGENTS.md,
  docs/guards.md and docs/lessons.md as an independent reviewer would: tenant/scope leaks, fail-open paths, checks
  that pass by construction, hard-coded names or limits, claims without tests. Fix what you find first.
- **Findings go in your own file.** Lesson rows are optional (only when the same problem hit twice); new lesson and
  guard rows go in `docs/lessons.d/<branch-slug>.md` (same table columns), not in the shared tables; they are folded into `docs/lessons.md` and `docs/guards.md` at merge. Editing a
  shared row (status `planned` → `enforced`) is fine; adding rows there is not. IDs: use your branch slug as a prefix
  (e.g. `msg-1`) until the fold assigns final numbers.
- **Stay close to main.** Merge origin/main right before hand-off. Never force-push.
- **One writer at a time per area.** `crates/mod-occurrences` and `packs/tutoring` each have a single writer; other
  branches that need a change there wait for it or hand the change to that writer. The orchestrator sets the merge order.
- **Before push, the lock files are fresh:** `scripts/locks.sh` checks every `Cargo.lock` in the repo with `--locked`
  (the spikes have their own and path-depend on kernel crates, so a new kernel dependency changes them too);
  `scripts/locks.sh refresh` updates them. Commit what it changes.
- **Every fix ships with a test that fails without it.** Self-review each fix against the bug classes in
  docs/guards.md and docs/lessons.md before hand-off.
- **Mutation runs use `scripts/mutate.sh --changed origin/main --jobs 2`:** only the entries whose wall file the branch
  changed, two at a time (see [docs/runner.md](docs/runner.md)).
- **Tier-2 fix checks.** Once the one review round has passed, a fix to its findings merges when CI is green and the
  author shows the new test failing without the fix and passing with it (both outputs in the hand-off). No reviewer
  re-check. Tier 1 keeps its round-2 review.
- **Test sizes.** Three levels, pick the smallest that answers the question:
  - Branch tests: fixtures only, seconds.
  - Scale smoke (tier-1 kernel or query changes): about 1 M rows and 200 k requests, under 5 minutes, on the existing
    dataset.
  - Full scale (20 M rows, 10 M requests): only for a release, or when a tier-1 change claims performance or
    isolation under pooling. Run it in the background with a time cap.

  Build big datasets once and reuse them; never re-seed per branch.
- **Heavy jobs:** on the shared runner through `~/ap-slot` (4 slots) with the shared compile cache; prefer a cloud
  session for long independent work.

## Hygiene

- No secrets, no local absolute paths, and no names of real customers or of other companies' products in files.
- Decisions go in `docs/decisions/` (ADRs). A change that contradicts an ADR updates the ADR in the same branch.
- No new ADRs for process changes; ADRs are for product and architecture.
- Heavy jobs (builds, databases, browser tests) run on the shared runner, each holding one of its four job slots
  ([docs/runner.md](docs/runner.md)).
