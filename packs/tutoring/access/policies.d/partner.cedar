// ---- begin: partners (back office lane KD5, D9 partner) ----
// Partners and sport clubs are staff-only (owner decision, inbox kd5 #9): managers, coordinators and remote
// coordinators read them; tutors, guardians and learners get nothing (deny by default), so a partner answers them like
// an unknown id. Managers create, change, archive and reactivate them, and who else does is in
// grants.d/partner.yaml; nobody else writes them.
@id("coordinator-sees-partners")
permit (principal in Role::"coordinator", action == Action::"view", resource is Partner)
when { resource.tenant == principal.tenant };

@id("remote-coordinator-sees-partners")
permit (principal in Role::"remote_coordinator", action == Action::"view", resource is Partner)
when { resource.tenant == principal.tenant };

@id("manager-partners")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is Partner)
when { resource.tenant == principal.tenant };

// The person to call at a partner and the notes (the blueprint's `access.internal`): managers and coordinators read
// them; a remote coordinator reads the partner with those as null.
@id("manager-partner-contacts")
permit (principal in Role::"manager", action == Action::"view_internal", resource is Partner)
when { resource.tenant == principal.tenant };

@id("coordinator-partner-contacts")
permit (principal in Role::"coordinator", action == Action::"view_internal", resource is Partner)
when { resource.tenant == principal.tenant };

// The system timer has no job on partners (no timer, no derived state): it reads none, past system-timer-read.
@id("no-system-reads-partners")
forbid (principal in Role::"system_timer", action, resource is Partner);
// ---- end: partners (D9) ----
