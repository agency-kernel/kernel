# Mutation checks (rule S13)

A security test must fail when the protection is removed. Each `*.yaml` file here lists mutations of one area; the
registry is the union of all of them (`tools/mutations/registry.py`), read by `scripts/mutate.sh`, `tools/ci/changes.py`,
the CI self-tests and `crates/fitness/tests/mutations_cited.rs`.

Each mutation is applied in a scratch copy of the repository, its test must pass before (baseline) and fail after, and
the file is restored. `search` must occur exactly once: a mutation whose text no longer exists fails the run, so the
list follows the code. `fails_with` (required) is a regex the failing output must contain: the assertion that guards
the wall, so a compile error, a missing database or another test failing never counts. Output with a build or load
error is refused whatever it contains. `scripts/mutate.sh --check` (pre-commit, CI) also refuses a `fails_with` that a
failing test prints whatever it tests (`left == right`, the `left:` / `right:` value lines, `panicked`, `not ok`,
`AssertionError`, `should be refused`, an `unwrap` panic..., or an alternation with such a branch or with an
alternative that is only an HTTP status such as `POST /v1/x: 409`) and one shared by two entries: give the test's assertion a
message naming the wall and use that (`tools/mutations/fails_with.py`; older entries are listed in
`tools/mutations/fails_with_allow.yaml`, which only shrinks). `needs: [db]` gets a throwaway Postgres (KERNEL_TEST_DB); `ci: false` runs on
the shared runner only (heavy stack).

## One file per area (ADR 028 point 3)

A branch adds its entries to the file of the area it works in, or to a new file; it never edits another area's
file. That way branches in different areas never touch the same file. The area follows the entry's `file`:

| `file` | Registry file |
|---|---|
| `crates/kernel/src/<module>.rs` or `crates/kernel/src/<module>/…` | `kernel-<module>.yaml` |
| `crates/kernel/migrations/…` | `kernel-migrations.yaml` |
| `crates/<crate>/…` (any other crate) | `<crate>.yaml` |
| `packs/<pack>/…` | `pack-<pack>.yaml` |
| `spikes/<spike>/…` | `spike-<spike>.yaml` |
| `tools/<tool>/…` | `tool-<tool>.yaml` |
| `.github/…` | `github.yaml` |

Every file starts with `format: mutations/1` and a non-empty `mutations:` list. Only `*.yaml` files and this README
belong here (anything else fails the load, so no file is silently skipped). An id must be unique across all files:
`scripts/mutate.sh --check` refuses a duplicate and names both files. Entries run in file-name order, then in their
order within the file; the nightly's shards (`scripts/mutate.sh --shard K/N`, `tools/mutations/shards.py`) regroup them
by what they build.
