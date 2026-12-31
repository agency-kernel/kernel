// ---- begin: drop-in sessions (f-permanences) ----
// The drop-in module reads the sessions, who animates them, and the person's memberships and records as the declared
// principal `queue`: it tells a person only the drop-ins one of the staff who follow them animates, never who else
// takes part. It reads only.
@id("drop-in-sessions")
permit (principal in Role::"system_queue", action == Action::"view", resource is Occurrence)
when { resource.tenant == principal.tenant };

@id("drop-in-animators")
permit (principal in Role::"system_queue", action == Action::"view", resource is Participation)
when { resource.tenant == principal.tenant };

@id("drop-in-who")
permit (principal in Role::"system_queue", action == Action::"view", resource is Membership)
when { resource.tenant == principal.tenant };

@id("drop-in-followed")
permit (principal in Role::"system_queue", action == Action::"view", resource is Individual)
when { resource.tenant == principal.tenant };

@id("drop-in-no-inbox")
forbid (principal in Role::"system_queue", action, resource is Inbox);
// ---- end: drop-in sessions ----
