// ---- begin: a parent sees the meeting they booked (f-messages-onboarding) ----
// A parent who booked a place sees that place and its meeting while they hold it, as a tutor on it does, and so
// receives the messages about it. A meeting only, and seeing only: who else booked stays hidden, as on the booking page.
@id("booker-parent-place")
permit (principal in Role::"parent", action == Action::"view", resource is Participation)
when { resource.tenant == principal.tenant && resource has booker && resource.booker == principal };

@id("booker-parent-meeting")
permit (principal in Role::"parent", action == Action::"view", resource is Occurrence)
when { resource.tenant == principal.tenant && resource.bookers in principal && resource.kind == "meeting" };
// ---- end: a parent sees the meeting they booked ----
