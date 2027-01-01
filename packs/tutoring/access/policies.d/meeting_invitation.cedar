// ---- begin: invitations to collective meetings ----
// Whoever is invited reads their own invitation, and so receives its message; never who else was. Staff read those of the
// sites they manage, and invite there. The booking module alone writes them, as whoever invites.
@id("invited-own-invitation")
permit (principal, action == Action::"view", resource is MeetingInvitation)
when { (principal in Role::"parent" || principal in Role::"tutor") && resource.tenant == principal.tenant && resource.party == principal };

@id("coordinator-meeting-invitations")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"create"], resource is MeetingInvitation)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("manager-meeting-invitations")
permit (principal in Role::"manager", action in [Action::"view", Action::"create"], resource is MeetingInvitation)
when { resource.tenant == principal.tenant && resource.site in Role::"manager".scope };

@id("booking-reads-invitations")
permit (principal in Role::"system_booking", action == Action::"view", resource is MeetingInvitation)
when { resource.tenant == principal.tenant };

// Which parts a split series has: who was invited to one was invited to all.
@id("booking-reads-series")
permit (principal in Role::"system_booking", action == Action::"view", resource is Series)
when { resource.tenant == principal.tenant };

@id("reminders-read-invitations")
permit (principal in Role::"system_reminders", action == Action::"view", resource is MeetingInvitation)
when { resource.tenant == principal.tenant };
// ---- end: invitations to collective meetings ----
