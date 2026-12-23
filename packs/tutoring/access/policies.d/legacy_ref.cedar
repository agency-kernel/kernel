// ---- begin: old ids (legacy_ref) ----
// Unique across the agency, so only who reads the whole agency may write one: a refused duplicate would otherwise tell
// a site's staff of a record elsewhere. Nobody else reads them (deny by default).
@id("manager-legacy-refs")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is LegacyRef)
when { resource.tenant == principal.tenant };

// The system timer has no job on them: it reads none, past system-timer-read.
@id("no-system-reads-legacy-refs")
forbid (principal in Role::"system_timer", action, resource is LegacyRef);
// ---- end: old ids ----
