# Findings: kvid/k-call-page-buttons

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Mutations are entries of `tests/mutations.d/kvid.yaml` (`scripts/mutate.sh --only <id>`); each was run on this
branch: its test passed unmutated and failed with the protection removed, with the assertion named in `fails_with`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kcpb-1 | The call page's buttons were bare browser buttons: video-call@1 gave its main ones the class `primary` without `btn`, and the others no class at all, so they kept the browser's grey look while every other block uses the shared button (G-PCM2-CALL-BUTTONS). | A block's buttons use the shared button (`btn`, with `primary` for the main action), as every other block does; a look of its own goes on top of `btn`, never in place of it, except a button whose look is its content (the board's colour swatches), named in the check. A disabled shared button looks disabled (`.btn:disabled`), since `.btn` overrides the browser's own grey. | Unit `video-call-buttons.test.ts`: every `<button` of the call block carries `btn`, in every state, the swatches excepted. e2e `video-call.spec.ts` "the call page buttons are the shared button": no visible button of the call page (ready) or its call dock (the line failed) lacks `btn`, Join has the agency's primary colour, a disabled `btn` is dimmed with the not-allowed cursor. Mutations `kcpb-join-is-the-shared-button`, `kcpb-call-buttons-are-the-shared-button`, `kcpb-every-call-button`, `kcpb-disabled-looks-disabled`. The board's width and drawer toggles show no pressed state (before this row too; not changed here). | - | new |
