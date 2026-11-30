# Contract v25

- **Status:** frozen by `tools/contract/bump.py` from [contract v24](contract-v24.md), on branch `feat/i18n-locales`.
  Numbers follow landing order.
- **Frozen files:** `contracts/v25/surface.txt`; `http.json` and `http-modules.json` are v24's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: labels in more than one language (`crates/manifest/src/i18n.rs`, ADR 012).

- `Manifest` gains `translations` (BCP-47 tag, then label key, then text) beside the English `labels`, and the
  module `manifest::i18n` (`label_in`, `languages`, the file-name and tag checks).
- A pack, or `core/`, may hold `i18n/<lang>.yaml` beside `en.yaml`, named by a BCP-47 tag (`fr`, `pt-BR`,
  `zh-Hant`, `es-419`). A pack loading such a file was refused before; any other file name under `i18n/` still is.
  Each translated key must have an English label with the same `{placeholders}`, or the pack is refused.
- `GET /v1/meta/{entity}?locale=<tag>`: field, option, state, command, input and read-model labels and the refusal
  texts (`messages`) in that language. A key the language lacks reads English, key by key; a regional tag reads its
  language (`fr-CA` reads `fr`); no locale, or a locale the pack has no file for, reads English. Every other part of
  the answer is the same in every language. Without `?locale=` the answer is exactly v24's.

## Who must follow

- HTTP clients: send `?locale=` with the reader's language to get the pack's translations; nothing changes without it.
- Pack authors: add `i18n/<lang>.yaml` for another language; only keys `en.yaml` has, with the same placeholders.
- Code building a `Manifest` by hand (struct literal) sets `translations` (an empty map for English only).
