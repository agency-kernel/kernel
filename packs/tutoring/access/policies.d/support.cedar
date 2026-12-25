// ---- begin: the platform's support (ADR 029) ----
// Under a time-boxed grant an operator reads the planning and who is where, to answer "why does this look wrong". View
// only: no write, no internal field, and no learner's file, report or message.
@id("support-org-units")
permit (principal in Role::"support_reader", action == Action::"view", resource is OrgUnitRecord)
when { resource.tenant == principal.tenant };

@id("support-memberships")
permit (principal in Role::"support_reader", action == Action::"view", resource is Membership)
when { resource.tenant == principal.tenant };

@id("support-periods")
permit (principal in Role::"support_reader", action == Action::"view", resource is Period)
when { resource.tenant == principal.tenant };

@id("support-series")
permit (principal in Role::"support_reader", action == Action::"view", resource is Series)
when { resource.tenant == principal.tenant };

@id("support-occurrences")
permit (principal in Role::"support_reader", action == Action::"view", resource is Occurrence)
when { resource.tenant == principal.tenant };

@id("support-participations")
permit (principal in Role::"support_reader", action == Action::"view", resource is Participation)
when { resource.tenant == principal.tenant };

// A rule written for any member does not reach it: a grant reads, whatever a member may do. By type:
// a role forbid on every type would make every rule for all members look like one for a role (kernel `access::roles`).
@id("support-reads-only")
forbid (principal in Role::"support_reader", action in [Action::"edit", Action::"view_internal"], resource is VscReport);
@id("support-keeps-no-notification-settings")
forbid (principal in Role::"support_reader", action in [Action::"edit", Action::"create"], resource is NotificationSetting);
// ---- end: the platform's support (ADR 029) ----
