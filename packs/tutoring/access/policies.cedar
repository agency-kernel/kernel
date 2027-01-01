// Tutoring pack: default role policies (the kernel's S2 set, extended to the slice-1 entities). A tenant publishes
// its own set as tenant data (`access_policies`); this one applies until it does. Roles are tenant data too
// (`memberships`). Policy ids are stable: tenant sets overlay them.

// A scope belongs to a role: `Role::"coordinator".scope` is the org units the caller manages through their
// coordinator memberships only (the kernel builds the role entity per request). A policy that pairs a role with a
// scope reads that role's scope, never another role's, so a narrow coordinator with a wider membership of another
// role is a coordinator in the narrow scope only. Children belong to a role the same way: `Role::"parent".children`
// are the people the caller's parent memberships give legal authority for, never children a staff membership lists.
// A role's attributes are read only under that role's own head (the kernel refuses any other set).

// Coordinators see, edit and create everything in the sites under the org units they manage.
@id("coordinator-scope")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit", Action::"create"], resource is Occurrence)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("coordinator-series")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit", Action::"create"], resource is Series)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("coordinator-periods")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit", Action::"create"], resource is Period)
when { resource.tenant == principal.tenant && resource.org_unit in Role::"coordinator".scope };

@id("coordinator-participations")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit", Action::"create"], resource is Participation)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("coordinator-reports")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit"], resource is Report)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

// The kernel also holds every membership a user writes to the writer's reach: a role at or below their own
// (`access.role_order`) and a scope inside theirs (kernel `reach`). Cedar sees one role at a time and cannot rank them.
@id("coordinator-memberships")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit", Action::"create"], resource is Membership)
when { resource.tenant == principal.tenant && resource.org_unit in Role::"coordinator".scope };

@id("coordinator-delegations")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit", Action::"create"], resource is Delegation)
when { resource.tenant == principal.tenant && resource.org_unit in Role::"coordinator".scope };

// Invitations to sign in (ADR 006): coordinators invite and withdraw in their scope; the kernel redeems one at sign-in
// as the identity callback (`system_webhook`), and only through the module-only `redeem` command.
@id("coordinator-invitations")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit", Action::"create"], resource is Invitation)
when { resource.tenant == principal.tenant && resource.org_unit in Role::"coordinator".scope };

@id("signin-accepts-invitations")
permit (principal in Role::"system_webhook", action in [Action::"view", Action::"edit"], resource is Invitation)
when { resource.tenant == principal.tenant };

// Everyone in the agency sees its periods (they label lists and bound series).
@id("members-see-periods")
permit (principal, action == Action::"view", resource is Period)
when { resource.tenant == principal.tenant };

// Tutors see and edit occurrences they deliver, see their series, write and see their own reports.
@id("tutor-own")
permit (principal in Role::"tutor", action in [Action::"view", Action::"edit"], resource is Occurrence)
when { resource.tenant == principal.tenant && resource.provider == principal };

@id("tutor-own-series")
permit (principal in Role::"tutor", action == Action::"view", resource is Series)
when { resource.tenant == principal.tenant && resource.provider == principal };

@id("tutor-own-reports")
permit (principal in Role::"tutor", action in [Action::"view", Action::"edit"], resource is Report)
when { resource.tenant == principal.tenant && resource.author == principal };

// A substitute sees the occurrence from 24 h before it starts until it ends.
@id("substitute-window")
permit (principal in Role::"tutor", action == Action::"view", resource is Occurrence)
when {
  resource.tenant == principal.tenant && resource has substitute && resource.substitute == principal &&
  context.now >= resource.starts_at - 86400 && context.now <= resource.ends_at
};

// Parents see occurrences, series and signed reports of the children they have legal authority for.
@id("parent-children")
permit (principal in Role::"parent", action == Action::"view", resource is Occurrence)
when { resource.tenant == principal.tenant && resource has beneficiary && Role::"parent".children.contains(resource.beneficiary) };

@id("parent-children-series")
permit (principal in Role::"parent", action == Action::"view", resource is Series)
when { resource.tenant == principal.tenant && resource has beneficiary && Role::"parent".children.contains(resource.beneficiary) };

@id("parent-children-reports")
permit (principal in Role::"parent", action == Action::"view", resource is Report)
when { resource.tenant == principal.tenant && Role::"parent".children.contains(resource.beneficiary) && resource.status == "signed" };

// Everyone sees their own participations.
@id("own-participations")
permit (principal, action == Action::"view", resource is Participation)
when { resource.tenant == principal.tenant && resource.party == principal };

// System principals (ADR 018): the derived-status timer, provider webhooks and flows, each limited to its job.
@id("system-timer")
permit (principal in Role::"system_timer", action in [Action::"view", Action::"edit"], resource is Occurrence)
when { resource.tenant == principal.tenant };

@id("system-timer-read")
permit (principal in Role::"system_timer", action == Action::"view", resource)
when { resource.tenant == principal.tenant };

@id("system-timer-reports")
permit (principal in Role::"system_timer", action == Action::"create", resource is Report)
when { resource.tenant == principal.tenant };

// The draft a held lesson opens for its pupil (`feedback.opens_for`); what it says is the pupil's.
@id("system-timer-feedback")
permit (principal in Role::"system_timer", action == Action::"create", resource is SessionFeedback)
when { resource.tenant == principal.tenant };

@id("system-webhook")
permit (principal in Role::"system_webhook", action in [Action::"view", Action::"edit", Action::"create"], resource is Participation)
when { resource.tenant == principal.tenant };

@id("system-webhook-occurrences")
permit (principal in Role::"system_webhook", action == Action::"view", resource is Occurrence)
when { resource.tenant == principal.tenant };

// The video server's signed close of a call sets when a remote session settles (`call_settles_at`, k-video-webhooks
// part 2, owner's choice on #496): an edit of remote sessions only, in the webhook's own agency. The code writes that
// field alone, with the version.
@id("system-webhook-settles-remote-occurrences")
permit (principal in Role::"system_webhook", action == Action::"edit", resource is Occurrence)
when { resource.mode == "remote" && resource.tenant == principal.tenant };

@id("system-flow")
permit (principal in Role::"system_flow", action in [Action::"view", Action::"edit"], resource is Occurrence)
when { resource.tenant == principal.tenant };

// Automation principals (automations.yaml): each declared principal acts as `system_<id>` with these rights only.
@id("automation-reminders")
permit (principal in Role::"system_reminders", action == Action::"view", resource is Occurrence)
when { resource.tenant == principal.tenant };

@id("automation-planning")
permit (principal in Role::"system_planning", action in [Action::"view", Action::"edit"], resource is Occurrence)
when { resource.tenant == principal.tenant };

// Archived occurrences are hidden from everyone except coordinators, and nobody edits them. (What pauses quiet pairs
// counts them: a session that was held was held.)
@id("hide-archived")
forbid (principal, action == Action::"view", resource is Occurrence)
when { resource.status == "archived" }
unless { principal in Role::"coordinator" || principal in Role::"system_pair_quiet" || principal in Role::"system_pupil_starter" };

@id("archived-read-only")
forbid (principal, action == Action::"edit", resource is Occurrence)
when { resource.status == "archived" };

// A signed report is frozen.
@id("signed-reports-frozen")
forbid (principal, action == Action::"edit", resource is Report)
when { resource.status == "signed" };

// Learners (back-office test): managers see and change every learner of the agency; coordinators only those of
// the sites under the org units they manage, and they do not enrol (create is for managers). Archived learners
// are read-only through the blueprint's lifecycle (`read_only`), so reactivation stays possible.
@id("manager-learners")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is Learner)
when { resource.tenant == principal.tenant };

@id("coordinator-learners")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit"], resource is Learner)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("manager-cohorts")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is Cohort)
when { resource.tenant == principal.tenant };

@id("coordinator-cohorts")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit", Action::"create"], resource is Cohort)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

// Org reach (`ref: org_unit` is checked against it): managers see every unit of the agency, coordinators the
// units under the ones they manage. Outside it, a unit does not exist for the caller (404), like any record.
@id("manager-org-units")
permit (principal in Role::"manager", action == Action::"view", resource is OrgUnitRecord)
when { resource.tenant == principal.tenant };

@id("coordinator-org-units")
permit (principal in Role::"coordinator", action == Action::"view", resource is OrgUnitRecord)
when { resource.tenant == principal.tenant && resource.unit in Role::"coordinator".scope };

// Planning (docs/planning-module.md step 1): pairs, rooms, availability and service types, for seven role
// families: manager, coordinator (site), remote coordinator, referent, tutor, parent, learner. Deny by default:
// anything not permitted here is refused, and a record outside the caller's view is "not found".

// Service types are agency reference data: everyone in the agency reads them, managers change them.
@id("members-see-service-types")
permit (principal, action == Action::"view", resource is ServiceType)
when { resource.tenant == principal.tenant };

@id("manager-service-types")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is ServiceType)
when { resource.tenant == principal.tenant };

// Managers plan the whole agency; coordinators the sites under the org units they manage.
@id("manager-classrooms")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is Classroom)
when { resource.tenant == principal.tenant };

@id("manager-engagements")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is Engagement)
when { resource.tenant == principal.tenant };

@id("manager-availability")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is Availability)
when { resource.tenant == principal.tenant };

@id("coordinator-classrooms")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit", Action::"create"], resource is Classroom)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

// Of their sites, a coordinator reads and changes every pair, or only those they are the referent of, as the agency says
// (`access.read_scopes`), and none of a service type it keeps from them (`access.hidden_types`). They still
// plan any pair there: the referent they name may be another.
@id("coordinator-engagements")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit"], resource is Engagement)
when {
  resource.tenant == principal.tenant && resource has site && resource.site in Role::"coordinator".scope &&
  !(Role::"coordinator".hides.contains(resource.service_type)) &&
  (Role::"coordinator".reads.contains("site_pairs") || (resource has referent && resource.referent == principal))
};

@id("coordinator-plans-engagements")
permit (principal in Role::"coordinator", action == Action::"create", resource is Engagement)
when { resource.tenant == principal.tenant && resource has site && resource.site in Role::"coordinator".scope };

@id("coordinator-availability")
permit (principal in Role::"coordinator", action == Action::"view", resource is Availability)
when { resource.tenant == principal.tenant && resource has site && resource.site in Role::"coordinator".scope };

// A programme's window for the whole agency (no site, k-programme-window-site): read by the coordinators who read the
// programme (none listed, or `coordinator` among its `roles`, copied in `programme_roles`), as
// `coordinator-sees-listed-programmes`. Kept by the managers only (`manager-availability`).
@id("coordinator-reads-agency-programme-windows")
permit (principal in Role::"coordinator", action == Action::"view", resource is Availability)
when {
  resource.tenant == principal.tenant && !(resource has site) && resource has programme &&
  (!(resource has programme_roles) ||
   (resource has programme_roles &&
    (resource.programme_roles.isEmpty() || resource.programme_roles.contains("coordinator"))))
};

// A programme's windows say when the programme runs: the manager's to set (owner decision, 4 Dec). Coordinators
// read them in their scope and keep the people's windows only.
@id("coordinator-keeps-people-availability")
permit (principal in Role::"coordinator", action in [Action::"edit", Action::"create"], resource is Availability)
when { resource.tenant == principal.tenant && resource has site && resource.site in Role::"coordinator".scope && !(resource has programme) };

// Staff who plan pairs see who holds a staff role (eligibility rules of pairs read them). A remote coordinator
// never reads a family's membership (its children list); a manager does (`manager-sees-family-memberships`).
@id("manager-sees-staff-memberships")
permit (principal in Role::"manager", action == Action::"view", resource is Membership)
when {
  resource.tenant == principal.tenant &&
  (resource.role == "tutor" || resource.role == "referent" || resource.role == "coordinator" ||
   resource.role == "remote_coordinator" || resource.role == "manager")
};

// Managers read a family's membership too (owner decision, 4 Dec, G24): the guardian role and its children list,
// across the agency like the people they read (`manager-people`), view only. A learner's membership stays hidden.
@id("manager-sees-family-memberships")
permit (principal in Role::"manager", action == Action::"view", resource is Membership)
when { resource.tenant == principal.tenant && resource.role == "parent" };

@id("remote-coordinator-sees-staff-memberships")
permit (principal in Role::"remote_coordinator", action == Action::"view", resource is Membership)
when {
  resource.tenant == principal.tenant &&
  (resource.role == "tutor" || resource.role == "referent" || resource.role == "coordinator" ||
   resource.role == "remote_coordinator" || resource.role == "manager")
};

// Remote coordinators plan remote delivery across sites: remote pairs and remote sessions only, never an
// in-person one (probe P3). They read availability everywhere to pair across sites.
@id("remote-coordinator-engagements")
permit (principal in Role::"remote_coordinator", action in [Action::"view", Action::"edit", Action::"create"], resource is Engagement)
when { resource.tenant == principal.tenant && resource.mode == "remote" };

@id("remote-coordinator-occurrences")
permit (principal in Role::"remote_coordinator", action in [Action::"view", Action::"edit"], resource is Occurrence)
when { resource.tenant == principal.tenant && resource.mode == "remote" };

// Their org reach is the whole agency, or `ref: org_unit` would refuse every site they plan for.
@id("remote-coordinator-org-units")
permit (principal in Role::"remote_coordinator", action == Action::"view", resource is OrgUnitRecord)
when { resource.tenant == principal.tenant };

// An agency-wide programme window (no site) only when they read the programme, as coordinators.
@id("remote-coordinator-availability")
permit (principal in Role::"remote_coordinator", action == Action::"view", resource is Availability)
when {
  resource.tenant == principal.tenant &&
  (resource has site || !(resource has programme_roles) ||
   (resource has programme_roles &&
    (resource.programme_roles.isEmpty() || resource.programme_roles.contains("remote_coordinator"))))
};

// A referent follows the pairs they are named on.
@id("referent-engagements")
permit (principal in Role::"referent", action == Action::"view", resource is Engagement)
when { resource.tenant == principal.tenant && resource has referent && resource.referent == principal };

// Tutors see their own pairs and their own availability. Coordinators keep it: a tutor has no org reach (the
// principal carries no membership unit), so their `site_id` reference would be refused (gap, planning-pack.md).
@id("tutor-own-engagements")
permit (principal in Role::"tutor", action == Action::"view", resource is Engagement)
when { resource.tenant == principal.tenant && resource.provider == principal };

@id("tutor-own-availability")
permit (principal in Role::"tutor", action == Action::"view", resource is Availability)
when { resource.tenant == principal.tenant && resource has party && resource.party == principal };

// Parents see the pairs of the children they have legal authority for.
@id("parent-children-engagements")
permit (principal in Role::"parent", action == Action::"view", resource is Engagement)
when { resource.tenant == principal.tenant && Role::"parent".children.contains(resource.beneficiary) };

// Learners (a beneficiary's own profile) see their own sessions, series (policies.d/session-messages.cedar) and pairs.
@id("learner-own-occurrences")
permit (principal in Role::"learner", action == Action::"view", resource is Occurrence)
when { resource.tenant == principal.tenant && resource has beneficiary && resource.beneficiary == principal };

@id("learner-own-engagements")
permit (principal in Role::"learner", action == Action::"view", resource is Engagement)
when { resource.tenant == principal.tenant && resource.beneficiary == principal };

// Matching (ADR 022, docs/planning-module.md step 12): proposals and the capacity ledger are staff records.
// Whoever plans a site plans its matching: managers everywhere, coordinators under the org units they manage,
// remote coordinators remote proposals only. Candidates are read through the caller's own view of availability and
// capacity, so a proposal never names a provider the caller may not see. Tutors read their own ledger row; families
// see no proposal (deny by default).
@id("manager-proposals")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is Proposal)
when { resource.tenant == principal.tenant };

@id("manager-capacity")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is Capacity)
when { resource.tenant == principal.tenant };

@id("coordinator-proposals")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit", Action::"create"], resource is Proposal)
when { resource.tenant == principal.tenant && resource has site && resource.site in Role::"coordinator".scope };

@id("coordinator-capacity")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit", Action::"create"], resource is Capacity)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("remote-coordinator-proposals")
permit (principal in Role::"remote_coordinator", action in [Action::"view", Action::"edit", Action::"create"], resource is Proposal)
when { resource.tenant == principal.tenant && resource.mode == "remote" };

// They pair across sites, so they read and take any provider's places (as they read availability everywhere).
@id("remote-coordinator-capacity")
permit (principal in Role::"remote_coordinator", action in [Action::"view", Action::"edit"], resource is Capacity)
when { resource.tenant == principal.tenant };

@id("tutor-own-capacity")
permit (principal in Role::"tutor", action == Action::"view", resource is Capacity)
when { resource.tenant == principal.tenant && resource.party == principal };
// Report sections and their score rows (planning step 13, reporting module). Coordinators read and correct the
// sections of their sites; managers read every section (oversight and the daily report: they have no rights on
// reports, which a section's rule reads); a tutor reads and writes their own. Nobody validates, returns or reopens their own section (a
// blueprint guard, four eyes), so staff validate even though an author may edit their section. Staff and the
// module's principals also `view_internal` (who wrote it, why it was returned). A parent reads a validated section
// of a child they have legal authority for, without those fields (no `view_internal`), and no score row yet. Sections and score rows are opened by the module as the flow or the timer principal, from the people of the report's session.
@id("coordinator-report-sections")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit", Action::"view_internal"], resource is ReportSection)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("coordinator-report-scores")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit"], resource is ReportScore)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("parent-children-report-sections")
permit (principal in Role::"parent", action == Action::"view", resource is ReportSection)
when { resource.tenant == principal.tenant && Role::"parent".children.contains(resource.beneficiary) && resource.status == "validated" };

// The pupil reads their own report on the short form, from when the agency lets them (`pupil_reads_from`, copied when it
// was opened): validated by default. They read what it says of the lesson (`self_view`), no other internal field.
@id("learner-own-short-report")
permit (principal in Role::"learner", action in [Action::"view", Action::"view_self"], resource is ReportSection)
when {
  resource.tenant == principal.tenant && resource.beneficiary == principal &&
  resource has form && resource.form == "short" && resource has pupil_reads_from &&
  ((resource.status == "validated" && resource.pupil_reads_from == "validated") ||
   (resource.status == "validated" && resource.pupil_reads_from == "submitted") ||
   (resource.status == "submitted" && resource.pupil_reads_from == "submitted"))
};

// Never the note for staff nor who wrote it, whatever else they are here: a report on the short form is the pupil's to
// read, so staff who are its pupil read it as its pupil does.
@id("own-short-report-as-its-pupil")
forbid (principal in Role::"learner", action == Action::"view_internal", resource is ReportSection)
when { resource has form && resource.form == "short" && resource.beneficiary == principal };

// A section staff deleted reads like an unknown id to the family, whatever else lets them read it, and to its author
// (their own permit below leaves it out: a forbid may not read the author, an internal field). Staff in scope still see
// it, state `deleted`; so does the module, which opens no second one in its place.
@id("deleted-report-sections-hidden-from-families")
forbid (principal in Role::"parent", action == Action::"view", resource is ReportSection)
when { resource.status == "deleted" && Role::"parent".children.contains(resource.beneficiary) };

// While nobody can say a session took place, its report is out of sight for everyone but the principals that keep it
// (`report.withheld_in`): its answers wait, and come back with the session. One already validated stays. Who is taken off the session
// meanwhile is taken off its report too (`session_roster`), and whether the whole report is validated still counts every
// section (`timer`: the marks of the session, and the job that opens its sections).
@id("withheld-report-sections-hidden")
forbid (principal, action == Action::"view", resource is ReportSection)
when { resource has session_report && resource.session_report == "withheld" && resource.status != "validated" }
unless {
  principal in Role::"system_flow" || principal in Role::"system_session_roster" || principal in Role::"system_timer"
};

// Its scores are seen as it is.
@id("withheld-report-scores-hidden")
forbid (principal, action == Action::"view", resource is ReportScore)
when {
  resource has session_report && resource.session_report == "withheld" &&
  !(resource has section_status && resource.section_status == "validated")
}
unless { principal in Role::"system_flow" || principal in Role::"system_timer" || principal in Role::"system_session_roster" };

@id("deleted-report-scores-hidden")
forbid (principal in Role::"tutor", action == Action::"view", resource is ReportScore)
when { resource has section_status && resource.section_status == "deleted" };

@id("manager-report-sections")
permit (principal in Role::"manager", action in [Action::"view", Action::"view_internal"], resource is ReportSection)
when { resource.tenant == principal.tenant };

@id("manager-report-scores")
permit (principal in Role::"manager", action == Action::"view", resource is ReportScore)
when { resource.tenant == principal.tenant };

@id("tutor-own-report-sections")
permit (principal in Role::"tutor", action in [Action::"view", Action::"edit", Action::"view_internal"], resource is ReportSection)
when { resource.tenant == principal.tenant && resource.author == principal && resource.status != "deleted" };

@id("tutor-own-report-scores")
permit (principal in Role::"tutor", action in [Action::"view", Action::"edit"], resource is ReportScore)
when { resource.tenant == principal.tenant && resource.author == principal };

// A session's report opens its sections by itself once the session is settled (`on_enter` of occurrence.yaml): the timer
// principal opens them, as the flow principal does for whoever asks, and reads who wrote those that are there.
@id("system-timer-reportsection")
permit (principal in Role::"system_timer", action in [Action::"create", Action::"view_internal"], resource is ReportSection)
when { resource.tenant == principal.tenant };

@id("system-timer-reportscore")
permit (principal in Role::"system_timer", action == Action::"create", resource is ReportScore)
when { resource.tenant == principal.tenant };

@id("system-flow-reportsection")
permit (principal in Role::"system_flow", action in [Action::"view", Action::"create", Action::"view_internal"], resource is ReportSection)
when { resource.tenant == principal.tenant };

@id("system-flow-reportscore")
permit (principal in Role::"system_flow", action in [Action::"view", Action::"create"], resource is ReportScore)
when { resource.tenant == principal.tenant };

@id("system-flow-read-report")
permit (principal in Role::"system_flow", action == Action::"view", resource is Report)
when { resource.tenant == principal.tenant };

@id("system-flow-read-participation")
permit (principal in Role::"system_flow", action == Action::"view", resource is Participation)
when { resource.tenant == principal.tenant };

// The reminders principal reads the sections it reminds about, and staff memberships for the daily report.
@id("automation-reminders-reportsection")
permit (principal in Role::"system_reminders", action in [Action::"view", Action::"view_internal"], resource is ReportSection)
when { resource.tenant == principal.tenant };

@id("automation-reminders-membership")
permit (principal in Role::"system_reminders", action == Action::"view", resource is Membership)
when { resource.tenant == principal.tenant };

// Agency settings (docs/ui-directory-settings-api.md §2): the kernel entity `Settings` is the tenant's settings
// document. Settings staff (coordinators and managers) see it; tutors do not (a tenant key can hold addresses or
// party ids, e.g. messaging test recipients); the roles the declared key `admin.roles` lists (the kernel passes them as
// `resource.editors`) see and change it. Families and system principals other than the timer get nothing.
@id("coordinator-sees-settings")
permit (principal in Role::"coordinator", action == Action::"view", resource is Settings)
when { resource.tenant == principal.tenant };

@id("manager-sees-settings")
permit (principal in Role::"manager", action == Action::"view", resource is Settings)
when { resource.tenant == principal.tenant };

@id("remote-coordinator-sees-settings")
permit (principal in Role::"remote_coordinator", action == Action::"view", resource is Settings)
when { resource.tenant == principal.tenant };

@id("admins-edit-settings")
permit (principal, action in [Action::"view", Action::"edit"], resource is Settings)
when { resource.tenant == principal.tenant && principal in resource.editors };

// ---- People directory (blueprints/individual.yaml, feat/people-directory) ----
// Managers see, change and add every individual of the agency; coordinators see and change the individuals of the
// sites under the org units they manage, and add people there when the agency lists their role
// (`people.create_*_roles`: tutors and pupils from the start); remote coordinators see every individual
// (they plan remote sessions across sites). Both as long as the agency's `people.read_scopes` says so
// (`coordinator:site`, `remote_coordinator:agency`); what else it may list is in policies.d/read_scopes.cedar. Tutors and families see none (deny by default). An individual outside
// the caller's view is "not found", like an unknown id.
@id("manager-people")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is Individual)
when { resource.tenant == principal.tenant };

@id("coordinator-people")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit", Action::"create"], resource is Individual)
when { resource.tenant == principal.tenant && Role::"coordinator".reads.contains("site") && resource.site in Role::"coordinator".scope };

// An administrator asks for the erase of a person of their sites (ADR 048); the kernel asks the same of every record and
// role of that person.
@id("coordinator-erases-people")
permit (principal in Role::"coordinator", action == Action::"erase", resource is Individual)
when { resource.tenant == principal.tenant && Role::"coordinator".reads.contains("site") && resource.site in Role::"coordinator".scope };

@id("remote-coordinator-sees-people")
permit (principal in Role::"remote_coordinator", action == Action::"view", resource is Individual)
when { resource.tenant == principal.tenant && Role::"remote_coordinator".reads.contains("agency") };
// ---- end of people directory ----

// ---- begin: network managers see sessions (demo lane A1, U4) ----
// Managers oversee the whole agency: they see every session that is not archived (`hide-archived` still applies),
// its series and its participants, at every site, read-only (periods every member sees: `members-see-periods`).
// What they may plan and move where their agency lists them is in policies.d/planning-rights.cedar; every other change
// stays with coordinators and providers.
@id("manager-sees-occurrences")
permit (principal in Role::"manager", action == Action::"view", resource is Occurrence)
when { resource.tenant == principal.tenant };

@id("manager-sees-series")
permit (principal in Role::"manager", action == Action::"view", resource is Series)
when { resource.tenant == principal.tenant };

@id("manager-sees-participations")
permit (principal in Role::"manager", action == Action::"view", resource is Participation)
when { resource.tenant == principal.tenant };
// ---- end: network managers see sessions ----

// ---- Session feedback (blueprints/session_feedback.yaml, feat/session-feedback) ----
// A pupil writes and reads their own feedback on a session, draft included. Once it is complete, the session's
// provider reads the feedback on the sessions they deliver (the message to them only, below), managers every feedback of the agency, coordinators
// those of the sites under the org units they manage, and a guardian the feedback of the children their parent
// memberships give them legal authority for (owner decision D21, 22 Dec: view only, never a draft, never another
// pupil's); a draft reads to all of them like an unknown id.
// Nobody else reads it (deny by default), and only the pupil writes it: a guardian neither creates, edits nor
// completes it. Complete feedback is frozen by the
// blueprint's lock, whoever writes; completing is the pupil's own act (subject_only).
@id("learner-own-feedback")
permit (principal in Role::"learner", action in [Action::"view", Action::"edit", Action::"create"], resource is SessionFeedback)
when { resource.tenant == principal.tenant && resource.beneficiary == principal };

@id("tutor-own-sessions-feedback")
permit (principal in Role::"tutor", action == Action::"view", resource is SessionFeedback)
when { resource.tenant == principal.tenant && resource.provider == principal && resource.status == "complete" };

@id("manager-feedback")
permit (principal in Role::"manager", action == Action::"view", resource is SessionFeedback)
when { resource.tenant == principal.tenant && resource.status == "complete" };

@id("coordinator-feedback")
permit (principal in Role::"coordinator", action == Action::"view", resource is SessionFeedback)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope && resource.status == "complete" };

// Staff in scope correct a complete feedback (command `correct`; a plain update stays refused by the lock). An agency
// that wants none publishes its policies without these two.
@id("manager-feedback-correct")
permit (principal in Role::"manager", action == Action::"edit", resource is SessionFeedback)
when { resource.tenant == principal.tenant && resource.status == "complete" };

@id("coordinator-feedback-correct")
permit (principal in Role::"coordinator", action == Action::"edit", resource is SessionFeedback)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope && resource.status == "complete" };

// A guardian never changes what their child said, whatever other role they hold.
@id("guardian-never-corrects-feedback")
forbid (principal in Role::"parent", action == Action::"edit", resource is SessionFeedback)
when { resource.status == "complete" && Role::"parent".children.contains(resource.beneficiary) };

@id("guardian-child-feedback")
permit (principal in Role::"parent", action == Action::"view", resource is SessionFeedback)
when { resource.tenant == principal.tenant && Role::"parent".children.contains(resource.beneficiary) && resource.status == "complete" };

// The answers (ratings, what the pupil liked best) are internal fields of the blueprint (k-feedback-tutor-message-only):
// each reader above reads them on the rows they read, but the session's tutor, who reads only the message addressed
// to them (no `view_internal` for the tutor role here). Each condition is its view permit's, written status first.
@id("learner-own-feedback-internal")
permit (principal in Role::"learner", action == Action::"view_internal", resource is SessionFeedback)
when { resource.beneficiary == principal && resource.tenant == principal.tenant };

@id("manager-feedback-internal")
permit (principal in Role::"manager", action == Action::"view_internal", resource is SessionFeedback)
when { resource.status == "complete" && resource.tenant == principal.tenant };

@id("coordinator-feedback-internal")
permit (principal in Role::"coordinator", action == Action::"view_internal", resource is SessionFeedback)
when { resource.status == "complete" && resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("guardian-child-feedback-internal")
permit (principal in Role::"parent", action == Action::"view_internal", resource is SessionFeedback)
when { resource.status == "complete" && resource.tenant == principal.tenant && Role::"parent".children.contains(resource.beneficiary) };
// ---- end of session feedback ----

// ---- begin: participation internal fields (demo lane A1, U8 follow-ups) ----
// The staff note on attendance (`attendance_note`, internal in the blueprint) is read by the staff and system
// principals who read participations: coordinators at their sites, managers, the presence webhooks and flows. A
// learner reading their own row (`own-participations`) does not get it.
@id("coordinator-participations-internal")
permit (principal in Role::"coordinator", action == Action::"view_internal", resource is Participation)
when { resource.site in Role::"coordinator".scope && resource.tenant == principal.tenant };

@id("manager-participations-internal")
permit (principal in Role::"manager", action == Action::"view_internal", resource is Participation)
when { resource.tenant == principal.tenant };

@id("system-webhook-participations-internal")
permit (principal in Role::"system_webhook", action == Action::"view_internal", resource is Participation)
when { resource.tenant == principal.tenant };

@id("system-flow-participations-internal")
permit (principal in Role::"system_flow", action == Action::"view_internal", resource is Participation)
when { resource.tenant == principal.tenant };
// ---- end: participation internal fields ----

// ---- begin: provider's participations (demo lane A1, a1-4 and G18) ----
// The provider of a session (its `provider`, copied to each participation) reads every participation of the sessions
// they deliver, records their attendance and reads the staff note on it: a volunteer tutor marks presence for the
// pupils of their own sessions, and nobody else's. A substitute is not the session's provider here.
@id("provider-session-participations")
permit (principal in Role::"tutor", action in [Action::"view", Action::"edit"], resource is Participation)
when { resource.tenant == principal.tenant && resource has provider && resource.provider == principal };

@id("provider-session-participations-internal")
permit (principal in Role::"tutor", action == Action::"view_internal", resource is Participation)
when { resource.tenant == principal.tenant && resource has provider && resource.provider == principal };
// ---- end: provider's participations ----

// ---- begin: reference data (back office lane KD2, D5 ref_item, D6 programme) ----
// The agency's reference lists and programmes: every member of the agency reads them (pickers, filters, labels), a
// programme limited to some roles aside;
// managers create, change, archive and close them. Nobody else writes them (deny by default).
@id("members-see-ref-items")
permit (principal, action == Action::"view", resource is RefItem)
when { resource.tenant == principal.tenant };

@id("manager-ref-items")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is RefItem)
when { resource.tenant == principal.tenant };

@id("members-see-option-lists")
permit (principal, action == Action::"view", resource is OptionList)
when { resource.tenant == principal.tenant };

@id("manager-option-lists")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is OptionList)
when { resource.tenant == principal.tenant };

// The definitions of the fields an agency adds (ADR 038): managers only. Anyone else learns of a field from the
// metadata of its entity, when they may read it there.
@id("manager-tenant-fields")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is TenantField)
when { resource.tenant == principal.tenant };

@id("members-see-option-values")
permit (principal, action == Action::"view", resource is OptionValue)
when { resource.tenant == principal.tenant };

@id("manager-option-values")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is OptionValue)
when { resource.tenant == principal.tenant };

// A programme that lists roles is seen by those roles and by the managers only.
@id("members-see-programmes")
permit (principal, action == Action::"view", resource is Programme)
when { resource.tenant == principal.tenant && !(resource has roles) };

@id("members-see-programmes-with-no-role-listed")
permit (principal, action == Action::"view", resource is Programme)
when { resource.tenant == principal.tenant && resource has roles && resource.roles.isEmpty() };

@id("learner-sees-listed-programmes")
permit (principal in Role::"learner", action == Action::"view", resource is Programme)
when { resource.tenant == principal.tenant && resource has roles && resource.roles.contains("learner") };

@id("parent-sees-listed-programmes")
permit (principal in Role::"parent", action == Action::"view", resource is Programme)
when { resource.tenant == principal.tenant && resource has roles && resource.roles.contains("parent") };

@id("tutor-sees-listed-programmes")
permit (principal in Role::"tutor", action == Action::"view", resource is Programme)
when { resource.tenant == principal.tenant && resource has roles && resource.roles.contains("tutor") };

@id("referent-sees-listed-programmes")
permit (principal in Role::"referent", action == Action::"view", resource is Programme)
when { resource.tenant == principal.tenant && resource has roles && resource.roles.contains("referent") };

@id("remote-coordinator-sees-listed-programmes")
permit (principal in Role::"remote_coordinator", action == Action::"view", resource is Programme)
when { resource.tenant == principal.tenant && resource has roles && resource.roles.contains("remote_coordinator") };

@id("coordinator-sees-listed-programmes")
permit (principal in Role::"coordinator", action == Action::"view", resource is Programme)
when { resource.tenant == principal.tenant && resource has roles && resource.roles.contains("coordinator") };

@id("manager-programmes")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is Programme)
when { resource.tenant == principal.tenant };
// ---- end: reference data (D5, D6) ----

// ---- begin: workspace and bulk (lane KD4) ----
// Memberships on the records edge (blueprints/membership.yaml, D4): role pills and admin tabs. Every member reads
// their own memberships (their roles, where). Adding a collaborator is a membership (the role) and then an
// invitation for the same person; the kernel holds every membership a user writes to the writer's reach (a role at
// or below one of theirs, in units they manage: kernel `reach`), and an invitee's memberships to the inviter's. A
// manager adds staff (never a family role, which they read but do not grant) and invites them, in the units they
// manage (their scope: a manager's writes stay unit-limited, so reach ranks them like any role); coordinators already do
// both in their scope (`coordinator-memberships`, `coordinator-invitations`). Of a membership that is there, the edge
// changes the goal only (blueprint `update`), by whoever may grant it.
@id("own-memberships")
permit (principal, action == Action::"view", resource is Membership)
when { resource.tenant == principal.tenant && resource.actor == principal };

@id("manager-grants-staff-roles")
permit (principal in Role::"manager", action in [Action::"create", Action::"edit"], resource is Membership)
when {
  resource.tenant == principal.tenant && resource.org_unit in Role::"manager".scope &&
  (resource.role == "tutor" || resource.role == "referent" || resource.role == "coordinator" ||
   resource.role == "remote_coordinator" || resource.role == "manager")
};

@id("manager-invitations")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is Invitation)
when { resource.tenant == principal.tenant && resource.org_unit in Role::"manager".scope };
// ---- end: workspace and bulk (lane KD4) ----

// ---- begin: people profile (D1, lane KD1) ----
// The profile's contact fields and notes are internal (individual.yaml `access.internal`, G23): managers and the
// coordinators of the person's site read them; a remote coordinator, who reads the directory, does not.
@id("manager-people-internal")
permit (principal in Role::"manager", action == Action::"view_internal", resource is Individual)
when { resource.tenant == principal.tenant };

@id("coordinator-people-internal")
permit (principal in Role::"coordinator", action == Action::"view_internal", resource is Individual)
when { resource.tenant == principal.tenant && Role::"coordinator".reads.contains("site") && resource.site in Role::"coordinator".scope };
// ---- end: people profile ----
// ---- begin: service-commitment reports (back office lane KD6, D15 vsc_report) ----
// The person a report is about reads it and writes their answers while it is to enter, then submits it (their own
// act, subject_only). Coordinators see, write, open and validate the reports of the sites under the org units they
// manage; managers those of the whole agency. The person's `difficulties` (internal) are read by the person and
// managers only (`view_internal`), not by coordinators. Nobody validates, sends back or deletes a report about themselves
// (blueprint guard `vsc_report.own_report`). Guardians and everyone else get nothing (deny by default): a report reads
// like an unknown id.
@id("own-vsc-reports")
permit (principal, action in [Action::"view", Action::"edit", Action::"view_internal"], resource is VscReport)
when { resource.tenant == principal.tenant && resource.person == principal };

@id("coordinator-vsc-reports")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit", Action::"create"], resource is VscReport)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("manager-vsc-reports")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create", Action::"view_internal"], resource is VscReport)
when { resource.tenant == principal.tenant };

// A deleted report reads like an unknown id to the person it is about. Staff who may see it keep seeing it (state
// `deleted`), as coordinators keep archived occurrences: the kernel refuses a write that moves a row out of its
// writer's own view, and nobody discards a report about themselves (blueprint guard). Nobody else reads one anyway
// (deny by default; the timer below). It takes no update (lifecycle `read_only`) and no command (none runs from
// `deleted`).
@id("deleted-vsc-reports-hidden")
forbid (principal, action == Action::"view", resource is VscReport)
when { resource.status == "deleted" && resource.person == principal };

// The system timer reads every record of the agency (`system-timer-read`); it has no job on these reports, so it reads
// none of them (blanket readers stay out of private rows).
@id("no-system-reads-vsc-reports")
forbid (principal in Role::"system_timer", action, resource is VscReport);
// ---- end: service-commitment reports (D15) ----

// ---- begin: assessments (back office lane KD6, D16 assessment) ----
// Staff write a pupil's assessments: coordinators at the sites under the org units they manage, managers in the whole
// agency (open, rate, end a moment). The assessed pupil reads their own, and a guardian those of the children they
// have legal authority for; neither writes (view only). Tutors and everyone else get nothing (deny by default): an
// assessment reads like an unknown id. The system timer's blanket read stays out (no job reads them).
@id("coordinator-assessments")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit", Action::"create"], resource is Assessment)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("manager-assessments")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is Assessment)
when { resource.tenant == principal.tenant };

@id("learner-own-assessments")
permit (principal in Role::"learner", action == Action::"view", resource is Assessment)
when { resource.tenant == principal.tenant && resource.person == principal };

@id("parent-children-assessments")
permit (principal in Role::"parent", action == Action::"view", resource is Assessment)
when { resource.tenant == principal.tenant && Role::"parent".children.contains(resource.person) };

@id("no-system-reads-assessments")
forbid (principal in Role::"system_timer", action, resource is Assessment);
// ---- end: assessments (D16) ----

// ---- begin: self profile (G6, lane KD1) ----
// The self profile (G6, read only): a person views their own individual through the user it is linked to, while
// they hold the membership that goes with its kind at its site exactly (a role's `units`: an ended membership ends
// the view at once, and one at a parent unit does not count) and it is neither archived nor suspended. These are the
// only grants of `view_self`: the contact fields, birth date and gender show through `access.self_view`
// (individual.yaml) under it, never the notes or the exit reason, and never through another `view` grant (a remote
// coordinator reads every person, but their own contacts only through their staff self policy). A self edit comes
// with `self_update`. Staff read people through their own grants above.
@id("self-profile-tutor")
permit (principal in Role::"tutor", action in [Action::"view", Action::"view_self"], resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && resource.actor == principal && resource.kind == "tutor" && Role::"tutor".units.contains(resource.site) && resource.status != "archived" && resource.status != "suspended" };

@id("self-profile-learner")
permit (principal in Role::"learner", action in [Action::"view", Action::"view_self"], resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && resource.actor == principal && resource.kind == "learner" && Role::"learner".units.contains(resource.site) && resource.status != "archived" && resource.status != "suspended" };

@id("self-profile-parent")
permit (principal in Role::"parent", action in [Action::"view", Action::"view_self"], resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && resource.actor == principal && resource.kind == "guardian" && Role::"parent".units.contains(resource.site) && resource.status != "archived" && resource.status != "suspended" };

@id("self-profile-referent")
permit (principal in Role::"referent", action in [Action::"view", Action::"view_self"], resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && resource.actor == principal && resource.kind == "staff" && Role::"referent".units.contains(resource.site) && resource.status != "archived" && resource.status != "suspended" };

@id("self-profile-coordinator")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"view_self"], resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && resource.actor == principal && resource.kind == "staff" && Role::"coordinator".units.contains(resource.site) && resource.status != "archived" && resource.status != "suspended" };

@id("self-profile-remote-coordinator")
permit (principal in Role::"remote_coordinator", action in [Action::"view", Action::"view_self"], resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && resource.actor == principal && resource.kind == "staff" && Role::"remote_coordinator".units.contains(resource.site) && resource.status != "archived" && resource.status != "suspended" };

@id("self-profile-manager")
permit (principal in Role::"manager", action in [Action::"view", Action::"view_self"], resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && resource.actor == principal && resource.kind == "staff" && Role::"manager".units.contains(resource.site) && resource.status != "archived" && resource.status != "suspended" };
// ---- end: self profile ----
// ---- begin: media items (back office D11, lane KD2 fallback for KD5) ----
// Backgrounds and videos the pages show: every member of the agency reads them (none is private; `mode` and `roles`
// only narrow which pages show one); managers create, change and archive them, with those of
// grants.d/media_item.yaml. Nobody else writes them.
@id("members-see-media-items")
permit (principal, action == Action::"view", resource is MediaItem)
when { resource.tenant == principal.tenant };

@id("manager-media-items")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is MediaItem)
when { resource.tenant == principal.tenant };
// ---- end: media items (D11) ----

// ---- begin: lookups (lane K-SRC, ADR 035 decision 9) ----
// Address suggestions while a person fills a form (kernel entity `Lookup`, crates/server/src/lookup.rs): every member
// of the agency, in their own agency; the agency turns the lookup on. System principals fill no form.
@id("members-look-up")
permit (principal, action == Action::"view", resource is Lookup)
when { resource.tenant == principal.tenant };
@id("no-system-lookup")
forbid (principal, action, resource is Lookup)
when {
  principal in Role::"system_timer" || principal in Role::"system_flow" || principal in Role::"system_reminders" ||
  principal in Role::"system_planning" || principal in Role::"system_webhook"
};
// ---- end: lookups ----

// ---- begin: inbox (back office lane KD6, D19) ----
// The signed-in person's inbox (kernel entity `Inbox`, crates/kernel/src/inbox.rs): every person lists and marks
// their own messages, and only their own (the same owner-only walls as a post-it); the kernel lists only the messages
// reached to the caller whose record the caller sees. System principals have no inbox.
@id("own-inbox")
permit (principal, action in [Action::"view", Action::"edit"], resource is Inbox)
when { resource.owner == principal && resource.tenant == principal.tenant };
@id("inbox-owner-only")
forbid (principal, action, resource is Inbox)
unless { resource.owner == principal };
@id("no-system-inbox")
forbid (principal, action, resource is Inbox)
when {
  principal in Role::"system_timer" || principal in Role::"system_flow" || principal in Role::"system_reminders" ||
  principal in Role::"system_planning" || principal in Role::"system_webhook"
};
// ---- end: inbox ----

// ---- begin: app languages (f-app-language) ----
// The languages the agency offers in its apps (kernel entity `Languages`, crates/kernel/src/languages.rs): every
// member of the agency reads them, to show a language choice; nobody writes them here (they are settings).
@id("members-read-languages")
permit (principal, action == Action::"view", resource is Languages)
when { resource.tenant == principal.tenant };
// ---- end: app languages ----

// ---- begin: client diagnostics (k-client-diagnostics) ----
// The apps' crash reports and failed calls (kernel entity `Diagnostics`, crates/kernel/src/diagnostics.rs): every
// member's app sends them, scrubbed and with no actor kept; nobody reads them here (platform operators do).
@id("members-send-diagnostics")
permit (principal, action == Action::"create", resource is Diagnostics)
when { resource.tenant == principal.tenant };
// ---- end: client diagnostics ----

// ---- begin: popups (ADR 036) ----
// The signed-in person's popups (kernel entity `Popup`): everyone is shown theirs and marks their own, nobody
// another person's. System principals have none.
@id("own-popups")
permit (principal, action in [Action::"view", Action::"edit"], resource is Popup)
when { resource.tenant == principal.tenant && resource.owner == principal };
@id("popups-owner-only")
forbid (principal, action, resource is Popup)
unless { resource.owner == principal };
@id("no-system-popups")
forbid (principal, action, resource is Popup)
when {
  principal in Role::"system_timer" || principal in Role::"system_flow" || principal in Role::"system_reminders" ||
  principal in Role::"system_planning" || principal in Role::"system_webhook"
};
// ---- end: popups ----

// ---- begin: sites (back office lane KD5, D10 org_unit create, site_profile, site_contact) ----
// Managers create units under the units their manager membership manages (`scope`), never a root (a unit without
// a parent has no `parent`) and never under a unit outside it; they rename the units inside it. The parent is fixed
// once created (blueprint `tree`): nobody moves a unit.
@id("manager-creates-org-units")
permit (principal in Role::"manager", action == Action::"create", resource is OrgUnitRecord)
when { resource.tenant == principal.tenant && resource has parent && resource.parent in Role::"manager".scope };

// Coordinators and remote coordinators do so under the units they manage; who renames one is a row of grants.d/site.yaml.
@id("coordinator-creates-org-units")
permit (principal in Role::"coordinator", action == Action::"create", resource is OrgUnitRecord)
when { resource.tenant == principal.tenant && resource has parent && resource.parent in Role::"coordinator".scope };

@id("remote-coordinator-creates-org-units")
permit (principal in Role::"remote_coordinator", action == Action::"create", resource is OrgUnitRecord)
when { resource.tenant == principal.tenant && resource has parent && resource.parent in Role::"remote_coordinator".scope };

@id("manager-renames-org-units")
permit (principal in Role::"manager", action == Action::"edit", resource is OrgUnitRecord)
when { resource.tenant == principal.tenant && resource.unit in Role::"manager".scope };

// A site's profile and contacts are read by whoever sees the unit (the org reach above), so they never show a unit
// the reader cannot see; a manager reads, creates and changes them for the units their manager membership manages
// (`scope`), like unit create and rename. Nobody else writes them (deny by default).
@id("manager-site-profiles")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is SiteProfile)
when { resource.tenant == principal.tenant && resource.unit in Role::"manager".scope };

@id("coordinator-sees-site-profiles")
permit (principal in Role::"coordinator", action == Action::"view", resource is SiteProfile)
when { resource.tenant == principal.tenant && resource.unit in Role::"coordinator".scope };

@id("remote-coordinator-sees-site-profiles")
permit (principal in Role::"remote_coordinator", action == Action::"view", resource is SiteProfile)
when { resource.tenant == principal.tenant };

@id("manager-site-contacts")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is SiteContact)
when { resource.tenant == principal.tenant && resource.unit in Role::"manager".scope };

@id("coordinator-sees-site-contacts")
permit (principal in Role::"coordinator", action == Action::"view", resource is SiteContact)
when { resource.tenant == principal.tenant && resource.unit in Role::"coordinator".scope };

@id("remote-coordinator-sees-site-contacts")
permit (principal in Role::"remote_coordinator", action == Action::"view", resource is SiteContact)
when { resource.tenant == principal.tenant };
// ---- end: sites (D10) ----

// ---- begin: periods and holidays (back office lane KD2, D7 + D8) ----
// Managers keep the agency's school years, terms and holidays everywhere (coordinators already do in their scope:
// `coordinator-periods`); every member reads them (`members-see-periods`). Deleting is a command (a state).
@id("manager-periods")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is Period)
when { resource.tenant == principal.tenant };
// ---- end: periods and holidays (D7, D8) ----

// ---- begin: self edit (G6 second half, D49, lane KD6) ----
// A person changes their own first name, last name, phone and time zone, and whether the families of their pairs read
// their phone and email address (individual.yaml `access.self_update`): `self_update`
// on their own individual, under exactly the conditions of their self profile above (the role that goes with its
// kind, held at its site exactly, not archived or suspended). These are the only grants of `self_update`; the kernel
// still binds it to `actor` = the caller acting as themself, and to an update that sets nothing but those fields.
@id("self-edit-tutor")
permit (principal in Role::"tutor", action == Action::"self_update", resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && resource.actor == principal && Role::"tutor".units.contains(resource.site) && resource.kind == "tutor" && resource.status != "archived" && resource.status != "suspended" };

@id("self-edit-learner")
permit (principal in Role::"learner", action == Action::"self_update", resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && resource.actor == principal && Role::"learner".units.contains(resource.site) && resource.kind == "learner" && resource.status != "archived" && resource.status != "suspended" };

@id("self-edit-parent")
permit (principal in Role::"parent", action == Action::"self_update", resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && resource.actor == principal && Role::"parent".units.contains(resource.site) && resource.kind == "guardian" && resource.status != "archived" && resource.status != "suspended" };

@id("self-edit-referent")
permit (principal in Role::"referent", action == Action::"self_update", resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && resource.actor == principal && Role::"referent".units.contains(resource.site) && resource.kind == "staff" && resource.status != "archived" && resource.status != "suspended" };

@id("self-edit-coordinator")
permit (principal in Role::"coordinator", action == Action::"self_update", resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && resource.actor == principal && Role::"coordinator".units.contains(resource.site) && resource.kind == "staff" && resource.status != "archived" && resource.status != "suspended" };

@id("self-edit-remote-coordinator")
permit (principal in Role::"remote_coordinator", action == Action::"self_update", resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && resource.actor == principal && Role::"remote_coordinator".units.contains(resource.site) && resource.kind == "staff" && resource.status != "archived" && resource.status != "suspended" };

@id("self-edit-manager")
permit (principal in Role::"manager", action == Action::"self_update", resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && resource.actor == principal && Role::"manager".units.contains(resource.site) && resource.kind == "staff" && resource.status != "archived" && resource.status != "suspended" };
// ---- end: self edit ----
