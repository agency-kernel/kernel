# Findings: kt/scheme-overlay

Same columns as [lessons.md](../lessons.md). Lane KT, per-scheme values in the agency's theme overlay (`spikes/s4-ui`).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kt-4 | A tenant overlay had one value per token for every scheme: a brand colour or a field fill readable in light failed contrast in dark, and the only way out was a pack theme (tt-4, open) | A tenant overlay may list `schemes.<light\|dark\|high-contrast>` values, layered over its `set` (and over the pack's scheme values) in that scheme only; an unknown scheme (`auto` included) or token name there is refused (`ui.theme.unknown_scheme` / `ui.theme.unknown_token`, `source: tenant[:scheme]`) by the schema and the validator; each scheme is contrast-checked with its own values, and a scheme's body size is held to the same floor as `set` | `test/unit/theme.test.ts` "a tenant overlay sets a token per scheme", "the validator refuses an unknown scheme or token name in a tenant overlay's scheme values", "a per-scheme value is contrast-checked in its own scheme", "per-scheme font floor"; mutations `kt-overlay-scheme-layered`, `kt-overlay-scheme-validated`, `kt-overlay-scheme-font-floor` | 012 | enforced |
