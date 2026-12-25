# Contract vnext

Frozen by the merge queue from v183 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

# Contract vnext
## What changed
- A new record, `special_need` (`/v1/records/special_need`): whether a person has special needs (`declared`) and what to
  know (`support_note`), at most one per person (`person_id`, fixed). `special_needs` is no longer a value of a person's
  `profile_flags`; the answers kept there have moved.
- Who reads it is the tenant's setting `health.readers`, a list of `mode:role` entries: at first managers and
  coordinators for people taught in person; managers, remote coordinators and the linked parent for remote ones. No
  mode set counts as remote; both modes, either list. Each role reads only for people it reads. Anyone else gets
  nothing on lists, 404 on the record and 403 on a create, the same whether an answer exists or not.
- A change of a person that would let its writer read that person's answer, when they did not before, is refused with
  403: a coordinator does not add in-person to a remote pupil, or to one with no mode set; a manager does.
- A person's list row and detail gain a read-only `special_needs`, true, false or null, for who reads the answer and
  only where every mode of the person is in the setting `health.list_badge` (in person at first).
- A blueprint's `access` may declare `readers: { of, by, unset, roles, lists }`.

## Who must follow

## Who must follow
For special needs, a client that wrote or filtered `profile_flags` by `special_needs` gets 422, and uses the new record.
