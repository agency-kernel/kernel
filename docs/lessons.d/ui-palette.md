# Findings: feat/ui-palette

Same columns as [lessons.md](../lessons.md). UI conception Phase 1 (`spikes/s4-ui`): the system colour palette.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| tt-5 | The contrast pairs were a hard-coded list in the compiler, so a new colour role (a hover, a soft background) went unchecked until someone remembered the list | Each colour token names the tokens it must stay readable on (`$extensions["org.s4.contrast"]`); the pairs checked at publish and in the tests come from the token set, plus each tone on every pill surface | `test/unit/tokens.test.ts` "the contrast pairs come from the token set"; mutation `ui-contrast-pairs-from-tokens` | 012 | enforced |
| pa-1 | A tenant on the tutoring pack set the system brand colour and its white text for every scheme; with a hover colour in the palette, its dark scheme put white text on the pack's light hover (1.9:1) | The system palette is complete per UI conception 4.1: brand tertiary, primary hover and active, heading and inverse text, status soft backgrounds and their text (`on{X}`), each with a dark value. A tenant gives its look as a reference palette (`ref.color.*`), not as system colours that hold for every scheme; the fixtures follow (lumen-learning) | `test/unit/tokens.test.ts` "WCAG AA ... all four fixture tenants", "dark pass" | 012 | enforced |
