// ---- begin: children as people (G41, lane KG-READ) ----
// A guardian reads each child they have legal authority for (their parent memberships' children) as a person, in
// summary only (individual.yaml `access.summary`: name, kind, site, school level, status; every other field reads
// null for them). Learners only, and never `view`: no other field, no internal field, no write.
@id("parent-children-summary")
permit (principal in Role::"parent", action == Action::"view_summary", resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && Role::"parent".children.contains(resource.actor) && resource.kind == "learner" };
// ---- end: children as people (G41) ----
// ---- begin: a child's contacts for their guardian (f-guardian-child) ----
// A guardian reads each child's `guardian_view` fields (individual.yaml: contacts, address, birth date, gender) next to
// the summary; the kernel binds them to the caller's own children. Learners only.
@id("parent-children-contacts")
permit (principal in Role::"parent", action == Action::"view_guardian", resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && Role::"parent".children.contains(resource.actor) && resource.kind == "learner" };
// ---- end: a child's contacts for their guardian ----
// ---- begin: a parent adds their child (f-guardian-child) ----
// A parent creates the record of one of their children (listed in their parent membership): a learner of a site where
// they are a parent, never suspended or archived. Nobody else's, no other kind; they set its `guardian_view` fields
// as they read them. A child who already has a learner record gets no second one from them (kernel
// `check_kind_held`): staff closed or keep that one.
// What lets anyone read a person beyond the site (read_scopes.cedar) is not theirs to set: no department, programme or
// follower (`managed_by`; on a create `manager` holds for any follower named, one without an account too)
// (k-parent-adds-child-fields).
@id("parent-adds-child")
permit (principal in Role::"parent", action == Action::"create", resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && Role::"parent".children.contains(resource.actor) && resource.kind == "learner" && Role::"parent".units.contains(resource.site) && resource.status != "suspended" && resource.status != "archived" &&
  !(resource has department) && !(resource has programme) && !(resource has manager) };
// A parent sees their children's memberships (the record rule `individual.actor_not_member` reads them as visible).
@id("parent-children-memberships")
permit (principal in Role::"parent", action == Action::"view", resource is Membership)
when { resource.tenant == principal.tenant && Role::"parent".children.contains(resource.actor) };
// ---- end: a parent adds their child ----
