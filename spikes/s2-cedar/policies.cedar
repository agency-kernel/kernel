// Coordinators see occurrences in every site under the org units they manage.
@id("coordinator-scope")
permit (principal in Role::"coordinator", action == Action::"view", resource is Occurrence)
when { resource.tenant == principal.tenant && resource.site in principal.scope };

// Tutors see occurrences they deliver.
@id("tutor-own")
permit (principal in Role::"tutor", action == Action::"view", resource is Occurrence)
when { resource.tenant == principal.tenant && resource.provider == principal };

// A substitute sees the occurrence from 24 h before it starts until it ends.
@id("substitute-window")
permit (principal in Role::"tutor", action == Action::"view", resource is Occurrence)
when {
  resource.tenant == principal.tenant && resource has substitute && resource.substitute == principal &&
  context.now >= resource.starts_at - 86400 && context.now <= resource.ends_at
};

// Parents see occurrences of the children they have legal authority for.
@id("parent-children")
permit (principal in Role::"parent", action == Action::"view", resource is Occurrence)
when { resource.tenant == principal.tenant && principal.children.contains(resource.beneficiary) };

// Archived occurrences are hidden from everyone except coordinators.
@id("hide-archived")
forbid (principal, action == Action::"view", resource is Occurrence)
when { resource.status == "archived" }
unless { principal in Role::"coordinator" };
