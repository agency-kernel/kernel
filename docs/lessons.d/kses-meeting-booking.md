# Findings: kses/meeting-booking (k-meeting-booking: people book their own meeting)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| book-1 | A count of the places read before the write lets two people take the last one | What was counted is held: the booking writes the meeting at the version it was counted on, and starts again when that moved | `the_last_place_is_booked_once`; mutations `booking-places-held`, `booking-full`, `booking-one-of-a-kind`, `booking-preview` | - | enforced |
| book-2 | A right to book given in Cedar would have opened the participants route, and with it the names of who else is booked | People book through a declared principal that answers the slot only; what is not offered is not found, whatever the cause | `slots_are_offered_to_their_audience_without_names`; `an_ended_role_books_nothing`; mutations `booking-ended-role`, `booking-not-past`, `booking-audience`, `booking-near`, `booking-pupil-not-alone` | 032 | enforced |
| book-3 | Whoever acts for a child holds the family's place; whoever acts for an adult does not | The module asks the kernel whether the caller may act for the person, then decides who holds the place from the role they book under | `a_guardian_books_for_their_child`; mutations `booking-acting-checked`, `booking-family-shares`, `booking-adult-holds-own` | - | enforced |
| book-4 | Booking put any removed row back, so someone staff had taken off a meeting could book straight back onto it | Where a person may undo their own step, the row says that the step was theirs; a decision of staff is never undone from the person's side | `someone_taken_off_does_not_book_their_way_back`; mutations `booking-taken-off-stays-off`, `booking-given-back-is-reset` | - | enforced |
