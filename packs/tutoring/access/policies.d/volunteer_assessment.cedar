// ---- begin: assessments of serving volunteers (k-assessments-auto) ----
// The person reads and fills in their own. One staff write about them (k-assessment-kinds, `written_by`) they read once it
// is validated, whatever other role they hold, and never write. Staff open and decide in their scope; a coordinator fills
// one in where the agency allows it (the commands' `roles_key`). A decision on one's own is refused whatever other role
// the person holds (blueprint guards). Everyone else finds nothing.
@id("own-volunteer-assessments")
permit (principal in Role::"tutor", action in [Action::"view", Action::"edit"], resource is VolunteerAssessment)
when {
  resource.tenant == principal.tenant && resource has person && resource.person == principal &&
  !(resource has written_by)
};

@id("own-volunteer-assessments-by-staff")
permit (principal in Role::"tutor", action == Action::"view", resource is VolunteerAssessment)
when {
  resource.tenant == principal.tenant && resource has person && resource.person == principal &&
  resource.status == "validated"
};

@id("own-volunteer-assessments-by-staff-early")
forbid (principal, action, resource is VolunteerAssessment)
when {
  resource has person && resource.person == principal && resource has written_by && resource.status != "validated"
};

// The date of birth stays with staff: not shown to the person, validated or not, even if they manage the agency.
@id("own-volunteer-assessments-internal")
forbid (principal, action == Action::"view_internal", resource is VolunteerAssessment)
when { resource has person && resource.person == principal };

@id("coordinator-volunteer-assessments")
permit (principal in Role::"coordinator", action == Action::"view", resource is VolunteerAssessment)
when { resource.tenant == principal.tenant && resource has site && resource.site in Role::"coordinator".scope };

// At their sites: a moment, or one they write themselves. At none: one they write themselves. Two policies, each with its
// limit outside any `if`: a limit inside one is not seen when the kernel works out which roles reach every site
// (`unit_unlimited_roles`), and site coordinators could then hand out such roles.
@id("coordinator-volunteer-assessments-open")
permit (principal in Role::"coordinator", action == Action::"create", resource is VolunteerAssessment)
when {
  resource.tenant == principal.tenant &&
  resource has site && resource.site in Role::"coordinator".scope &&
  (if resource has written_by then resource.written_by == principal else true)
};

@id("coordinator-volunteer-assessments-open-anywhere")
permit (principal in Role::"coordinator", action == Action::"create", resource is VolunteerAssessment)
when {
  resource.tenant == principal.tenant && !(resource has site) &&
  resource has written_by && resource.written_by == principal
};

// Their own writing: read wherever it is about, written until it is submitted. They decide nothing on it (the guards of
// the commands that decide).
@id("coordinator-volunteer-assessments-written")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"view_internal"], resource is VolunteerAssessment)
when { resource.tenant == principal.tenant && resource has written_by && resource.written_by == principal };

@id("coordinator-volunteer-assessments-write")
permit (principal in Role::"coordinator", action == Action::"edit", resource is VolunteerAssessment)
when {
  resource.tenant == principal.tenant && resource has written_by && resource.written_by == principal
};

// One a coordinator wrote or submitted is decided above them, by a manager, whose decision to delete it stands too.
@id("coordinator-volunteer-assessments-decide")
permit (principal in Role::"coordinator", action == Action::"edit", resource is VolunteerAssessment)
when {
  resource.tenant == principal.tenant && resource has site && resource.site in Role::"coordinator".scope &&
  !(resource has written_by) &&
  (if resource has submitted_by then resource has person && resource.submitted_by == resource.person else true)
};

@id("manager-volunteer-assessments")
permit (principal in Role::"manager", action in [Action::"view", Action::"view_internal", Action::"edit", Action::"create"], resource is VolunteerAssessment)
when { resource.tenant == principal.tenant };

// Staff keep seeing a deleted one, to take it back; the person no longer does.
@id("deleted-volunteer-assessments-hidden")
forbid (principal, action == Action::"view", resource is VolunteerAssessment)
when { resource.status == "deleted" && resource has person && resource.person == principal };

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
