# Contract vnext

Frozen by the merge queue from v229 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## A null character in a text

- New refusal `text.null_character` (422, no parameters): a text sent to the server, in a field, a filter, a search or a
  stored document, holds the character U+0000, which the database cannot store. It answered 500 before.
- Who must follow: nobody. A client that shows refusals by their code has the words in both languages.
