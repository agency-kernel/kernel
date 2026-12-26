// ---- begin: training platform (c-training-platform, ADR 044) ----
// The platform's signed "completed" message acts as `system_webhook`: it reads the person it is about and sets the day
// they completed, through the module-only `training_done` command, the only one of the entity a webhook may run.
// Cedar sees `edit`, not the command: this also lets code holding that principal make a plain update of any person of
// the agency. No route hands it out for one.
@id("system-webhook-training")
permit (principal in Role::"system_webhook", action in [Action::"view", Action::"edit"], resource is Individual)
when { resource.tenant == principal.tenant };
// The enrolment queue notes since when a person is enrolled and when they were reminded (`training_noted`, the only
// command of the entity the timer may run). It reads everyone already (`system-timer-read`).
// As above, `edit` is wider than the command: of it, only `training_noted` is used.
@id("system-timer-training")
permit (principal in Role::"system_timer", action == Action::"edit", resource is Individual)
when { resource.tenant == principal.tenant };
// The reminder's principal reads whom to remind, never their contacts (no `view_internal`).
@id("automation-reminders-training")
permit (principal in Role::"system_reminders", action == Action::"view", resource is Individual)
when { resource.tenant == principal.tenant };
// ---- end: training platform ----
