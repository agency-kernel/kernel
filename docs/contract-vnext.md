# Contract vnext

## The type of school of a level

- Tutoring: `ref_item.school_type` (`primary`, `lower_secondary`, `upper_secondary`, `vocational`, `other`), optional, in
  its create, its update and its filters: the words of `site_profile.school_type`.
- A specialty names levels whose `school_type` is `upper_secondary`. Before, their `cycle` had to be the word `high`;
  `cycle` is the agency's own text again and no rule reads it.
- Follows: whoever offers a specialty's levels sets `school_type` on the levels of upper secondary schools first, in the
  agency's list or its import. Until then a specialty is offered none; one that already names levels keeps them, but a
  level without its type, once taken off, is not put back.
- It describes a level and is not refused on another kind of item, where no rule reads it (as `cycle`).
