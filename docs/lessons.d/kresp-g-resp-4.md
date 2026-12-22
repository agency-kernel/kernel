# Findings: kresp/g-resp-4

Same columns as [lessons.md](../lessons.md). Lane K-RESP, G-RESP-4 (UI parity audit 22 Dec).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-g-resp-4-1 | The record drawer declared `aria-modal` but enforced none of it. Tab walked out to the page behind, Escape did nothing, focus was lost on close, the scrim token was unused, and the close link scrolled away. A confirmation closed without giving focus back | A modal overlay enforces what it declares, in one hook (`useModal`): focus in, Tab wraps, Escape closes (not when an inner dialog has the key), focus back to the opener; a scrim from `color.overlay.scrim`; a sticky close | e2e modal-overlay.spec.ts at 375, 768 and 1440 px, unit modal-overlay.test.ts; mutations kresp-resp4-* | 012 | enforced |
