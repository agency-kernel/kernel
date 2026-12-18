# Findings: uifix/block-states

Same columns as [lessons.md](../lessons.md). G-UX-1 loading states and G37 error states, per block and for the shell.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-bs-1 | Native data blocks had loading and error states (kit BlockState) but web blocks mostly did not: a refused detail drew nothing, a tile waiting for its page data showed "…", a read the server never answered stayed loading for ever (no catch), the native loading state had no status role or text, and the shell drew an empty busy box or the raw failure message | Every data block shows the same three states on web and native: loading (a status with the "Loading" text), error (the reason in words, never a raw code, with a Retry that reads again) and its content; a block reading a page data entry is loading while the page data is (`ctx.pageLoading`); a failed read is an error; the shell's words before any document come from the core strings (`shellText`, kept equal by a unit test) | `spikes/s4-ui/test/e2e/block-states.spec.ts` (web and native: refused read with Retry, tile loading then value, shell loading then error with Retry); `test/unit/shell-text.test.ts`; `tests/mutations.d/ui-block-states.yaml` | - | enforced |
