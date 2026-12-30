# ksrc/text-nul

| Rule | Check |
|---|---|
| A text the database cannot store (a NUL) is refused in words (422 `text.null_character`), never as a fault of the server; the error mapping holds it for every statement, not each field check | `records::a_null_character_is_refused_in_words`; mutations `null-character-text`, `null-character-json` |
| A database error code that covers several faults is told apart by its own detail before it is called the caller's mistake; every other one stays a fault | `kernel: only_a_null_character_is_the_callers_mistake`; mutations `null-character-text-only`, `null-character-json-only` |
