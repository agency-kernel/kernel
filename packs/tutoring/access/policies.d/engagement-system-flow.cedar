// ---- begin: pairs seen by the matching flow (ADR 022, rev1 #6 on kmod/bundle-1) ----
// An accept refuses a party already matched (`matching.already_held`): the count must hold across the agency, not
// only in the caller's view, or a coordinator would match a pupil a pair at another site already follows. The
// matching module counts live pairs as the flow principal; it reads pairs, never writes one (the pair is the
// caller's own create), and reads nothing else through this file. No person gains a view from it.
@id("system-flow-read-engagement")
permit (principal in Role::"system_flow", action == Action::"view", resource is Engagement)
when { resource.tenant == principal.tenant };
// ---- end: pairs seen by the matching flow ----
