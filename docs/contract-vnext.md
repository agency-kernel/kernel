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
- The tenant's setting `people.read_scopes`, a list of `role:scope` entries, says how far coordinators, remote
  coordinators and referents read people: `site`, `managed` (the person's `managed_by` is their own staff record),
  `programmes`, `departments`, and `agency` for a remote coordinator. A role reads what any entry reaches; at first as
  before. Beyond the site they read the record without its contacts, and change nothing. Without `coordinator:site` a
  coordinator neither reads, changes nor adds people by their site.
- A membership's `groups` (programme ids) and `areas` (departments, matched exactly), set when it is granted; beyond
  the granter's own, 403 `membership.beyond_reach`.
- `GET /v1/settings/access` gains the clause kinds `groups` and `areas`, each with `field`.
- A blueprint's access attribute may be `ref: Group`, or `through` a field that names a person's record (`on: id`).

## Who must follow

A client that words `GET /v1/settings/access` itself adds the clauses `groups` and `areas`.
