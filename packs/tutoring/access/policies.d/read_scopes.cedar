// ---- begin: reading people beyond the site (k-read-scopes) ----
// How far each role reads people is the agency's (`people.read_scopes`, `role:scope` entries): the people they follow
// (`managed`), those of the programmes or the departments their membership names, those of their sites. A role reads
// what any of its scopes reaches. View only: what is internal (`view_internal`) stays with the site
// (`coordinator-people-internal`), but for the email and phone (read_contacts.cedar), and nothing here lets a role change
// or add anyone. Managers read the whole agency
// whatever the list says.
@id("coordinator-people-further")
permit (principal in Role::"coordinator", action == Action::"view", resource is Individual)
when {
  resource.tenant == principal.tenant && (
    (Role::"coordinator".reads.contains("managed") && resource has manager && resource.manager in principal) ||
    (Role::"coordinator".reads.contains("programmes") && resource has programme && Role::"coordinator".groups.contains(resource.programme)) ||
    (Role::"coordinator".reads.contains("departments") && resource has department && Role::"coordinator".areas.contains(resource.department))
  )
};

@id("remote-coordinator-people-further")
permit (principal in Role::"remote_coordinator", action == Action::"view", resource is Individual)
when {
  resource.tenant == principal.tenant && (
    (Role::"remote_coordinator".reads.contains("site") && resource.site in Role::"remote_coordinator".scope) ||
    (Role::"remote_coordinator".reads.contains("managed") && resource has manager && resource.manager in principal) ||
    (Role::"remote_coordinator".reads.contains("programmes") && resource has programme && Role::"remote_coordinator".groups.contains(resource.programme)) ||
    (Role::"remote_coordinator".reads.contains("departments") && resource has department && Role::"remote_coordinator".areas.contains(resource.department))
  )
};

@id("referent-people-further")
permit (principal in Role::"referent", action == Action::"view", resource is Individual)
when {
  resource.tenant == principal.tenant && (
    (Role::"referent".reads.contains("site") && resource.site in Role::"referent".scope) ||
    (Role::"referent".reads.contains("managed") && resource has manager && resource.manager in principal) ||
    (Role::"referent".reads.contains("programmes") && resource has programme && Role::"referent".groups.contains(resource.programme)) ||
    (Role::"referent".reads.contains("departments") && resource has department && Role::"referent".areas.contains(resource.department))
  )
};

// The pairs they follow (the pair's referent), at any site: view only, for a role whose list has `managed`. A referent
// reads theirs whatever the list says (`referent-engagements`). A coordinator reads none of a service type the agency
// keeps from them (`access.hidden_types`), as at their own sites.
@id("coordinator-pairs-followed")
permit (principal in Role::"coordinator", action == Action::"view", resource is Engagement)
when {
  resource.tenant == principal.tenant && Role::"coordinator".reads.contains("managed") &&
  resource has referent && resource.referent == principal &&
  !(Role::"coordinator".hides.contains(resource.service_type))
};

@id("remote-coordinator-pairs-followed")
permit (principal in Role::"remote_coordinator", action == Action::"view", resource is Engagement)
when {
  resource.tenant == principal.tenant && Role::"remote_coordinator".reads.contains("managed") &&
  resource has referent && resource.referent == principal
};
// The sessions of the programmes their membership names, at any site, for a role whose list has `programmes`. View only,
// and the record alone: joining or watching its call and reading its board stay with who reads the session without this
// list (`Kernel::reads_without_lists`, the join rules). A field event stays with its site, as it does for its
// participants (participants.cedar): its record holds its budget.
@id("coordinator-sessions-programmes")
permit (principal in Role::"coordinator", action == Action::"view", resource is Occurrence)
when {
  resource.tenant == principal.tenant && Role::"coordinator".reads.contains("programmes") &&
  resource has programme && Role::"coordinator".groups.contains(resource.programme) &&
  resource.kind != "field_event"
};

@id("remote-coordinator-sessions-programmes")
permit (principal in Role::"remote_coordinator", action == Action::"view", resource is Occurrence)
when {
  resource.tenant == principal.tenant && Role::"remote_coordinator".reads.contains("programmes") &&
  resource has programme && Role::"remote_coordinator".groups.contains(resource.programme) &&
  resource.kind != "field_event"
};

@id("referent-sessions-programmes")
permit (principal in Role::"referent", action == Action::"view", resource is Occurrence)
when {
  resource.tenant == principal.tenant && Role::"referent".reads.contains("programmes") &&
  resource has programme && Role::"referent".groups.contains(resource.programme) &&
  resource.kind != "field_event"
};
// ---- end: reading people beyond the site ----
