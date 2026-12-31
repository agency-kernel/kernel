# ksrc/text-nul

Same columns as [lessons.md](../lessons.md). Lane K-SRC.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-tn-1 | A NUL in a text a caller sent came back as a fault of the server. | A text the database cannot store (a NUL) is refused in words (422 `text.null_character`), never as a fault of the server; the error mapping holds it for every statement, not each field check. | server `records::a_null_character_is_refused_in_words`; mutations `null-character-text`, `null-character-json` | - | enforced |
| ksrc-tn-2 | The database gives that fault a code it shares with others that are the server's own. | A database error code that covers several faults is told apart by its own detail before it is called the caller's mistake; every other one stays a fault. | kernel `only_a_null_character_is_the_callers_mistake`; mutations `null-character-text-only`, `null-character-json-only` | - | enforced |
