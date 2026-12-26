// ---- begin: a provider plans a session of their own remote pair (k-tutor-oneoff-session) ----
// The occurrences module writes the session as the declared principal `pair_planner`, once it has read the pair with the
// provider's own rights and found it theirs, active and remote (crates/mod-occurrences/src/own_pairs.rs). No person
// gains the right to create a session. It creates nothing else; it reads what a new session is checked against: the
// pair, the school, the provider's commitment dates.
@id("pair-planner-sessions")
permit (principal in Role::"system_pair_planner", action == Action::"create", resource is Occurrence)
when { resource.tenant == principal.tenant && resource.kind == "tutorial" && resource.mode == "remote" };

// Every session, so a clash is found whole; the module names to the provider only those they see themselves.
@id("pair-planner-clashes")
permit (principal in Role::"system_pair_planner", action == Action::"view", resource is Occurrence)
when { resource.tenant == principal.tenant };

@id("pair-planner-pairs")
permit (principal in Role::"system_pair_planner", action == Action::"view", resource is Engagement)
when { resource.tenant == principal.tenant };

// A session names a pair only for who may change that pair (`ref_edit`, blueprints/occurrence.yaml): here an active
// remote one. The module never writes the pair.
@id("pair-planner-links")
permit (principal in Role::"system_pair_planner", action == Action::"edit", resource is Engagement)
when { resource.tenant == principal.tenant && resource.status == "active" && resource.mode == "remote" };

@id("pair-planner-schools")
permit (principal in Role::"system_pair_planner", action == Action::"view", resource is OrgUnitRecord)
when { resource.tenant == principal.tenant };

@id("pair-planner-commitment")
permit (principal in Role::"system_pair_planner", action == Action::"view", resource is Individual)
when { resource.tenant == principal.tenant };

@id("pair-planner-no-inbox")
forbid (principal in Role::"system_pair_planner", action, resource is Inbox);
// ---- end: a provider plans a session of their own remote pair ----
