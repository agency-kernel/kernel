# Findings: kn3 (native app)

Rows to fold into [lessons.md](../lessons.md) at merge, same columns.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kn3-1 | kn3/drawer passed `tools/lanes/check.sh` but failed CI on the ported head: the native drawer's 'Close' fallback hit the UI fitness rule H1 (`close` is a programme command). check.sh runs only the Rust, regen, mutation and leak steps, never the s4-checks jobs. | A branch that touches `spikes/s4-ui/**` also runs the s4-checks `check` job's steps (typecheck, schema check, refs, fitness and asset names, compile, assets) before it is posted. | None yet: a candidate s4-ui step in check.sh, left to whoever owns tools/lanes | | proposed |
