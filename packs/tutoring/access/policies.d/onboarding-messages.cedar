// ---- begin: messages of a sign-up and its meetings (f-messages-onboarding) ----
// The reminders principal reads who booked a meeting and whose step is done, to tell them. It changes neither, and the
// fields kept internal stay hidden from it.
@id("automation-reminders-places")
permit (principal in Role::"system_reminders", action == Action::"view", resource is Participation)
when { resource.tenant == principal.tenant };

@id("automation-reminders-people")
permit (principal in Role::"system_reminders", action == Action::"view", resource is Individual)
when { resource.tenant == principal.tenant };
// ---- end: messages of a sign-up and its meetings ----
