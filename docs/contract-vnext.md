# Contract vnext

Frozen by the merge queue from v265 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Manifest: `access.contact_view` (optional) names internal fields that say how to reach a person. They are read where
  `view_internal` or the new action `view_contact` is permitted; writing them still needs `view_internal`. The tutoring pack
  names `email` and `phone` of `individual`.
- Setting `people.read_scopes`: a new entry `<role>:contacts` for each of its roles. With it, the role reads the email and
  phone of whoever it reads beyond its site, and nothing else it did not read before. The pack lists it for coordinators,
  remote coordinators and referents. An agency that saved its own list, or its own policies, shows none until it adds them.
- Who reads a contact on somebody is refused (`individual.contact_taken`) when they give the same one to another person, as
  site staff are.

## Who must follow

Nobody: no field is new. A list or a detail of people may now show an email and a phone where it showed none.
