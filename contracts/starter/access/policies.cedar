// Starter policies: a manager role sees, edits and creates every starter record of its own tenant. Copy one per
// entity type and narrow it (org-unit scope, owner) for your roles; deny is the default.
@id("starter-manager-catalogue-items")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is CatalogueItem)
when { resource.tenant == principal.tenant };

@id("starter-manager-contacts")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is Contact)
when { resource.tenant == principal.tenant };

@id("starter-manager-assignments")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is Assignment)
when { resource.tenant == principal.tenant };

@id("starter-manager-appointments")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is Appointment)
when { resource.tenant == principal.tenant };

@id("starter-manager-attendees")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is Attendee)
when { resource.tenant == principal.tenant };

@id("starter-manager-visit-notes")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit"], resource is VisitNote)
when { resource.tenant == principal.tenant };

// The author signs their own note (the command is subject-only as well).
@id("starter-author-visit-notes")
permit (principal, action in [Action::"view", Action::"edit"], resource is VisitNote)
when { resource.tenant == principal.tenant && resource.author == principal };
