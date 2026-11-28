# agency-platform

Working name for a multi-tenant SaaS platform for service agencies (tutoring, care, training, field services).
A fixed core is shared by every agency. Each agency's fields, screens, workflows, automations and permission
rules are versioned configuration that the core reads at runtime, so most changes need no code deploy.

Status: a working Rust kernel and server with the planning module mostly built (see [BRIEF.md](BRIEF.md) for
where the work stands and what is next). Product name not chosen.

## Start here

| Who | Read |
|---|---|
| Anyone, new session | [BRIEF.md](BRIEF.md): where the work stands, what to do next |
| Agents and people changing code | [AGENTS.md](AGENTS.md) (rules, review tiers, flow), then [CLAUDE.md](CLAUDE.md) (commands, map, gotchas) |
| How changes land | [ADR 028](docs/decisions/028-flow-v2.md) and [tools/merge-queue/README.md](tools/merge-queue/README.md): every change lands through the repo's own merge queue |

## Layout

| Path | What |
|---|---|
| `crates/` | Kernel, kernel API, manifest loader, HTTP server, adapters, modules (`mod-occurrences`, `mod-matching`, `mod-reports`), fitness checks, testkit ([crates/README.md](crates/README.md)) |
| `packs/` | Configuration packs (`core`, `tutoring`); external packs load from `AP_PACKS_PATH` ([packs/README.md](packs/README.md)) |
| `contracts/` | Versioned public contract snapshots; bump with `tools/contract/bump.py` |
| `spikes/` | Measured experiments, each with a `RESULTS.md` |
| `infra/`, `deploy/`, `Dockerfile` | OpenTofu modules and roots, container entrypoint ([docs/deploy.md](docs/deploy.md)); nothing is applied automatically |
| `tools/`, `scripts/` | Merge queue, contract bump, leak check, licences, cloud test setup, mutation runner |
| `.github/workflows/` | PR gate, merge queue, nightly (database suite, sharded mutations), pack and infra checks |

## Docs

| File | What it is |
|---|---|
| [docs/architecture.md](docs/architecture.md), [docs/architecture.html](docs/architecture.html) | The architecture, in text and as an illustrated page |
| [docs/decisions/](docs/decisions/) | Decision records 001–028 |
| [docs/planning-module.md](docs/planning-module.md) | The planning module: steps, estimates, what each step proves |
| [docs/domain-model.md](docs/domain-model.md), [docs/foundations.md](docs/foundations.md) | Universal service-agency model; anti-hard-coding rules |
| [docs/guards.md](docs/guards.md), [docs/lessons.md](docs/lessons.md) | Known problems and the checks that stop them; new rows go in `docs/lessons.d/` |
| [docs/contract-v1.md](docs/contract-v1.md) … | What each contract version added |
| [docs/topology.md](docs/topology.md), [docs/deploy.md](docs/deploy.md) | Production topology, cost by stage, how to deploy |
| [docs/runner.md](docs/runner.md) | The self-hosted CI runner |
| [docs/spikes.md](docs/spikes.md) | Spikes and their success criteria |
