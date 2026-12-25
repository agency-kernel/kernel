# Contract vnext

Frozen by the merge queue from v195 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A blueprint may declare `unique_contacts: { fields, proven, setting, shared_by, refused }`.
- A person's `email_proven_at` and `phone_proven_at`: when they proved the contact stored now with a code; null when not
  proved, changed since, or proved by another account than the record names now. Read like the contact itself, written by
  the kernel alone.
- `POST /v1/records/{entity}/{id}/contact-code` `{ field }` sends the caller a code to that contact of their own record,
  and `.../contact-code/check` `{ field, code }` proves it. Both answer `{}`; someone else's record answers 403, or 404
  when unseen. `identity.code_invalid` covers every wrong, used, old or foreign code, and a contact that someone else has
  already proved. `identity.code_limit`: at most `identity.code_sends_per_hour` codes an hour for one record too.
- Config key `identity.code_digits` (6 to 8, 6 at first): the length of every code, a sign-up's included.

## Who must follow

Nobody.
