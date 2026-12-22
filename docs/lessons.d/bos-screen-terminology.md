# Lessons from bos-screen-terminology (ADR 030 decision 10)

| Rule | Check | Status |
|---|---|---|
| A text check that must hold on a served page needs a page that shows the text: when the pack's pages hold no such field, patch the test pack (`Manifest::from_sources` with one file changed) rather than test only the pure function. | `crates/server/tests/screens.rs` `with_joint_session` | test |
| A mutation's search line must survive `cargo fmt`: put the protected condition in a one-line helper (`word_ends`) so the entry keeps matching after formatting. | `scripts/mutate.sh --check` | mutation |
