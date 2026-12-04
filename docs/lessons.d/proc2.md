# Findings: proc2/sandbox-image

Rows to fold into [lessons.md](../lessons.md) at merge, same columns.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| proc2-1 | `regen.sh --check` let each generator rewrite its outputs with the same bytes, so `migrations.lock`, the Cedar schema and the manifest golden files got a new mtime on every run, and cargo recompiled manifest, kernel and server in the two test steps after it: about 115 s of every lane check.sh, hidden in the cold build until a prebuilt target/ made it the largest compile left (measured 3 Dec). | A tool that may rewrite a build input with unchanged content puts the file's original mtime back; cargo rebuilds on mtime, never on content. | `tools/regen/selftest.py` F5: check and write mode, plain and authoritative, an unchanged output keeps its mtime and a changed one gets a new one (four cases fail without `keep_times`) | | enforced |
| proc2-2 | A prebuilt target/ only serves the checkout path it was built at: build scripts record absolute OUT_DIR paths, and the 29 Nov shared compile cache leaked one lane folder's paths into another's builds. | One prebuilt sandbox per checkout path, built at that exact path; restore refuses a pack whose recorded path differs and falls back to a cold build. | `tools/cloud-test/selftest.sh` (check.sh selftests, sandbox.yml): a pack whose path differs is refused and nothing is extracted; also a corrupt part, an unreachable nightly commit (nothing aged) and the ageing of changed and untracked files' directories | | enforced |
