# Contract vnext

Frozen by the merge queue from v185 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A tutor's `pupils_wanted` (1 to 100) and `programme_ids`, the programmes they offer to teach in, with their
  `programme_labels` on list rows; on another kind of person they are refused, 422 `individual.offer_of_tutor_only`.
- A person's email address or phone number held by someone else the caller sees is refused, 409
  `individual.contact_taken` with `field`; the tenant's setting `person.unique_contacts` names the unique ones (both at
  first). A guardian and their children share. Held by someone the caller does not see, it is saved with the answer a
  free one gets. Contacts already stored twice stay until they are changed.
  Taking a person's record from the account it names (`actor_id`), or giving it to another, asks for all its contacts
  again.
- A blueprint may declare `unique_contacts: { fields, setting, shared_by, refused }`.

## Who must follow

Nobody.
