# Findings: feat/ui-french-labels

Same columns as [lessons.md](../lessons.md). G5 / U1 French, renderer part: option, state and field labels in the
reader's language (the server part, per-language pack texts and `/v1/meta?locale=`, is the sign-in lane's).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| fl-1 | Labels the server resolves (options, states, fields, commands) came in English for every reader: a French screen showed "Exercises", "Draft" | The renderer asks the metadata in the reader's language (`/v1/meta/<entity>?locale=<locale>`); the server answers in that language, English where the pack has no text. The tutoring pack ships generic French texts (`packs/tutoring/i18n/fr.yaml`, no agency wording), with only keys the English file has and the same placeholders | `spikes/s4-ui/test/unit/locale.test.ts` (mutation `ui-meta-in-reader-locale`) | 012 | enforced (renderer); needs the server part to show French |
