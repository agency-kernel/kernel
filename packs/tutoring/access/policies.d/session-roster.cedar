// ---- begin: changing who is on a session (k-session-roster-edit) ----
// A provider may add people to the sessions they deliver, where their agency allows it: the module asks its setting
// (`occurrence.provider_adds_people`, off by default) and no other route creates a participation.
@id("provider-adds-participations")
permit (principal in Role::"tutor", action == Action::"create", resource is Participation)
when { resource.tenant == principal.tenant && resource has provider && resource.provider == principal };
// ---- end: changing who is on a session ----
