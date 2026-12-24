// ---- begin: help (bo-help-content, ADR 030 decision 12) ----
// The agency's help (kernel entity `Help`, `GET /v1/help`): every member of the agency, any role, reads where to get
// help; the kernel answers each one only the texts of their own audiences. System principals have none.
@id("member-reads-help")
permit (principal, action == Action::"view", resource is Help)
when { resource.tenant == principal.tenant };
@id("no-system-help")
forbid (principal, action, resource is Help)
when {
  principal in Role::"system_timer" || principal in Role::"system_flow" || principal in Role::"system_reminders" ||
  principal in Role::"system_planning" || principal in Role::"system_webhook" || principal in Role::"system_pair_end"
};
// ---- end: help ----
