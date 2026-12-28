// ---- begin: background checks (k-background-check) ----
// A tutor writes and reads their own. The entry changes by a command only the person runs (`subject_only`), and the
// decisions refuse the person themselves (blueprint guards), whatever other role they hold.
@id("own-background-check")
permit (principal in Role::"tutor", action in [Action::"view", Action::"edit", Action::"create"], resource is BackgroundCheck)
when { resource.tenant == principal.tenant && resource.person == principal };

// Staff read and decide in their scope; none writes an entry for someone. Everyone else finds nothing.
@id("coordinator-background-checks")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit"], resource is BackgroundCheck)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("remote-coordinator-background-checks")
permit (principal in Role::"remote_coordinator", action in [Action::"view", Action::"edit"], resource is BackgroundCheck)
when { resource.tenant == principal.tenant && resource.site in Role::"remote_coordinator".scope };

@id("manager-background-checks")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit"], resource is BackgroundCheck)
when { resource.tenant == principal.tenant };

// Deletes the document of a check nobody decided on in time (automation `background_check_file_expires`): it runs that
// one command, on checks that wait, and reads nothing else.
@id("document-cleaner-background-checks")
permit (principal in Role::"system_document_cleaner", action in [Action::"view", Action::"edit"], resource is BackgroundCheck)
when { resource.tenant == principal.tenant && resource.status == "to_check" };

@id("document-cleaner-no-inbox")
forbid (principal in Role::"system_document_cleaner", action, resource is Inbox);

// Tells the staff of the site that a check waits (automations `background_check_waiting`, `_again`, `_moved`).
@id("reminders-read-waiting-background-checks")
permit (principal in Role::"system_reminders", action == Action::"view", resource is BackgroundCheck)
when { resource.tenant == principal.tenant && resource.status == "to_check" };

// Reminds a tutor of their next check and ends the last one when its period is over.
@id("check-keeper-background-checks")
permit (principal in Role::"system_check_keeper", action in [Action::"view", Action::"edit"], resource is BackgroundCheck)
when { resource.tenant == principal.tenant };

@id("check-keeper-no-inbox")
forbid (principal in Role::"system_check_keeper", action, resource is Inbox);

// The system timer has no job on them.
@id("no-system-reads-background-checks")
forbid (principal in Role::"system_timer", action, resource is BackgroundCheck);
// ---- end: background checks ----
