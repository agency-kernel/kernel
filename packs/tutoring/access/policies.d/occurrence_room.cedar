// ---- begin: occurrence rooms (G11) ----
// An online occurrence's video room and its join link: the module's flow principal creates it when it opens the room
// and reads it for a participant inside the join window. No person sees one (deny by default): the join route is
// the only door to the link.
@id("flow-occurrence-rooms")
permit (principal in Role::"system_flow", action in [Action::"view", Action::"create"], resource is OccurrenceRoom)
when { resource.tenant == principal.tenant };

// The system timer has no job on rooms: it reads none, past system-timer-read.
@id("no-system-timer-reads-occurrence-rooms")
forbid (principal in Role::"system_timer", action, resource is OccurrenceRoom);
// ---- end: occurrence rooms (G11) ----
