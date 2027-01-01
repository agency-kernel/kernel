// ---- begin: a family's own sites (G41, lane KG-READ) ----
// A guardian reads the units where they hold a parent membership (their role's `units`), so the site of each child
// they read as a summary, and their own, show by name (`site_label`). View only: name, kind and parent of the unit;
// its profile and contacts stay with staff (SiteProfile has no family grant), and no other unit enters their reach.
@id("parent-own-sites")
permit (principal in Role::"parent", action == Action::"view", resource is OrgUnitRecord)
when { resource.tenant == principal.tenant && Role::"parent".units.contains(resource.unit) };
// ---- end: a family's own sites (G41) ----
// ---- begin: a tutor's and a pupil's own school, by name (k-own-school-name, owner decision of 30 Dec 2026) ----
// Each reads the units where they hold that role (`units`) as a summary: the name (org_unit.yaml `access.summary`),
// so their own entry names their school (`site_label`). Never `view`: its kind, its parent, its figures and its
// profile read null or stay out of sight, and no other unit enters their reach.
@id("tutor-own-school-name")
permit (principal in Role::"tutor", action == Action::"view_summary", resource is OrgUnitRecord)
when { resource.tenant == principal.tenant && Role::"tutor".units.contains(resource.unit) };
@id("learner-own-school-name")
permit (principal in Role::"learner", action == Action::"view_summary", resource is OrgUnitRecord)
when { resource.tenant == principal.tenant && Role::"learner".units.contains(resource.unit) };
// ---- end: a tutor's and a pupil's own school, by name ----
