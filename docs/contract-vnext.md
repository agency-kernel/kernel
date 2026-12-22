# Contract vnext

Frozen by the merge queue from v83 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Tenant terminology (ADR 030 decision 10): a pack may declare `terms` in `pack.yaml` with `term.<id>.one` and
  `term.<id>.other` labels; the overlay document gains `terms` (per term: `uses` among `back_office`, `app`,
  `onboarding`, `messages`, and `words` per language). `/v1/meta` (back office) and `/v1/screens/{entity}` (app)
  answer the pack's text with the glossary's words as whole words when the term's `uses` name that surface; an
  override still wins. The admin read gains `terms` (each declared term's words and a few sample texts). One more
  refusal code, 422: `ui.overlay.unknown_term` (`term`).

## Who must follow

Nobody. A pack without `terms` and a tenant without a glossary read exactly as before. Clients that list refusal
codes may add `reason.ui.overlay.unknown_term` (en and fr in the core pack).
