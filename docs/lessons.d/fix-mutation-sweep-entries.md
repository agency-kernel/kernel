# fix/mutation-sweep-entries

| # | Rule | Check | ADR | Status |
|---|---|---|---|---|
| fix-mutation-sweep-entries-1 | A refusal test's fixture must be valid in every other respect, so that without the protection the load succeeds. A fixture that is also refused for an unrelated reason makes its mutation "caught" for the wrong reason (the test fails on its needle, not on a missing refusal) | `set-any-subject` in `tests/mutations.d/manifest.yaml`: the test now adds the extra command to its module's list and uses `.expect_err("should be refused")`, so the mutant fails with that message (`scripts/mutate.sh --only set-any-subject`) | | enforced |
| fix-mutation-sweep-entries-2 | A CLI's argument validation runs before anything reads the environment or a running stack; a test of the refusal path must not need the stack | `s9-mutate-exit` in `tests/mutations.d/spike-s9-login.yaml`: `spikes/s9-login/tests/mutate.ts` checks the selection before reading `S9_LOCAL` state, so `tests/mutate-cli.test.ts` passes on a machine with no stack and the mutant (exit code always 0) fails with "a survivor fails the run" | | enforced |
