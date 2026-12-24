// ---- begin: occurrence boards (row k-call-whiteboard) ----
// An online session's shared whiteboard: the module's flow principal creates, reads and changes it for a person the
// board route let in (the join rules, who may draw). No person sees one directly (deny by default).
@id("flow-occurrence-boards")
permit (principal in Role::"system_flow", action in [Action::"view", Action::"create", Action::"edit"], resource is OccurrenceBoard)
when { resource.tenant == principal.tenant };

// The system timer has no job on boards: it reads none, past system-timer-read.
@id("no-system-timer-reads-occurrence-boards")
forbid (principal in Role::"system_timer", action, resource is OccurrenceBoard);
// ---- end: occurrence boards (row k-call-whiteboard) ----
