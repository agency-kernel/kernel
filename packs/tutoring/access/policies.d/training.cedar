// ---- begin: training platform (c-training-platform, ADR 044) ----
// The platform's signed "completed" message acts as `system_webhook`: it reads the person it is about and sets the day
// they completed, through the module-only `training_done` command, the only one of the entity a webhook may run.
@id("system-webhook-training")
permit (principal in Role::"system_webhook", action in [Action::"view", Action::"edit"], resource is Individual)
when { resource.tenant == principal.tenant };
// ---- end: training platform ----
