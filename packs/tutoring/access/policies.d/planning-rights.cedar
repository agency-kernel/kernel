// ---- begin: who else may plan (k-session-planning-rights) ----
// What a manager and a remote coordinator may be allowed to plan, move and call off. These are ceilings: the agency's
// lists (`occurrence.may_plan`, `may_move`, `may_cancel`) name nobody here by default, and a manager's `edit` counts for
// those acts alone (`access.doers.only` of the blueprints).
@id("manager-plans-occurrences")
permit (principal in Role::"manager", action in [Action::"edit", Action::"create"], resource is Occurrence)
when { resource.tenant == principal.tenant && resource.site in Role::"manager".scope };

@id("manager-plans-series")
permit (principal in Role::"manager", action in [Action::"edit", Action::"create"], resource is Series)
when { resource.tenant == principal.tenant && resource.site in Role::"manager".scope };

@id("remote-coordinator-plans-occurrences")
permit (principal in Role::"remote_coordinator", action == Action::"create", resource is Occurrence)
when { resource.tenant == principal.tenant && resource.mode == "remote" };

@id("remote-coordinator-plans-series")
permit (principal in Role::"remote_coordinator", action in [Action::"view", Action::"edit", Action::"create"], resource is Series)
when { resource.tenant == principal.tenant && resource.mode == "remote" };

// The people of a session they are planning, in the same unit of work only (`create.beside` of the participation).
@id("planners-name-the-people")
permit (principal in Role::"manager", action == Action::"create", resource is Participation)
when { resource.tenant == principal.tenant && resource.site in Role::"manager".scope };

@id("remote-planners-name-the-people")
permit (principal in Role::"remote_coordinator", action == Action::"create", resource is Participation)
when { resource.tenant == principal.tenant };
// ---- end: who else may plan ----
