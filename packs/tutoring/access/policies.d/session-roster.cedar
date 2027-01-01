// ---- begin: changing who is on a session (k-session-roster-edit) ----
// Someone taken off a session stays on record for the staff who read its roster, its provider and the presence webhook
// (which must not add them again), and booking, which puts them back on it. Nobody and nothing else reads the row: not the person or their family, not the
// timers and flows that derive a session's state or open its report.
@id("removed-participations-hidden")
forbid (principal, action in [Action::"view", Action::"view_internal"], resource is Participation)
when { resource.status == "removed" }
unless {
  principal in Role::"coordinator" || principal in Role::"manager" || principal in Role::"system_webhook" ||
  principal in Role::"system_booking" ||
  (resource has provider && resource.provider == principal)
};

// A provider may add people to the sessions they deliver, where their agency allows it: the module asks its setting
// (`occurrence.provider_adds_people`, off by default) and no other route creates a participation.
@id("provider-adds-participations")
permit (principal in Role::"tutor", action == Action::"create", resource is Participation)
when { resource.tenant == principal.tenant && resource has provider && resource.provider == principal };

// What a removal does to the session's report is written by the declared principal `session_roster`, in the same unit of
// work: it reopens the sections handed in and marks the score rows (and a meeting's rating rows, `session_rating.cedar`). It creates nothing and reads nothing else. A score
// row's rule reads its section's author, an internal field there, hence `view_internal`.
@id("session-roster-sections")
permit (principal in Role::"system_session_roster", action in [Action::"view", Action::"edit", Action::"view_internal"], resource is ReportSection)
when { resource.tenant == principal.tenant };

@id("session-roster-scores")
permit (principal in Role::"system_session_roster", action in [Action::"view", Action::"edit"], resource is ReportScore)
when { resource.tenant == principal.tenant };

@id("session-roster-no-inbox")
forbid (principal in Role::"system_session_roster", action, resource is Inbox);
// ---- end: changing who is on a session ----
