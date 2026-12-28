// ---- begin: guests of an event ----
// Pupils without an account, by name and contact: coordinators for the sites under the org units they manage, managers
// for the agency. Nobody else reads one (deny by default), the event's own tutor and organisers included.
@id("coordinator-event-guests")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"create", Action::"edit"], resource is EventGuest)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("manager-event-guests")
permit (principal in Role::"manager", action in [Action::"view", Action::"create", Action::"edit"], resource is EventGuest)
when { resource.tenant == principal.tenant };

// Erases them once their time is over, and keeps each event's end on them.
@id("guest-retention")
permit (principal in Role::"system_guest_retention", action in [Action::"view", Action::"edit"], resource is EventGuest)
when { resource.tenant == principal.tenant };

@id("guest-retention-no-inbox")
forbid (principal in Role::"system_guest_retention", action, resource is Inbox);
// ---- end: guests of an event ----
