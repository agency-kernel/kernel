# Findings: lane KB (kernel UI blocks)

Same columns as [lessons.md](../lessons.md). Generic back-office pieces of the UI spike (`spikes/s4-ui`), one branch
per item.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kb-1 | kb/toasts (review F1): the host kept one result string, so two identical results in a row (the same refusal twice, "Done" after the first closed) were one value and gave no second toast | Every command result is its own event: the host counts results (`toastId`) and the shell's toast stack keys on that count, never on the text | `test/e2e/toasts.spec.ts` "the same result twice gives two toasts" (fails with the counter removed) | 012 | enforced |
| kb-2 | kb/toasts (review F2, F4): a pause-on-focus and a keyboard close had no test that could fail, and closing a focused toast dropped focus to the body | A toast never takes focus; focus inside the stack pauses its timer; closing the focused toast moves focus to the next toast or back where it came from | `toasts.spec.ts` "a toast never takes focus..." (fails with the focus pause removed), "closing a focused toast ... moves focus to the next toast" | 012 | enforced |
| kb-3 | kb/toasts (review F6): a toast's timer close ran the keyboard-close path whenever focus was anywhere in the stack, on a list captured when the timer started, so an older toast timing out moved focus out of the stack and un-paused the focused toast | A close moves focus only when the person closed that toast while it held focus; a timer close only removes its toast, and reads the current list in the state updater, never a list captured earlier | `toasts.spec.ts` "older toasts timing out leave focus and the pause of the focused newest toast alone" (fails on the earlier close) | 012 | enforced |
