---
name: fix-gap
description: Close a missing platform capability generically - when building a pack, module or domain screen needs something the kernel, manifest or UI blocks cannot express yet (a field type, a filter, a ref label, a guard, a block prop). Use when you hit "the platform can't do X", when a gap is filed in a pack's gaps.md, or when the orchestrator hands you a gap brief.
---

# Fix a platform gap

A gap is fixed for every pack, never for the one that found it. Domain code and names stay out of the platform.

1. **State the class.** One sentence: "packs cannot declare X". Name two different packs or domains that would
   need it; if you cannot, the fix is probably config in the pack, not a platform change.
2. **Contract first.** Write the declared shape before the code: the YAML a pack writes (blueprint, config key with
   min/max, block prop kind) and the public type in `crates/kernel-api` if the kernel exposes it. Validation refuses
   unknown or out-of-range values with a reason code.
3. **Where code goes.**
   - New logic in its feature's module or a new one (`crates/kernel/src/<feature>.rs`,
     `crates/manifest/src/<feature>.rs`, manifest types in `crates/manifest/src/model/<feature>.rs`); `lib.rs` and
     `model.rs` get only wiring (fitness `hotspots` refuses anything else).
   - Effects outside the database go through an adapter trait.
   - Every new route, env var, config key and pack name is declared where the tests look for it.
4. **Checks that can fail.** Tests at fixture size. For anything touching tenancy, access or integrity, a mutation
   per protection (skill `add-mutation`). Add a fitness check when the rule is structural ("no module reads table
   X directly").
5. **ADR.** If the gap changes a decision in `docs/decisions/`, update that ADR in the same branch.
6. **Lessons.** A row in `docs/lessons.d/<branch-slug>.md`: what was missing, the generic rule, the check.
7. Ship with the `ship-branch` skill. The branch is tier 1 if it touches kernel or kernel-api, else tier 2.

Merge `origin/main` at least hourly: gap branches run in parallel and touch the same crates.
