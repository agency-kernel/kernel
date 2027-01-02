# Findings: kgap/cache-prune-layout (the cache prune knows cargo 1.100's layout)

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-cache-prune-1 | The build cache's prune (`.github/actions/rust-cache/prune.py`) removed nothing (rev6 #810, 1 Jan). cargo 1.100, the pinned toolchain, writes `target/<profile>/build/<package>/<hash>/` with no `deps/`, and the prune looked for `<name>-<hash>` entries only. Its self-test planted the old layout and stayed green. So every save and restore (5.0 and 4.8 min of the merge run's `test`) carried the workspace's own build: 1.1 of 2.3 GB of `build/` in a local run. | The prune drops `build/<member>/` too, matched by exact package name. A self-test plants the layout that the pinned toolchain writes, not only an older one. | `tools/ci/selftest.py` "prune drops a member's build/<package>/ directory", mutation `ci-prune-new-layout` | 028 | proposed |
