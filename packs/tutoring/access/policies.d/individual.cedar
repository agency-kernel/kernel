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
