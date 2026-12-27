// ---- begin: the contacts of the people a role reads (k-read-scopes) ----
// Whoever reads a person beyond their site also reads how to reach them (individual.yaml `access.contact_view`: email and
// phone), as long as the agency's `people.read_scopes` gives the role `contacts`. The same people that role reads
// (policies.cedar and read_scopes.cedar), role by role: someone read in another role shows no contact here. The rest of
// what is internal, any change and the special-needs answers stay with the site.
@id("coordinator-people-contacts")
permit (principal in Role::"coordinator", action == Action::"view_contact", resource is Individual)
when {
  resource.tenant == principal.tenant && Role::"coordinator".reads.contains("contacts") && (
    (Role::"coordinator".reads.contains("managed") && resource has manager && resource.manager in principal) ||
    (Role::"coordinator".reads.contains("programmes") && resource has programme && Role::"coordinator".groups.contains(resource.programme)) ||
    (Role::"coordinator".reads.contains("departments") && resource has department && Role::"coordinator".areas.contains(resource.department))
  )
};

@id("remote-coordinator-people-contacts")
permit (principal in Role::"remote_coordinator", action == Action::"view_contact", resource is Individual)
when {
  resource.tenant == principal.tenant && Role::"remote_coordinator".reads.contains("contacts") && (
    Role::"remote_coordinator".reads.contains("agency") ||
    (Role::"remote_coordinator".reads.contains("site") && resource.site in Role::"remote_coordinator".scope) ||
    (Role::"remote_coordinator".reads.contains("managed") && resource has manager && resource.manager in principal) ||
    (Role::"remote_coordinator".reads.contains("programmes") && resource has programme && Role::"remote_coordinator".groups.contains(resource.programme)) ||
    (Role::"remote_coordinator".reads.contains("departments") && resource has department && Role::"remote_coordinator".areas.contains(resource.department))
  )
};

@id("referent-people-contacts")
permit (principal in Role::"referent", action == Action::"view_contact", resource is Individual)
when {
  resource.tenant == principal.tenant && Role::"referent".reads.contains("contacts") && (
    (Role::"referent".reads.contains("site") && resource.site in Role::"referent".scope) ||
    (Role::"referent".reads.contains("managed") && resource has manager && resource.manager in principal) ||
    (Role::"referent".reads.contains("programmes") && resource has programme && Role::"referent".groups.contains(resource.programme)) ||
    (Role::"referent".reads.contains("departments") && resource has department && Role::"referent".areas.contains(resource.department))
  )
};
// ---- end: the contacts of the people a role reads ----
