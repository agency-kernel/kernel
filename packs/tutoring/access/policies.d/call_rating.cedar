// ---- begin: call ratings (row k-call-rating) ----
// How a person found a session's call: the module's flow principal writes one when the page sends the answer, and
// reads them to know whether this person was asked already. Never changed; no person sees one directly (deny by
// default).
@id("flow-call-ratings")
permit (principal in Role::"system_flow", action in [Action::"view", Action::"create"], resource is CallRating)
when { resource.tenant == principal.tenant };

// The system timer has no job on ratings: it reads none, past system-timer-read.
@id("no-system-timer-reads-call-ratings")
forbid (principal in Role::"system_timer", action, resource is CallRating);
// ---- end: call ratings (row k-call-rating) ----
