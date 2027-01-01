// ---- begin: session ratings ----
// A participant reads and fills their own rating of a session. The session's provider, the coordinators of the sites
// they manage and the managers see that a row exists and whether it is complete, and what it holds once it is
// (`view_internal`); an open row's answers are nobody's but its writer's. The module opens the rows as the flow or
// the timer principal. Nobody else reads one, a guardian included (deny by default), nor a substitute, as for the pupils' feedback.
@id("own-session-ratings")
permit (principal, action in [Action::"view", Action::"view_internal", Action::"edit"], resource is SessionRating)
when { resource.tenant == principal.tenant && resource.party == principal };

@id("tutor-session-ratings")
permit (principal in Role::"tutor", action == Action::"view", resource is SessionRating)
when { resource.tenant == principal.tenant && resource.provider == principal };

@id("tutor-session-ratings-complete")
permit (principal in Role::"tutor", action == Action::"view_internal", resource is SessionRating)
when { resource.tenant == principal.tenant && resource.provider == principal && resource.status == "complete" };

@id("coordinator-session-ratings")
permit (principal in Role::"coordinator", action == Action::"view", resource is SessionRating)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("coordinator-session-ratings-complete")
permit (principal in Role::"coordinator", action == Action::"view_internal", resource is SessionRating)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope && resource.status == "complete" };

@id("manager-session-ratings")
permit (principal in Role::"manager", action == Action::"view", resource is SessionRating)
when { resource.tenant == principal.tenant };

@id("manager-session-ratings-complete")
permit (principal in Role::"manager", action == Action::"view_internal", resource is SessionRating)
when { resource.tenant == principal.tenant && resource.status == "complete" };

@id("system-flow-session-ratings")
permit (principal in Role::"system_flow", action in [Action::"view", Action::"create"], resource is SessionRating)
when { resource.tenant == principal.tenant };

@id("system-timer-session-ratings")
permit (principal in Role::"system_timer", action in [Action::"view", Action::"create"], resource is SessionRating)
when { resource.tenant == principal.tenant };

// What a roster change does to it is written by the declared principal `session_roster`, as for a report's score rows.
@id("session-roster-ratings")
permit (principal in Role::"system_session_roster", action in [Action::"view", Action::"edit"], resource is SessionRating)
when { resource.tenant == principal.tenant };

// Out of sight with the report while nobody can say the meeting took place, for its participant too.
@id("withheld-session-ratings-hidden")
forbid (principal, action == Action::"view", resource is SessionRating)
when { resource has session_report && resource.session_report == "withheld" }
unless { principal in Role::"system_flow" || principal in Role::"system_timer" || principal in Role::"system_session_roster" };

// What people think of a meeting is not for support: the rule for any participant above does not reach it.
@id("support-has-no-session-ratings")
forbid (principal in Role::"support_reader", action in [Action::"view", Action::"view_internal", Action::"edit"], resource is SessionRating);
// ---- end: session ratings ----
