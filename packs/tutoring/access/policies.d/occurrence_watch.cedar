// ---- begin: occurrence watches (row k-call-guests) ----
// The trace of each time staff watched a session's call: the module's flow principal writes one before the watcher's
// token is given, and reads them for staff who may watch the session. Never changed; no person sees one directly
// (deny by default).
@id("flow-occurrence-watches")
permit (principal in Role::"system_flow", action in [Action::"view", Action::"create"], resource is OccurrenceWatch)
when { resource.tenant == principal.tenant };

// The system timer has no job on watches: it reads none, past system-timer-read.
@id("no-system-timer-reads-occurrence-watches")
forbid (principal in Role::"system_timer", action, resource is OccurrenceWatch);
// ---- end: occurrence watches (row k-call-guests) ----
