// ---- begin: reading people beyond the site (k-read-scopes) ----
// How far each role reads people is the agency's (`people.read_scopes`, `role:scope` entries): the people they follow
// (`managed`), those of the programmes or the departments their membership names, those of their sites. A role reads
// what any of its scopes reaches. View only: the contacts and the notes (`view_internal`) stay with the site
// (`coordinator-people-internal`), and nothing here lets a role change or add anyone. Managers read the whole agency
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
// reads theirs whatever the list says (`referent-engagements`).
@id("coordinator-pairs-followed")
permit (principal in Role::"coordinator", action == Action::"view", resource is Engagement)
when {
  resource.tenant == principal.tenant && Role::"coordinator".reads.contains("managed") &&
  resource has referent && resource.referent == principal
};

@id("remote-coordinator-pairs-followed")
permit (principal in Role::"remote_coordinator", action == Action::"view", resource is Engagement)
when {
  resource.tenant == principal.tenant && Role::"remote_coordinator".reads.contains("managed") &&
  resource has referent && resource.referent == principal
};
// ---- end: reading people beyond the site ----
