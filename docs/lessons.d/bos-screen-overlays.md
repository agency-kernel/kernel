# Lessons from bos-screen-overlays (ADR 030)

| Rule | Check | Status |
|---|---|---|
| The kernel catalogue is keyed by table (`learners`), a page or blueprint by entity (`learner`): map through `Manifest::blueprint(..).table` before `exposed`. | `crates/server/tests/screen_overlays.rs` reads a real page through `/v1/screens/{entity}` | test |
| A new kernel limit is a declared config key with min and max, read through `Limits`, never a `const MAX_*`. | fitness H11 | fitness |
| A kernel word that collides with a pack name (`draft`, like the job state `done`) gets a counted H1 allow entry naming its meaning, not a rename of the API. | fitness H1 with `max:` | fitness |
