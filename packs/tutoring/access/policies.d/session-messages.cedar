// ---- begin: messages about sessions (f-messages-session) ----
// A series is announced once, by the reminders principal, to people who may see it. A pupil sees each of their
// sessions already; the series they come from is theirs to see too, as it is their guardians'.
@id("automation-reminders-series")
permit (principal in Role::"system_reminders", action == Action::"view", resource is Series)
when { resource.tenant == principal.tenant };

@id("learner-own-series")
permit (principal in Role::"learner", action == Action::"view", resource is Series)
when { resource.tenant == principal.tenant && resource has beneficiary && resource.beneficiary == principal };
// ---- end: messages about sessions ----
