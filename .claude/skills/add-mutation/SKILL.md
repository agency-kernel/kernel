---
name: add-mutation
description: Prove a protection's test can fail - add an entry to tests/mutations.d/<area>.yaml that removes the protection, run it with scripts/mutate.sh, and confirm the test fails for the right reason. Use for every tier-1 protection (tenancy, access, identity, messaging send rules, money, integrity), when a reviewer says a mutation survived, or when asked to "add a mutation check".
---

# Add a mutation check

A security or correctness test counts only if it fails when the protection is removed (AGENTS.md rule 4).

1. Find the **one line** that is the protection (the predicate, the guard, the refusal). The mutation removes or
   weakens only that.
2. Add an entry to the file of your area, `tests/mutations.d/<area>.yaml` (the area follows the entry's `file`; see
   `tests/mutations.d/README.md`), or start a new file there. Never edit another area's file: that is what keeps
   branches from conflicting (ADR 028). The id must be unique across all files (`scripts/mutate.sh --check`):
   ```yaml
   - id: <short-kebab>            # unique
     rule: <lesson or guard id>   # the rule it proves
     file: crates/.../x.rs
     search: '<exact text, must occur exactly once>'
     replace: '<weakened text>'
     run: cargo test -p <crate> --all-features <test path>
     fails_with: "<assertion text the guarding test prints>"
     needs: [db]                  # only if the test needs Postgres
   ```
   `fails_with` must match the guarding assertion, not a compile error or another test.
3. Run it: `scripts/mutate.sh --only <id>`. It must pass at baseline and fail after the mutation, with
   `fails_with` in the output.
4. **Survived?** The test does not guard the protection. Strengthen the test (an independent oracle, a hostile
   fixture, a concurrency case), never loosen `fails_with`. Log the gap as a lesson row.
5. A refactor that moves the protected line must update `search`: a mutation whose text is gone fails the run.
