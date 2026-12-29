# Contract vnext

## A person's goal for the school year

- `read_model.counts[]`: `in_span: { field, span }` keeps the rows in a span of the agency's calendar
  (`this_school_year`), none while no such span holds today; `within: <list of units>`, instead of `on`, counts the rows
  whose `by` is one of those units or below one.
- Tutoring: `membership.annual_goal`, the one field of a membership that may be changed, by whoever may grant it and
  never by its holder; `membership.partners_this_year`; the measure `new_partners` of `site_profile`, for the agency's
  own goal. Both read the site's own `partner_at`.
- Follows: a page that shows each person's sites won beside their goal, or the agency's when they have none.
