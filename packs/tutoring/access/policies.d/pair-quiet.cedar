// ---- begin: a pair with no session goes inactive by itself (k-pair-lifecycle) ----
// The occurrences module pauses quiet pairs as the declared principal `pair_quiet` (crates/mod-occurrences/src/idle.rs):
// it reads the pairs, whether they have sessions and the school years, and changes a pair's state alone (`pause_quiet`, `resume_quiet`).
@id("pair-quiet-pairs")
permit (principal in Role::"system_pair_quiet", action in [Action::"view", Action::"edit"], resource is Engagement)
when { resource.tenant == principal.tenant };

@id("pair-quiet-sessions")
permit (principal in Role::"system_pair_quiet", action == Action::"view", resource is Occurrence)
when { resource.tenant == principal.tenant };

@id("pair-quiet-years")
permit (principal in Role::"system_pair_quiet", action == Action::"view", resource is Period)
when { resource.tenant == principal.tenant };

@id("pair-quiet-no-inbox")
forbid (principal in Role::"system_pair_quiet", action, resource is Inbox);
// ---- end: a pair with no session goes inactive by itself ----
