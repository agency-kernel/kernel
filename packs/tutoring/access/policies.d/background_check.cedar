// ---- begin: background checks (k-background-check) ----
// A tutor writes and reads their own. The entry changes by a command only the person runs (`subject_only`), and the
// decisions refuse the person themselves (blueprint guards), whatever other role they hold.
@id("own-background-check")
permit (principal in Role::"tutor", action in [Action::"view", Action::"edit", Action::"create"], resource is BackgroundCheck)
when { resource.tenant == principal.tenant && resource.person == principal };

// Staff read and decide in their scope; none writes an entry for someone. Everyone else finds nothing.
@id("coordinator-background-checks")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit"], resource is BackgroundCheck)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("remote-coordinator-background-checks")
permit (principal in Role::"remote_coordinator", action in [Action::"view", Action::"edit"], resource is BackgroundCheck)
when { resource.tenant == principal.tenant && resource.site in Role::"remote_coordinator".scope };

@id("manager-background-checks")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit"], resource is BackgroundCheck)
when { resource.tenant == principal.tenant };

// The system timer has no job on them.
@id("no-system-reads-background-checks")
forbid (principal in Role::"system_timer", action, resource is BackgroundCheck);
// ---- end: background checks ----
