// ---- begin: people book their own meeting (k-meeting-booking) ----
// The booking module reads meetings, their bookers and the booker's memberships as the declared principal `booking`, and
// writes the booking as it: no person gains a right on a meeting they did not book, or reads who else did. It adds and
// takes off the person it acts for only (the module's rule), and touches the meeting to hold its places. Attendance and
// the onboarding date are never its own: those are written with the rights of the member of staff who confirms them.
@id("booking-meetings")
permit (principal in Role::"system_booking", action in [Action::"view", Action::"edit"], resource is Occurrence)
when { resource.tenant == principal.tenant };

@id("booking-places")
permit (principal in Role::"system_booking", action in [Action::"view", Action::"create", Action::"edit"], resource is Participation)
when { resource.tenant == principal.tenant };

@id("booking-who")
permit (principal in Role::"system_booking", action == Action::"view", resource is Membership)
when { resource.tenant == principal.tenant };

@id("booking-where")
permit (principal in Role::"system_booking", action == Action::"view", resource is OrgUnitRecord)
when { resource.tenant == principal.tenant };

// What a person is now, for a meeting meant for some profiles.
@id("booking-profile")
permit (principal in Role::"system_booking", action == Action::"view", resource is Individual)
when { resource.tenant == principal.tenant };

// Whether they have a pair, for a meeting meant for those who wait for one.
@id("booking-pairs")
permit (principal in Role::"system_booking", action == Action::"view", resource is Engagement)
when { resource.tenant == principal.tenant };

@id("booking-no-inbox")
forbid (principal in Role::"system_booking", action, resource is Inbox);
// ---- end: people book their own meeting ----
