# Findings: uifix/decimal-ui

Same columns as [lessons.md](../lessons.md). x-decimal-ui: the s4 compiler and renderers for the kernel's `decimal`
field type (x-decimal-field, KG-PPL part A).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-dec-1 | The kernel gains a `decimal` field type (a declared `rules.scale`, numeric(18, scale), a JSON string with exactly the scale's decimals on the wire); the UI had no input or display for it, and a number box would send a float (12.5 typed as 12.499999…, digits past 2^53 lost) | A decimal is handled as text from end to end: typed in the reader's locale (the same group-of-three rule as amounts, `localeDigits`), sent as the canonical string at the field's scale, shown grouped in the locale with its own digits (the integer part as a BigInt). More decimals than the scale or more than 18 digits are refused at the input, never rounded; an input that is not a value holds the text, so the server refuses it for that field (lesson kgses-min-3). A served float is never read as a decimal. The compiler's record contract carries the scale | `spikes/s4-ui/test/unit/decimal.test.ts`; e2e `decimal.spec.ts` (web en and fr, cleared, native); mutations `tests/mutations.d/ui-decimal.yaml` | 012 | enforced |
