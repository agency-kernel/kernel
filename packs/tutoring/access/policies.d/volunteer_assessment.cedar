// ---- begin: assessments of serving volunteers (k-assessments-auto) ----
// The person reads and fills in their own; staff open and decide in their scope, a coordinator fills one in where the
// agency allows it (the commands' `roles_key`). A decision on one's own is refused whatever other role the person holds
// (blueprint guards). Everyone else finds nothing.
@id("own-volunteer-assessments")
permit (principal in Role::"tutor", action in [Action::"view", Action::"edit"], resource is VolunteerAssessment)
when { resource.tenant == principal.tenant && resource.person == principal };

@id("coordinator-volunteer-assessments")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"create"], resource is VolunteerAssessment)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

// One a coordinator submitted is decided above them, by a manager, whose decision to delete it stands too.
@id("coordinator-volunteer-assessments-decide")
permit (principal in Role::"coordinator", action == Action::"edit", resource is VolunteerAssessment)
when {
  resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope &&
  (if resource has submitted_by then resource.submitted_by == resource.person else true)
};

@id("manager-volunteer-assessments")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is VolunteerAssessment)
when { resource.tenant == principal.tenant };

// Staff keep seeing a deleted one, to take it back; the person no longer does.
@id("deleted-volunteer-assessments-hidden")
forbid (principal, action == Action::"view", resource is VolunteerAssessment)
when { resource.status == "deleted" && resource.person == principal };

// The run (crates/mod-reports/src/moments.rs) reads who serves and since when, and opens what is due. It never
// changes one, and reads no internal field of a person.
@id("volunteer-assessments-opens")
permit (principal in Role::"system_commitment_moments", action in [Action::"view", Action::"create"], resource is VolunteerAssessment)
when { resource.tenant == principal.tenant };

@id("volunteer-assessments-people")
permit (principal in Role::"system_commitment_moments", action == Action::"view", resource is Individual)
when { resource.tenant == principal.tenant };

@id("volunteer-assessments-roles")
permit (principal in Role::"system_commitment_moments", action == Action::"view", resource is Membership)
when { resource.tenant == principal.tenant };

@id("volunteer-assessments-sites")
permit (principal in Role::"system_commitment_moments", action == Action::"view", resource is OrgUnitRecord)
when { resource.tenant == principal.tenant };

@id("volunteer-assessments-school-years")
permit (principal in Role::"system_commitment_moments", action == Action::"view", resource is Period)
when { resource.tenant == principal.tenant };

@id("volunteer-assessments-no-inbox")
forbid (principal in Role::"system_commitment_moments", action, resource is Inbox);

@id("no-system-timer-volunteer-assessments")
forbid (principal in Role::"system_timer", action, resource is VolunteerAssessment);
// ---- end: assessments of serving volunteers ----
