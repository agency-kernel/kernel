// ---- begin: enrolled pupils who came to enough sessions (k-person-status) ----
// The nightly rule `pupil_becomes_active` counts the sessions the waiting pupils came to and marks them active. No
// person acts as this role: the rule alone does, with one command that takes a waiting pupil only. It reads pupils as
// they wait and as they become, without the fields kept from some staff, and no one suspended or archived.
@id("pupil-starter-attendances")
permit (principal in Role::"system_pupil_starter", action == Action::"view", resource is Participation)
when { resource.tenant == principal.tenant };

@id("pupil-starter-sessions")
permit (principal in Role::"system_pupil_starter", action == Action::"view", resource is Occurrence)
when { resource.tenant == principal.tenant };

@id("pupil-starter-pupils")
permit (principal in Role::"system_pupil_starter", action in [Action::"view", Action::"edit"], resource is Individual)
when { resource.tenant == principal.tenant && resource.kind == "learner" && (resource.status == "pre_registered" || resource.status == "active") };

@id("pupil-starter-no-inbox")
forbid (principal in Role::"system_pupil_starter", action, resource is Inbox);
// ---- end: enrolled pupils who came to enough sessions ----
