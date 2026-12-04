# Findings: proc2/shard-bin-fix

Rows to fold into [lessons.md](../lessons.md) at merge, same columns.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| proc2-sb-1 | The sharded queue run let nextest extract each archive to a temporary directory. Tests that start the server use `env!("CARGO_BIN_EXE_server")`, a path fixed at compile time, so on a shard runner (a clean checkout, no `target/`) every `server::startup` and `server::roles` test failed in about 5 ms, and every landing on main 202229a was blocked. It passed when measured locally because the build's `target/` was still at that path. | A test archive is extracted into the checkout, where the build job's `target/` was, and the build job runs the binary-starting tests in shard mode, with its own `target/` moved aside, before the shards start. A measurement of a "clean" run must not have the build's outputs in place. | `tools/ci/selftest.py` "tests in shards": run extracts into the checkout; smoke runs `binary(startup)` with no `target/` and puts it back; ci.yml `test` runs smoke. Mutations `ci-nextest-extract-into-checkout`, `ci-nextest-smoke-wired` | 028 | enforced |
