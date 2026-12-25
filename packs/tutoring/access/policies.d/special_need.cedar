// ---- begin: special needs (k-health-readers) ----
// The ceiling only: who reads an answer is the agency's list per mode (blueprint `access.readers`), and each listed
// role must read the person on its own. A role not named here can never be listed into reading one.
@id("people-readers-special-needs")
permit (principal, action == Action::"view", resource is SpecialNeed)
when {
  resource.tenant == principal.tenant &&
  (principal in Role::"manager" || principal in Role::"coordinator" || principal in Role::"remote_coordinator" ||
   principal in Role::"referent" || principal in Role::"tutor" || principal in Role::"parent")
};

// Those who keep people's records write it, where they read it.
@id("staff-special-needs")
permit (principal, action in [Action::"create", Action::"edit"], resource is SpecialNeed)
when {
  resource.tenant == principal.tenant && (principal in Role::"manager" || principal in Role::"coordinator")
};

// The system timer has no job on them.
@id("no-system-reads-special-needs")
forbid (principal in Role::"system_timer", action, resource is SpecialNeed);
// ---- end: special needs ----
