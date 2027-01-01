// ---- begin: event summaries (G46) ----
// A field event's summary: the derived-status timer opens it when the event starts (it reads every record of its
// tenant through system-timer-read). Coordinators read and write the summaries of the sites under the org units they
// manage, managers every summary of the agency, a tutor those of the events they deliver. Writing is the blueprint's
// two commands (`edit`); nobody else reads one (deny by default), a family included.
@id("system-timer-event-summaries")
permit (principal in Role::"system_timer", action == Action::"create", resource is EventSummary)
when { resource.tenant == principal.tenant };

@id("coordinator-event-summaries")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit"], resource is EventSummary)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("manager-event-summaries")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit"], resource is EventSummary)
when { resource.tenant == principal.tenant };

@id("tutor-own-event-summaries")
permit (principal in Role::"tutor", action in [Action::"view", Action::"edit"], resource is EventSummary)
when { resource.tenant == principal.tenant && resource.provider == principal };
// Keeps the event's activity on its summary, for whoever changes it on the event.
@id("event-summaries-follow")
permit (principal in Role::"system_event_summaries", action in [Action::"view", Action::"edit"], resource is EventSummary)
when { resource.tenant == principal.tenant };

@id("event-summaries-no-inbox")
forbid (principal in Role::"system_event_summaries", action, resource is Inbox);
// ---- end: event summaries (G46) ----
