// ---- begin: a family's own sites (G41, lane KG-READ) ----
// A guardian reads the units where they hold a parent membership (their role's `units`), so the site of each child
// they read as a summary, and their own, show by name (`site_label`). View only: name, kind and parent of the unit;
// its profile and contacts stay with staff (SiteProfile has no family grant), and no other unit enters their reach.
@id("parent-own-sites")
permit (principal in Role::"parent", action == Action::"view", resource is OrgUnitRecord)
when { resource.tenant == principal.tenant && Role::"parent".units.contains(resource.unit) };
// ---- end: a family's own sites (G41) ----
