# Findings: kresp/app-build-limit

Same columns as [lessons.md](../lessons.md). Lane K-RESP, G-PCW-58 part 1.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-app-build-limit-1 | The demo tenant's web app build grew to 6 900 page documents and 269 MB, past the 256 MiB start-up guard of `crates/server/src/ui.rs`, so the server served no app and every page answered 404. The guard's comment said the build was small, and nothing measured a real build against it. | A start-up guard sized "far above" a build is sized against a measured build, with the measurement and its date in the comment, and raised before builds reach it. | The existing `load_within` refusal tests (still refuse past the cap); the guard is now 20 000 files and 512 MiB. Part 2 (k-app-texts-once) shrinks the build itself. | none | open |
