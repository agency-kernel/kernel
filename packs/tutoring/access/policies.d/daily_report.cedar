// ---- begin: daily reports of schools (k-daily-school-report) ----
// Coordinators read and write those of the sites under the org units they manage, managers every one of the agency.
// Nobody else reads one, a tutor or a family included (deny by default), and no person creates one.
@id("coordinator-daily-reports")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit"], resource is DailyReport)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("manager-daily-reports")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit"], resource is DailyReport)
when { resource.tenant == principal.tenant };

// The run (crates/mod-reports/src/daily.rs) reads which sites had sessions, and opens their reports. It changes none.
@id("daily-reports-opens")
permit (principal in Role::"system_school_days", action in [Action::"view", Action::"create"], resource is DailyReport)
when { resource.tenant == principal.tenant };

@id("daily-reports-sessions")
permit (principal in Role::"system_school_days", action == Action::"view", resource is Occurrence)
when { resource.tenant == principal.tenant };

@id("daily-reports-no-inbox")
forbid (principal in Role::"system_school_days", action, resource is Inbox);

// Tells staff that one is open (automations.yaml `daily_report_ready`).
@id("system-reminders-daily-reports")
permit (principal in Role::"system_reminders", action == Action::"view", resource is DailyReport)
when { resource.tenant == principal.tenant };

@id("no-system-timer-daily-reports")
forbid (principal in Role::"system_timer", action, resource is DailyReport);
// ---- end: daily reports of schools ----
