// ---- begin: occurrence guest links (row k-call-guests part 2) ----
// A session's guest links and the trace of each guest join: only the module's flow principal reads and writes them.
// It makes a link for an organiser, revokes one (the only change a link takes), and checks a link and writes its
// join before a guest's token is given. A join is never changed. No person sees either directly (deny by default):
// the hash of a link's secret never leaves the module.
@id("flow-occurrence-guest-links")
permit (principal in Role::"system_flow", action in [Action::"view", Action::"create", Action::"edit"], resource is OccurrenceGuestLink)
when { resource.tenant == principal.tenant };

@id("flow-occurrence-guest-joins")
permit (principal in Role::"system_flow", action in [Action::"view", Action::"create"], resource is OccurrenceGuestJoin)
when { resource.tenant == principal.tenant };

// The system timer has no job on guest links or joins: it reads none, past system-timer-read.
@id("no-system-timer-reads-occurrence-guest-links")
forbid (principal in Role::"system_timer", action, resource is OccurrenceGuestLink);

@id("no-system-timer-reads-occurrence-guest-joins")
forbid (principal in Role::"system_timer", action, resource is OccurrenceGuestJoin);
// ---- end: occurrence guest links (row k-call-guests part 2) ----
