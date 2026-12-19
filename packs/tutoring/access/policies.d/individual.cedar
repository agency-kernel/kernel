// ---- begin: children as people (G41, lane KG-READ) ----
// A guardian reads each child they have legal authority for (their parent memberships' children) as a person, in
// summary only (individual.yaml `access.summary`: name, kind, site, school level, status; every other field reads
// null for them). Learners only, and never `view`: no other field, no internal field, no write.
@id("parent-children-summary")
permit (principal in Role::"parent", action == Action::"view_summary", resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && Role::"parent".children.contains(resource.actor) && resource.kind == "learner" };
// ---- end: children as people (G41) ----
