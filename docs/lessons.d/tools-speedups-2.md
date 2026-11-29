# Findings: tools/speedups-2 (process lane follow-up: pr.sh main ref, lane checks that cannot run, bash 3.2)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| tools-speedups-2-1 | `tools/lanes/pr.sh` still ran the leak check on `origin/main...HEAD` after the other tools moved to `tools/mainref.py`: in a clone whose only remote is the transport repository it failed, or checked against a stale main | Every tool that compares with kernel main takes its ref from `tools/mainref.py`; none spells `origin/main` | `tools/lanes/pr.sh` and `check.sh` call `tools/mainref.py`; the `leak` step with no main ref is a FAIL with exit 2 (`tools/lanes/selftest.sh`) | 028 | enforced |
| tools-speedups-2-2 | Scripts run on a Mac still used what bash 3.2 lacks: `mapfile` in `scripts/mutate.sh`, an empty array expanded under `set -u` in `tools/cloud-test/setup.sh` (`CLOUD_PG_DURABLE=1`) | Scripts that run on a lane's or the orchestrator's machine use bash 3.2 forms: a read loop for `mapfile`, `${a[@]+"${a[@]}"}` for an array that can be empty | `tools/lanes/selftest.sh` refuses associative arrays, `mapfile`/`readarray`, case conversion and a bare `"${a[@]}"` in every `tools/lanes` script (each planted construct caught); `mutate.sh` and `setup.sh` fixed by hand, their scan is a follow-up | 028 | partial |
| tools-speedups-2-3 | `check.sh` replaced the caller's `RUSTFLAGS` with `-D warnings`, dropping flags a lane set on purpose | A check adds its flags to the caller's, never replaces them | `export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-D warnings"` in `tools/lanes/check.sh` | 028 | enforced |
